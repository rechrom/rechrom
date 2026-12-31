//! `WebApiEngine`: the WebAPI facade object (crates/script/webapi/README.md).
//!
//! Document-scoped Web API state and its typed Page boundary. The engine owns
//! the document's host-binding objects and is the only WebAPI object Page
//! hands to the JavaScript runtime: its Window bindings are the realm global
//! host (`RealmGlobalHost`) and its DOM bindings are the host-object
//! namespace host (`BindInitialHostObjectNamespace`). Both keep their
//! existing identity; the engine wraps them, it does not re-dispatch calls.
//!
//! JavaScript host calls remain synchronous inside the DOM and Window binding
//! implementations. Observable work for other engines is emitted as effects;
//! this object never reaches into Page, navigation, layout, paint or an OS
//! event loop.

use crate::{
    dom_bindings::{DOMBindingsHost, DOMEventListenerInterest, DOMJavaScriptBindings},
    realm_global::{LocationNavigation, WindowJavaScriptBindings},
};
use dom::{dom_mutation::DOMMutation, DOM};
use foundation::begin_frame::BeginFrameSource;
use javascript::{
    javascript_runtime::{
        JavaScriptException, JavaScriptHostBindings, JavaScriptRealm, JavaScriptRuntime,
    },
    script_engine::ScriptSource,
};
use interaction::script::ScriptInvocation;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Instant};
use loader::fetch::xhr_transport::XMLHttpRequestTransport;

/// State changes supplied by Page or its event-loop adapter.
pub enum WebApiMutation {
    SetURL(String),
    SetViewport { width: f64, height: f64, scale: f64 },
    SetScreenInfo(display_values::ScreenInfo),
    SetPreferredColorScheme(style::PreferredColorScheme),
    SetPrefersReducedMotion(bool),
    SetForcedColors(style::media_queries::forced_colors::ForcedColors),
    /// Settings' pointer and hover types and maxTouchPoints (WebViewImpl::
    /// ApplyWebPreferences).
    SetPointerDeviceSettings(style::media_queries::web_preferences::PointerDeviceSettings),
    SetBeginFrameSource(Option<Arc<dyn BeginFrameSource>>),
    SetDocumentReadyState(String),
    SetExecutionContextPreferences(crate::ExecutionContextPreferences),
    /// The embedder's User-Agent Client Hints metadata the Window's
    /// NavigatorUA::userAgentData reads (Platform::UserAgentMetadata,
    /// navigator_ua.cc:14-38), set when the Window is created.
    SetUserAgentMetadata(Rc<weborigin::user_agent_metadata::UserAgentMetadata>, Rc<str>),
}

/// Work made observable outside the JavaScript/Web API boundary.
#[derive(Clone)]
pub enum WebApiEffect<'a> {
    DocumentMutation(DOMMutation),
    /// Location::SetLocation's LocalFrame::Navigate (location.cc:335-342),
    /// with the calling script's invocation (the incumbent Window's
    /// ScriptState) when the setter ran in one: FrameLoader::StartNavigation
    /// then decides same-document vs cross-document and dispatches the
    /// navigate event synchronously in it (frame_loader.cc:778-819, 925-938).
    Navigate(LocationNavigation, Option<&'a dyn ScriptInvocation>),
    AnimationTick { monotonic_time_ms: f64 },
}

impl std::fmt::Debug for WebApiEffect<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DocumentMutation(mutation) => {
                f.debug_tuple("DocumentMutation").field(mutation).finish()
            }
            Self::Navigate(navigation, invocation) => f
                .debug_tuple("Navigate")
                .field(navigation)
                .field(&invocation.is_some())
                .finish(),
            Self::AnimationTick { monotonic_time_ms } => f
                .debug_struct("AnimationTick")
                .field("monotonic_time_ms", monotonic_time_ms)
                .finish(),
        }
    }
}

/// The Location navigator door of a Window whose Document bindings are
/// `dom`: with the calling script's runtime, the request runs inside that
/// Window's ScriptState (`RunNavigationInvocation`); without one it is
/// handed on as a plain request.
fn LocationNavigator(
    dom: &Rc<RefCell<DOMJavaScriptBindings>>,
    effects: Rc<dyn Fn(WebApiEffect)>,
) -> webapi_window::doors::LocationNavigator {
    let dom = Rc::downgrade(dom);
    Rc::new(move |navigation, runtime| {
        match (runtime, dom.upgrade()) {
            (Some(runtime), Some(dom)) => {
                let mut navigation = Some(navigation);
                DOMJavaScriptBindings::RunNavigationInvocation(&dom, runtime, &mut |invocation| {
                    if let Some(navigation) = navigation.take() {
                        effects(WebApiEffect::Navigate(navigation, Some(invocation)));
                    }
                });
            }
            _ => effects(WebApiEffect::Navigate(navigation, None)),
        }
    })
}

// Page lifecycle code updates the environment and pumps tasks even when
// no realm was installed. Only a constructed Window supplies these entries.
struct WindowOperations {
    apply: fn(&WebApiEngine, WebApiMutation),
    run_task_turn: fn(
        &Rc<RefCell<WindowJavaScriptBindings>>,
        &mut dyn JavaScriptRuntime,
        &JavaScriptRealm,
        f64,
        &mut dyn FnMut(&JavaScriptException),
    ),
}

impl WindowOperations {
    const SCRIPTED: Self = Self {
        apply: WebApiEngine::DispatchMutation,
        run_task_turn: WindowJavaScriptBindings::RunTaskTurn,
    };
}

/// Owns the document's DOM and Window host objects.
///
/// Runtime execution is injected for each operation. The engine therefore has
/// no thread, clock loop, Page reference or renderer dependency.
pub struct WebApiEngine {
    operations: &'static WindowOperations,
    features: crate::WebApiFeatures,
    performance_timeline: bool,
    media_features_changed: Rc<dyn Fn(webapi_window::viewport::WindowViewport)>,
    /// The Window's media values (WindowJavaScriptBindings' shared viewport),
    /// updated here without borrowing the Window's bindings: a frame resize
    /// can arrive while this Window's own script holds them (a forced layout
    /// from script resizes the frame's view).
    viewport: Rc<RefCell<webapi_window::viewport::WindowViewport>>,
    dom: Rc<RefCell<DOMJavaScriptBindings>>,
    window: Rc<RefCell<WindowJavaScriptBindings>>,
    emit_effect: Rc<dyn Fn(WebApiEffect)>,
    /// The frame's RestrictedCookieManager from the network context its
    /// XMLHttpRequest transport belongs to; each Document's CookieJar uses
    /// it (Document::SetCookieManager).
    cookies: Option<loader::network::cookies::RestrictedCookieManager>,
}

impl WebApiEngine {
    pub fn BootstrapSources(&self) -> [ScriptSource; 2] {
        [
            ScriptSource {
                source: self.features.dom_source().to_owned(),
                source_name: "browser:dom-webidl".into(),
            },
            ScriptSource {
                source: self.features.window_source(),
                source_name: "browser:window-webidl".into(),
            },
        ]
    }

    pub fn new(
        document: Rc<RefCell<DOM>>,
        dom_host: DOMBindingsHost,
        xhr: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        emit_effect: Rc<dyn Fn(WebApiEffect)>,
    ) -> Self {
        Self::WithPerformanceTiming(
            document,
            dom_host,
            xhr,
            user_agent,
            emit_effect,
            Rc::new(crate::realm_global::WindowPerformanceTiming::new()),
        )
    }
    pub fn WithPerformanceTiming(
        document: Rc<RefCell<DOM>>,
        dom_host: DOMBindingsHost,
        xhr: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        emit_effect: Rc<dyn Fn(WebApiEffect)>,
        performance_timing: Rc<crate::realm_global::WindowPerformanceTiming>,
    ) -> Self {
        let dom_effects = emit_effect.clone();
        let features = dom_host.web_api.clone();
        let audio_output = dom_host.audio_output.clone();
        let present_video_frame = dom_host.present_video_frame.clone();
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
            document,
            Box::new(move |mutation| dom_effects(WebApiEffect::DocumentMutation(mutation.clone()))),
            dom_host,
        )));
        let animation_effects = emit_effect.clone();
        let cookies = xhr.RestrictedCookieManager();
        let window = Rc::new(RefCell::new(
            WindowJavaScriptBindings::WithPerformanceTiming(
                dom.clone(),
                xhr,
                user_agent,
                Some(Box::new(move |monotonic_time_ms| {
                    animation_effects(WebApiEffect::AnimationTick { monotonic_time_ms });
                })),
                performance_timing,
            ),
        ));
        // The Window's AudioContexts open the embedder's output devices.
        window.borrow_mut().audio_devices = audio_output;
        window.borrow_mut().present_video_frame = present_video_frame;
        // The Window's media elements (HTMLMediaElement's players play
        // through the same output devices; a video element's frames go to
        // the Page's compositor through `present_video_frame`).
        window.borrow_mut().BindMedia(&dom);
        let navigation_effects = emit_effect.clone();
        // The Window's current Document (its viewport scroll, domain and
        // cookies).
        window
            .borrow_mut()
            .BindDocument(crate::dom_bindings::WindowDocumentHandle(&dom, cookies.clone()));
        // The Window's Performance lives in its wrapper store: the clock,
        // the Event Timing feed and the realm global's `performance`.
        dom.borrow().BindPerformance(window.borrow().PerformanceTiming());
        let performance_timeline = crate::modules::PerformanceTimeline::installed(&features);
        if performance_timeline {
            let report = dom.borrow().EventTimingReporter();
            WindowJavaScriptBindings::BindPerformanceEffects(&window, report);
            // PerformanceMonitor's long tasks of this Window (WindowPerformance::
            // ReportLongTask), reported by its task turn.
            window.borrow_mut().long_task_reporter = Some(dom.borrow().LongTaskReporter());
        }
        let wrapper = dom.borrow().PerformanceWrapperSource();
        window.borrow_mut().SetPerformanceWrapper(wrapper);
        // window.getSelection: the document's Selection.
        let selection = dom.borrow().SelectionWrapperSource();
        window.borrow_mut().SetSelectionWrapper(selection);
        // visualViewport, screen.orientation, navigator.connection and
        // navigator.userActivation: the Window store's supplements
        // (webapi_window `window_supplements`).
        let supplements = dom.borrow().SupplementWrapperSource();
        window.borrow_mut().SetSupplementWrapper(supplements);
        // scheduler, navigator.locks / permissions / storage: the fetch
        // area's supplements of the Window store.
        let script_supplements = dom.borrow().ScriptSupplementWrapperSource();
        window.borrow_mut().SetScriptSupplementWrapper(script_supplements);
        // The Window-owned platform objects' prototypes.
        window
            .borrow_mut()
            .SetInterfacePrototypes(DOMJavaScriptBindings::InterfacePrototypeSource(&dom));
        Self::ConnectAbortTaskRunner(&dom, &window);
        // The Window's loader is the native XMLHttpRequests' ThreadableLoader;
        // its networking task hands their completions back to the Window's
        // wrapper store.
        dom.borrow()
            .BindXMLHttpRequestLoader(window.borrow().XMLHttpRequestLoader());
        let completion = dom.borrow().XMLHttpRequestCompletion();
        window.borrow_mut().BindXMLHttpRequestCompletion(completion);
        window
            .borrow_mut()
            .SetLocationNavigator(LocationNavigator(&dom, navigation_effects));
        let media_features_changed = dom.borrow().MediaFeaturesChangeNotifier();
        let viewport = window.borrow().ViewportCell();
        Self {
            operations: &WindowOperations::SCRIPTED,
            features,
            performance_timeline,
            media_features_changed,
            viewport,
            dom,
            window,
            emit_effect,
            cookies,
        }
    }
    /// Prepare a new Document binding without constructing another Window or
    /// changing the existing Window association before publication.
    pub fn ForWindowReuse(
        document: Rc<RefCell<DOM>>,
        dom_host: DOMBindingsHost,
        previous: &Self,
        emit_effect: Rc<dyn Fn(WebApiEffect)>,
    ) -> Self {
        let mut dom_host = dom_host;
        dom_host.web_api = previous.features.clone();
        let effects = emit_effect.clone();
        let dom = Rc::new(RefCell::new(DOMJavaScriptBindings::ForDocument(
            document,
            Box::new(move |mutation| effects(WebApiEffect::DocumentMutation(mutation.clone()))),
            dom_host,
            Some(&previous.dom.borrow()),
        )));
        {
            let old = previous.dom.borrow();
            let mut new = dom.borrow_mut();
            new.CopyWindowIDLBindingsForReuse(&old);
        }
        Self::ConnectAbortTaskRunner(&dom, &previous.window);
        Self {
            operations: previous.operations,
            features: previous.features.clone(),
            performance_timeline: previous.performance_timeline,
            media_features_changed: previous.media_features_changed.clone(),
            viewport: previous.viewport.clone(),
            dom,
            window: previous.window.clone(),
            emit_effect,
            cookies: previous.cookies.clone(),
        }
    }
    pub fn PrepareHostObjectNamespaceForReuse(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> Result<(), JavaScriptException> {
        let namespace = runtime.CreateHostObjectNamespace(realm, self.dom.clone(), false)?;
        self.dom.borrow_mut().BindHostObjectNamespace(&namespace);
        self.dom.borrow_mut().BindRuntime(realm);
        Ok(())
    }
    pub fn PublishDocumentForReuse(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) {
        let namespace = self
            .dom
            .borrow()
            .HostObjectNamespace()
            .expect("prepared original namespace");
        let url = self.dom.borrow().DocumentURLForWindow();
        runtime.SelectDocumentHostObjectNamespace(realm, &namespace);
        self.dom.borrow().RebindForWindowReuse();
        let mut window = self.window.borrow_mut();
        window.RebindMediaDocument(&self.dom);
        window.InstallDocumentForReuse(
            self.dom.clone(),
            crate::dom_bindings::WindowDocumentHandle(&self.dom, self.cookies.clone()),
            &namespace,
            url,
        );
        window.SetLocationNavigator(LocationNavigator(&self.dom, self.emit_effect.clone()));
        let effects = self.emit_effect.clone();
        window.SetAnimationTick(Box::new(move |monotonic_time_ms| {
            effects(WebApiEffect::AnimationTick { monotonic_time_ms })
        }));
    }

    pub fn DOMBindings(&self) -> &Rc<RefCell<DOMJavaScriptBindings>> {
        &self.dom
    }
    /// The Page's worker thread service for this Window's dedicated
    /// workers (the backing threads DedicatedWorker::Start's WorkerThread
    /// runs on; `webapi_fetch::workers`). A Window without one throws
    /// NotSupportedError from `new Worker()`.
    pub fn BindWorkerThreadHost(&self, host: Arc<dyn crate::WorkerThreadHost>) {
        // GlobalScopeCreationParams inherit the creating Window's identity.
        // The thread factory need not know about navigator or HTTP branding.
        let window = self.window.borrow();
        self.dom.borrow().BindWorkerThreadHost(webapi_fetch::doors::WorkerEnvironment {
            host,
            user_agent: window.scope.user_agent.clone(),
            navigator_platform: window.scope.navigator_platform.clone(),
            stream_pipes: crate::modules::StreamPipes::installed(&self.features),
            dom_geometry: crate::modules::DOMGeometry::installed(&self.features),
            canvas_modules: self.features.modules().canvas_modules,
            canvas_encoder: self.features.modules().canvas_encoder,
            url_pattern: crate::modules::URLPattern::installed(&self.features),
            crypto: self.features.crypto.clone(),
            images: self.features.images.clone(),
            gzip_os_code: self.dom.borrow().ExecutionContextPreferences().gzip_os_code,
        });
    }
    /// The Page's document thread wake (the embedding's `URLWakeCallback`,
    /// shared by every Window of the Page): each XMLHttpRequest and fetch()
    /// transport of this Window posts its completion to the Window's
    /// networking task source and calls it, as MojoURLLoaderClient's
    /// messages post to the frame's kNetworking task runner.
    pub fn BindDocumentThreadWake(&self, wake: crate::DocumentThreadWake) {
        self.window.borrow().BindDocumentThreadWake(wake);
    }
    fn ConnectAbortTaskRunner(
        dom: &Rc<RefCell<DOMJavaScriptBindings>>,
        window: &Rc<RefCell<WindowJavaScriptBindings>>,
    ) {
        // requestIdleCallback's IdleDeadline wrappers live in the Window's
        // wrapper store.
        let wrap_dom = Rc::downgrade(dom);
        window.borrow_mut().SetIdleDeadlineWrapper(Rc::new(move |deadline| {
            wrap_dom.upgrade().map_or(
                javascript::javascript_runtime::HostValue::Null(
                    javascript::javascript_runtime::JavaScriptNull,
                ),
                |dom| dom.borrow().WrapIdleDeadline(deadline),
            )
        }));
        // Each runner below holds the Window's task runner itself
        // (ExecutionContext::GetTaskRunner returns a runner the poster keeps),
        // so a post from inside a script call that holds these Window
        // bindings never borrows them; the weak Window only gates liveness.
        let task_runner = window.borrow().TaskRunner();
        let posted = Rc::downgrade(window);
        let posted_runner = task_runner.clone();
        // MessagePort's accept tasks (TaskType::kPostedMessage): the
        // Window's host task source, like the former `__queueTask`.
        dom.borrow().BindPostedMessageTaskRunner(Rc::new(move |callback| {
            if posted.strong_count() == 0 {
                return;
            }
            let mut callback = Some(callback);
            posted_runner.EnqueueTaskWithRuntime(
                Box::new(move |runtime, realm| {
                    let _ = runtime.WithHostRuntime(realm, &mut |runtime| {
                        if let Some(callback) = callback.take() {
                            callback(runtime);
                        }
                    });
                }),
                None,
            );
        }));
        // The Window's cross-thread task sources (storage events, locks,
        // BroadcastChannel and any installed supplements).
        let owner = Rc::downgrade(window);
        let window_post = task_runner.clone();
        let window_sources = task_runner.clone();
        let window_unregister = task_runner.clone();
        dom.borrow().BindWindowTaskRunner(webapi_fetch::window_fetch::WindowTaskRunner {
            post: Rc::new(move |callback| {
                if owner.strong_count() == 0 {
                    return;
                }
                let mut callback = Some(callback);
                window_post.EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        let _ = runtime.WithHostRuntime(realm, &mut |runtime| {
                            if let Some(callback) = callback.take() {
                                callback(runtime);
                            }
                        });
                    }),
                    None,
                );
            }),
            register: Rc::new(move |has_posted, take| {
                window_sources.RegisterCrossThreadSource(has_posted, take)
            }),
            unregister: Rc::new(move |id| window_unregister.UnregisterCrossThreadSource(id)),
        });
        if crate::modules::PerformanceTimeline::installed(dom.borrow().features()) {
            // Performance's observer delivery task (TaskType::
            // kPerformanceTimeline): the Window's host task source.
            let timeline = Rc::downgrade(window);
            let timeline_runner = task_runner.clone();
            dom.borrow().BindPerformanceTimelineTaskRunner(Rc::new(move |callback| {
                if timeline.strong_count() == 0 {
                    return;
                }
                let mut callback = Some(callback);
                timeline_runner.EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        let _ = runtime.WithHostRuntime(realm, &mut |runtime| {
                            if let Some(callback) = callback.take() {
                                callback(runtime);
                            }
                        });
                    }),
                    None,
                );
            }));
        }
        // scheduler.postTask / yield (DOMScheduler's WebSchedulingTaskQueues,
        // FrameScheduler::CreateWebSchedulingTaskQueue): the Window's task
        // runner's web scheduling queues, selected by their priority in the
        // Window's task turn.
        let scheduling = Rc::downgrade(window);
        let scheduling_post = task_runner.clone();
        let scheduling_cancel = task_runner.clone();
        dom.borrow().BindWebSchedulingTaskRunner(webapi_fetch::doors::WebSchedulingTaskRunner {
            post: Rc::new(move |priority, delay_ms, continuation, callback| {
                if scheduling.strong_count() == 0 {
                    return 0;
                }
                let mut callback = Some(callback);
                scheduling_post.PostWebSchedulingTask(
                    priority,
                    std::time::Duration::from_millis(delay_ms),
                    continuation,
                    Box::new(move |runtime, realm| {
                        let _ = runtime.WithHostRuntime(realm, &mut |runtime| {
                            if let Some(callback) = callback.take() {
                                callback(runtime);
                            }
                        });
                    }),
                )
            }),
            cancel: Rc::new(move |id| scheduling_cancel.CancelWebSchedulingTask(id)),
        });
        let window = Rc::downgrade(window);
        dom.borrow().BindAbortTaskScheduler(Rc::new(
            move |milliseconds, high_nesting, callback| {
                debug_assert_eq!(high_nesting, milliseconds != 0);
                let mut callback = Some(callback);
                assert!(window.strong_count() > 0, "live AbortSignal Window task runner");
                task_runner
                    .EnqueueAbortTimeout(
                        std::time::Duration::from_millis(milliseconds),
                        Box::new(move |runtime, realm| {
                            runtime
                                .WithHostRuntime(realm, &mut |runtime| {
                                    callback.take().expect("one-shot abort timeout")(runtime);
                                })
                                .expect("native AbortSignal timeout realm");
                        }),
                    )
            },
        ));
    }

    /// LocalFrameView::NotifyResizeObservers for this Window
    /// (`webapi_dom::observers::NotifyResizeObservers`), its callbacks
    /// running in `runtime`. The Page re-runs the lifecycle after a
    /// delivery and calls [`Self::ClearResizeObserverLimit`] once settled.
    pub fn NotifyResizeObservers(
        &self,
        runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    ) -> crate::dom_bindings::ResizeObserverSteps {
        let host = self.dom.borrow().ObserverHost();
        webapi_dom::observers::NotifyResizeObservers(&*host, runtime)
    }

    /// LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
    /// DidLayout (local_frame_view.cc:1894-1920) for this Window's
    /// Document: a pending document.fonts.ready whose fonts finished
    /// loading resolves in a task of the Window.
    pub fn FontFaceSetDidLayout(&self) {
        self.dom.borrow_mut().FontFaceSetDidLayout();
    }

    /// LocalFrameView::ClearResizeObserverLimit for this Window.
    pub fn ClearResizeObserverLimit(&self) {
        let host = self.dom.borrow().ObserverHost();
        webapi_dom::observers::ClearResizeObserverLimit(&*host);
    }

    /// Run `deliver` (the Document's IntersectionObserverController task)
    /// with `runtime` lent to the observer callbacks it invokes.
    pub fn WithObserverRuntime<R>(
        &self,
        runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
        deliver: impl FnOnce() -> R,
    ) -> R {
        let host = self.dom.borrow().ObserverHost();
        host.ObserverState().WithRuntime(runtime, deliver)
    }

    pub fn EventListenerInterest(&self) -> DOMEventListenerInterest {
        self.dom.borrow().EventListenerInterest()
    }

    pub fn WindowBindings(&self) -> &Rc<RefCell<WindowJavaScriptBindings>> {
        &self.window
    }

    /// The host the runtime installs as a realm's global object: the Window
    /// bindings, with their existing identity.
    pub fn RealmGlobalHost(&self) -> Rc<RefCell<dyn JavaScriptHostBindings>> {
        self.window.clone()
    }

    pub fn BindRuntime(&self, realm: &JavaScriptRealm) {
        self.dom.borrow_mut().BindRuntime(realm);
        self.window.borrow_mut().BindRuntime(realm);
    }

    /// LocalWindowProxy::Initialize for a new window realm
    /// (local_window_proxy.cc): binds the window's host-object namespace and
    /// runtime, then evaluates the bootstrap IDL sources in the realm. The
    /// bootstrap exceptions return in source order.
    pub fn InstallWindowRealm(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> Result<Vec<JavaScriptException>, JavaScriptException> {
        self.BindInitialHostObjectNamespace(runtime, realm)?;
        self.BindRuntime(realm);
        Ok(self.BootstrapSources()
            .iter()
            .filter_map(|source| {
                runtime
                    .EvaluateBootstrap(realm, &source.source, &source.source_name)
                    .exception
            })
            .collect())
    }

    pub fn BindInitialHostObjectNamespace(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
    ) -> Result<(), JavaScriptException> {
        let namespace = runtime.CreateHostObjectNamespace(realm, self.dom.clone(), true)?;
        self.dom.borrow_mut().BindHostObjectNamespace(&namespace);
        self.window
            .borrow_mut()
            .BindInitialDocumentNamespace(&namespace);
        Ok(())
    }

    /// Lazy child ScriptController setup can run from a parent host callback.
    /// It uses that Agent's runtime lease without reacquiring ScriptEngine.
    pub fn BindInitialHostObjectNamespaceInHost(
        &self,
        runtime: &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    ) -> Result<(), JavaScriptException> {
        let namespace = runtime.CreateHostObjectNamespace(self.dom.clone(), true)?;
        self.dom.borrow_mut().BindHostObjectNamespace(&namespace);
        self.window
            .borrow_mut()
            .BindInitialDocumentNamespace(&namespace);
        Ok(())
    }

    pub fn ApplyMutation(&self, mutation: WebApiMutation) {
        (self.operations.apply)(self, mutation)
    }

    fn DispatchMutation(&self, mutation: WebApiMutation) {
        match mutation {
            WebApiMutation::SetURL(url) => self.window.borrow_mut().SetURL(url),
            WebApiMutation::SetViewport {
                width,
                height,
                scale,
            } => {
                self.viewport.borrow_mut().SetViewport(width, height, scale);
                self.MediaFeaturesChanged();
            }
            WebApiMutation::SetPreferredColorScheme(preference) => {
                self.viewport.borrow_mut().preferred_color_scheme = preference;
                self.MediaFeaturesChanged();
            }
            WebApiMutation::SetPrefersReducedMotion(preference) => {
                self.viewport.borrow_mut().prefers_reduced_motion = preference;
                self.MediaFeaturesChanged();
            }
            WebApiMutation::SetForcedColors(forced_colors) => {
                self.viewport.borrow_mut().forced_colors = forced_colors;
                self.MediaFeaturesChanged();
            }
            WebApiMutation::SetScreenInfo(screen) => {
                if self.viewport.borrow_mut().screen_info.replace(screen) != Some(screen) {
                    self.MediaFeaturesChanged();
                }
            }
            WebApiMutation::SetPointerDeviceSettings(settings) => {
                self.viewport.borrow_mut().pointer_device = settings;
                self.MediaFeaturesChanged();
            }
            WebApiMutation::SetBeginFrameSource(source) => {
                self.window.borrow_mut().SetBeginFrameSource(source)
            }
            WebApiMutation::SetExecutionContextPreferences(preferences) => {
                self.dom.borrow().SetExecutionContextPreferences(preferences)
            }
            WebApiMutation::SetUserAgentMetadata(metadata, platform) => {
                self.window.borrow_mut().SetUserAgentMetadata(metadata, platform)
            }
            WebApiMutation::SetDocumentReadyState(state) => {
                self.dom.borrow_mut().SetReadyState(state)
            }
        }
    }

    /// Skip preparing entry payloads when the Window has no timeline.
    /// The clock and internal timing signals are available in every profile.
    #[inline]
    pub fn HasPerformanceTimeline(&self) -> bool {
        crate::modules::PerformanceTimeline::AVAILABLE && self.performance_timeline
    }

    /// DOMWindowPerformance::performance(window)->AddResourceTiming
    /// (frame_fetch_context.cc:503-517 → performance.cc:641-669): a finished
    /// subresource load of the Window's Document, reported by its
    /// FrameFetchContext, becomes a PerformanceResourceTiming entry with
    /// its start and response end on the Window's time origin. A report
    /// arriving while the bindings are lent to a running host call is
    /// dropped instead of re-entering them.
    pub fn AddResourceTiming(
        &self,
        name: String,
        initiator_type: &str,
        start_time: Instant,
        response_end: Instant,
        response_status: u16,
        content_type: &str,
        body_size: u64,
    ) {
        if !self.HasPerformanceTimeline() {
            return;
        }
        let (Ok(window), Ok(dom)) = (self.window.try_borrow(), self.dom.try_borrow()) else {
            return;
        };
        let timing = window.PerformanceTiming();
        let start = timing.MonotonicTimeToDOMHighResTimeStamp(start_time);
        let end = timing.MonotonicTimeToDOMHighResTimeStamp(response_end);
        drop(window);
        dom.AddResourceTiming(
            name,
            initiator_type,
            start,
            end.max(start),
            response_status,
            content_type,
            body_size,
        );
    }

    /// The Page's timing facts for the Window's Performance (Blink's
    /// PaintTiming, LargestContentfulPaintCalculator, element timing,
    /// LayoutShiftTracker, PerformanceMonitor and PageVisibilityObserver
    /// calls into WindowPerformance): the timeline creates the entry,
    /// notifies its observers and buffers it. A report arriving while the
    /// bindings are lent to a running host call is dropped instead of
    /// re-entering them, as a resource timing report is.
    pub fn ReportPerformanceTimelineEntry(
        &self,
        report: webapi_window::performance::PerformanceTimelineReport,
    ) {
        if !self.HasPerformanceTimeline() {
            return;
        }
        let Ok(dom) = self.dom.try_borrow() else {
            return;
        };
        dom.ReportPerformanceTimelineEntry(report);
    }

    /// MediaQueryMatcher::MediaFeaturesChanged over the Window's current
    /// media values.
    fn MediaFeaturesChanged(&self) {
        let viewport = self.viewport.borrow().clone();
        (self.media_features_changed)(viewport);
    }

    /// Animation frame callbacks, or MediaQueryList change events
    /// (unique animation-frame events), wait for the next frame.
    pub fn HasPendingAnimationFrames(&self) -> bool {
        self.window.borrow().HasPendingAnimationFrames()
            || self.dom.borrow().HasPendingMediaQueryChanges()
            || self.dom.borrow().HasPendingAnimationEvents()
            // A dedicated worker's requestAnimationFrame: its BeginFrames
            // are the frame's (WorkerAnimationFrameProvider).
            || self.dom.borrow().SupplementsNeedBeginFrame()
    }

    /// PendingAnimations::Update committed pending play / pause tasks after
    /// the frame's callbacks: their ready promises settle in a posted task
    /// (Animation::ResolvePromiseMaybeAsync while script is forbidden).
    pub fn PostAnimationNotifications(&self) {
        self.dom.borrow().PostAnimationNotifications();
    }

    pub fn NextTaskDeadline(&self, now: Instant) -> Option<Instant> {
        self.window.borrow().NextTaskDeadline(now)
    }

    pub fn SetTaskRegistrationFlusher(&self, flusher: Rc<dyn Fn()>) {
        self.window.borrow_mut().SetTaskRegistrationFlusher(flusher);
    }

    pub fn RunAnimationFrameCallbacks(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        frame_time: Instant,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) {
        // The frame's BeginFrame reaches the Window's dedicated workers that
        // asked for one (Rechrom's worker BeginFrameProvider is the parent
        // frame's source); their animation frame callbacks run on their own
        // threads.
        if let Ok(dom) = self.dom.try_borrow() {
            dom.BeginFrameForSupplements(frame_time);
        }
        // DocumentAnimations::UpdateAnimationTimingForAnimationFrame's
        // promise / finish notifications and microtask checkpoint, then the
        // queued AnimationPlaybackEvents (animation-frame events), before
        // the requestAnimationFrame callbacks (PageAnimator::
        // ServiceScriptedAnimations).
        if realm.IsValid() && self.dom.borrow().HasWebAnimations() {
            let dispatch = self.dom.borrow().AnimationFrameDispatch();
            let mut dispatch = Some(dispatch);
            if let Err(error) = runtime.WithHostRuntime(realm, &mut |runtime| {
                if let Some(dispatch) = dispatch.take() {
                    dispatch(runtime);
                }
            }) {
                report_error(&error);
            }
            runtime.PerformMicrotaskCheckpoint();
        }
        // ScriptedAnimationController::ServiceScriptedAnimations dispatches
        // the queued animation-frame events (MediaQueryList change) before
        // the requestAnimationFrame callbacks.
        if self.dom.borrow().HasPendingMediaQueryChanges() && realm.IsValid() {
            let dispatch = self.dom.borrow().MediaQueryChangeDispatch();
            let mut dispatch = Some(dispatch);
            if let Err(error) = runtime.WithHostRuntime(realm, &mut |runtime| {
                if let Some(dispatch) = dispatch.take() {
                    dispatch(runtime);
                }
            }) {
                report_error(&error);
            }
            runtime.PerformMicrotaskCheckpoint();
        }
        WindowJavaScriptBindings::RunAnimationFrameCallbacks(
            &self.window,
            runtime,
            realm,
            frame_time,
            report_error,
        );
    }

    pub fn RunTaskTurn(
        &self,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        milliseconds: f64,
        report_error: &mut dyn FnMut(&JavaScriptException),
    ) {
        (self.operations.run_task_turn)(
            &self.window,
            runtime,
            realm,
            milliseconds,
            report_error,
        );
    }
}
