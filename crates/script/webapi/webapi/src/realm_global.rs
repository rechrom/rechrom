#![allow(non_snake_case)]

//! The realm global host of one Window (`JavaScriptHostBindings` of the
//! realm's global object; Blink's V8Window bindings over LocalDOMWindow).
//!
//! It holds the Window area's `WindowGlobalScope` (LocalDOMWindow's own
//! state and the dispatch of a global host call to the generated Window
//! members, the Window-owned platform objects and the realm's fixed
//! globals, `webapi_window::window_global`) and the cross-area pieces only
//! the facade can join: the Window's loader (`webapi_fetch`), the current
//! Document's bindings and the Window's own wrapper store (the DOM
//! bindings, which hold the realm's generated registry). A call the
//! Window does not answer is the Document's (or, for the Window's
//! supplement members, its wrapper store's). The Window's task turn is
//! `window_task_turn`.

use foundation::begin_frame::BeginFrameSource;
use javascript::javascript_runtime::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use webapi_window::doors::{AnimationTick, LocationNavigator, TaskRegistrationFlusher, WindowDocument};
use webapi_window::scripted_idle_task_controller::IdleDeadline;
use webapi_window::task_queue::{RuntimeTask, RuntimeTaskReady};
use webapi_window::viewport::WindowViewport;
use webapi_window::window_calls;
use webapi_window::window_global::{self, WindowGlobalScope, WindowPreparation};
use loader::fetch::xhr_transport::XMLHttpRequestTransport;

// The Window area's native members keep their facade paths for Page, the
// loader and tests.
pub use webapi_window::doors::LocationNavigation;
pub use webapi_window::performance::{
    PerformanceEntry, MetricObserver, PerformanceTimelineReport, ReportedLayoutShiftSource, ReportedPaintTiming, ReportedRect,
    WindowNavigationTiming, WindowPerformanceTiming,
};
/// The Window's task runner handle (`WindowJavaScriptBindings::TaskRunner`).
pub use webapi_window::task_queue::WindowTaskQueue;

// XMLHttpRequest / fetch() loading lives in the fetch area
// (`webapi_fetch::xml_http_request`); the Window keeps its networking task.
use webapi_fetch::xml_http_request::XMLHttpRequestLoader;

/// The networking task's hand-off of a loader completion to the Window's
/// wrapper store (`webapi_fetch::window_fetch`).
pub use webapi_fetch::window_fetch::XMLHttpRequestCompletion;

/// Wraps an IdleDeadline in the Window's wrapper store.
pub type IdleDeadlineWrapper = Rc<dyn Fn(IdleDeadline) -> HostValue>;

pub struct WindowJavaScriptBindings {
    /// LocalDOMWindow's own state and members (the Window area).
    pub(crate) scope: WindowGlobalScope,
    /// The current Document's bindings and their namespace.
    dom: Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>,
    dom_namespace: WeakJavaScriptHostObjectNamespace,
    /// The Window's own wrapper store (the first Document's bindings, kept
    /// across Window reuse) and its namespace.
    window_dom: Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>,
    window_namespace: WeakJavaScriptHostObjectNamespace,
    // Shared with the Window wrapper store, whose native XMLHttpRequests
    // start their loads here (`XMLHttpRequestLoaderHost`).
    pub(crate) xhr: Rc<RefCell<XMLHttpRequestLoader>>,
    pub(crate) xhr_completion: Option<XMLHttpRequestCompletion>,
    globals: Vec<String>,
    // Exceptions raised by posted-message callbacks are reported at the end
    // of their task, just like timer and network callback exceptions.  The
    // callback itself runs after releasing Window's borrow, so retain the
    // task-owned exception queue separately from the host-task vector.
    pub(crate) posted_message_errors: Rc<RefCell<Vec<JavaScriptException>>>,
    /// The EnqueueOrder of the networking task source's front task, taken
    /// when the turn first sees it posted (its transport posts it from
    /// another thread).
    pub(crate) network_order: Option<u64>,
    pub(crate) animation_tick: Option<AnimationTick>,
    // Releases the Window host borrow before registering Page's deferred Rust
    // ownership adapters. Source EnqueueTask itself remains synchronous.
    pub(crate) task_registration_flusher: Option<TaskRegistrationFlusher>,
    // The wrapper store's IdleDeadline wrapping (bound by WebApiEngine).
    pub(crate) idle_deadline_wrapper: Option<IdleDeadlineWrapper>,
    /// PerformanceMonitor's long-task report to this Window's Performance
    /// (WindowPerformance::ReportLongTask), bound by WebApiEngine: a task
    /// of this Window longer than 50 ms, as DOMHighResTimeStamps.
    pub(crate) long_task_reporter: Option<Rc<dyn Fn(f64, f64)>>,
    /// The embedder's audio output for this Window's AudioContexts
    /// (Platform::CreateAudioDevice; None: the null device).
    pub(crate) audio_devices: Option<Arc<dyn webaudio::platform::AudioDeviceFactory>>,
    pub(crate) present_video_frame: Option<webapi_html::doors::PresentVideoFrame>,
    features: crate::WebApiFeatures,
    natives: std::collections::HashMap<&'static str, Box<dyn crate::features::WindowNative>>,
    /// The Window's media elements (HTMLMediaElement's players), the id of
    /// their media task source on the Window's task runner and the Document
    /// slot they serve.
    media: Option<(
        Rc<webapi_html::html_media_element::WindowMediaElements>,
        u64,
        Rc<crate::media_host::MediaDocumentSlot>,
    )>,
}

impl WindowJavaScriptBindings {
    // cpp: webapi/window_bindings.cc:35-64
    pub fn new(
        dom: Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>,
        xhr_transport: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        animation_tick: Option<Box<dyn FnMut(f64)>>,
    ) -> Self {
        Self::WithPerformanceTiming(
            dom,
            xhr_transport,
            user_agent,
            animation_tick,
            Rc::new(WindowPerformanceTiming::new()),
        )
    }
    pub fn WithPerformanceTiming(
        dom: Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>,
        xhr_transport: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        animation_tick: Option<Box<dyn FnMut(f64)>>,
        performance_timing: Rc<WindowPerformanceTiming>,
    ) -> Self {
        let features = dom.borrow().features().clone();
        let mut globals = dom.borrow().GlobalNames();
        globals.extend(features.modules().natives.iter().map(|n| n.name.to_owned()));
        for &name in window_global::WINDOW_GLOBAL_NAMES {
            globals.push(name.into());
        }
        let document = dom.borrow_mut().Invoke(&HostCall {
            receiver: 0,
            operation: HostOperation::kGet,
            member: "document",
            symbol: HostSymbol::kNone,
            arguments: &[],
            binding: None,
        });
        let mut scope = WindowGlobalScope::new(user_agent, performance_timing);
        scope.crypto = features.crypto.clone();
        if scope.crypto.is_some() {
            globals.push(window_global::WEB_CRYPTO_NATIVE.into());
        }
        scope.document_id = if let HostValue::Object(o) = document.value {
            o.id
        } else {
            0
        };
        Self {
            scope,
            window_dom: dom.clone(),
            window_namespace: Default::default(),
            dom,
            dom_namespace: Default::default(),
            xhr: Rc::new(RefCell::new(XMLHttpRequestLoader::new(xhr_transport))),
            xhr_completion: None,
            globals,
            posted_message_errors: Rc::new(RefCell::new(Vec::new())),
            network_order: None,
            animation_tick: animation_tick.map(|f| Rc::new(RefCell::new(f))),
            task_registration_flusher: None,
            idle_deadline_wrapper: None,
            long_task_reporter: None,
            audio_devices: None,
            present_video_frame: None,
            features,
            natives: Default::default(),
            media: None,
        }
    }
    pub(crate) fn AudioDecoder(&self) -> Option<Arc<dyn media::AudioDecoderProvider>> {
        self.features.media.audio()
    }
    pub fn AudioDevices(&self) -> Option<Arc<dyn webaudio::platform::AudioDeviceFactory>> {
        self.audio_devices.clone()
    }
    pub fn DocumentWake(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.xhr.borrow().DocumentWake()
    }
    /// The Window's media elements over the Document bindings `dom`: their
    /// media task source (pipeline notifications and network wakes posted
    /// from other threads, and the DOM's media lifecycle facts) becomes a
    /// cross-thread source of the Window's task runner.
    pub(crate) fn BindMedia(&mut self, dom: &Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>) {
        if self.media.is_some() {
            return;
        }
        let (media, slot) = crate::media_host::CreateWindowMedia(
            self.scope.host_tasks.clone(),
            self.xhr.clone(),
            self.audio_devices.clone(),
            self.features.media.clone(),
            self.present_video_frame.clone(),
            self.scope.animation.VideoFrameCallbackScheduling(),
            dom,
        );
        let has_posted = {
            let media = Rc::downgrade(&media);
            Rc::new(move || media.upgrade().is_some_and(|media| media.HasPostedTasks())) as Rc<dyn Fn() -> bool>
        };
        let take = {
            let media = Rc::downgrade(&media);
            Rc::new(move || {
                if let Some(media) = media.upgrade() {
                    media.PostTakenTasks();
                }
            }) as Rc<dyn Fn()>
        };
        let source = self.scope.host_tasks.RegisterCrossThreadSource(has_posted, take);
        self.media = Some((media, source, slot));
    }
    /// The Window's media elements, once bound (their video frame callbacks
    /// run in the rendering steps).
    pub fn MediaElements(&self) -> Option<Rc<webapi_html::html_media_element::WindowMediaElements>> {
        self.media.as_ref().map(|(media, _, _)| media.clone())
    }
    /// A new Document reuses the Window: the old Document's media elements
    /// stop (HTMLMediaElement::ContextDestroyed) and the elements serve the
    /// new Document's bindings.
    pub(crate) fn RebindMediaDocument(&mut self, dom: &Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>) {
        if let Some((media, _, slot)) = &self.media {
            media.ContextDestroyed();
            slot.Bind(dom);
        }
    }
    /// LocalDOMWindow's own state (read-only): its Location, timers,
    /// animation frame callbacks, idle callbacks and task source.
    pub fn Global(&self) -> &WindowGlobalScope {
        &self.scope
    }
    /// The Window's current Document (bound by WebApiEngine).
    pub(crate) fn BindDocument(&mut self, document: Rc<dyn WindowDocument>) {
        self.scope.document = Some(document);
    }
    pub fn SetIdleDeadlineWrapper(&mut self, wrapper: IdleDeadlineWrapper) {
        self.idle_deadline_wrapper = Some(wrapper);
    }

    // Rust lifetime adapter: during InvokeWithRuntime the engine reborrows its
    // active realm, instead of Window retaining an aliased runtime pointer.
    pub fn BindRuntime(&mut self, realm: &JavaScriptRealm) {
        self.scope.bound_realm = Some(realm.Downgrade());
    }
    /// Freeze this Document's native wrapper owner before installing WebIDL.
    /// ClearForReuse replaces this association, never the original namespace.
    pub fn BindInitialDocumentNamespace(&mut self, namespace: &JavaScriptHostObjectNamespace) {
        assert!(self.dom_namespace.Upgrade().is_none());
        self.dom_namespace = namespace.Downgrade();
        self.window_namespace = namespace.Downgrade();
    }
    /// ClearForReuse keeps this Window's tasks, native objects and realm.
    /// The new DOM has a separate namespace and never replaces old wrappers.
    pub fn InstallDocumentForReuse(
        &mut self,
        dom: Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>>,
        document: Rc<dyn WindowDocument>,
        namespace: &JavaScriptHostObjectNamespace,
        url: String,
    ) {
        self.scope.document = Some(document);
        self.scope.document_id = dom
            .borrow()
            .DocumentHostObjectId()
            .expect("Document native owner");
        self.dom = dom;
        self.dom_namespace = namespace.Downgrade();
        self.SetURL(url);
    }
    /// Whether a Window-global host call runs in the Window's own bindings
    /// (`webapi_window::window_calls::IsWindowSupplementCall`).
    fn IsWindowSupplementCall(&self, call: &HostCall<'_>) -> bool {
        window_calls::IsWindowSupplementCall(
            call,
            &self.window_namespace,
            &self.features.modules().window_constructors,
        )
    }
    fn InvocationDOM(&self, call: &HostCall<'_>) -> Rc<RefCell<crate::dom_bindings::DOMJavaScriptBindings>> {
        if self.IsWindowSupplementCall(call) {
            self.window_dom.clone()
        } else {
            self.dom.clone()
        }
    }
    pub fn SetAnimationTick(&mut self, callback: Box<dyn FnMut(f64)>) {
        self.animation_tick = Some(Rc::new(RefCell::new(callback)));
    }
    /// LocalDOMWindow::FrameDestroyed / ExecutionContext destruction stops
    /// this Window's task sources. Keepalive resources live in ResourceFetcher,
    /// independently of these non-keepalive XMLHttpRequest operations.
    pub fn ResetForNewWindow(&mut self) {
        self.natives.clear();
        // HTMLMediaElement::ContextDestroyed: the Window's players stop.
        if let Some((media, source, _)) = self.media.take() {
            self.scope.host_tasks.UnregisterCrossThreadSource(source);
            media.ContextDestroyed();
        }
        self.scope.ResetForNewWindow();
        self.xhr.borrow_mut().Clear();
        self.task_registration_flusher = None;
        self.animation_tick = None;
    }
    pub fn SetBeginFrameSource(&mut self, source: Option<Arc<dyn BeginFrameSource>>) {
        self.scope.animation.SetBeginFrameSource(source);
    }
    pub fn HasPendingAnimationFrames(&self) -> bool {
        self.scope.animation.HasPendingAnimationFrames()
    }
    /// The Window's request loader, lent to its wrapper store's native
    /// XMLHttpRequests (their ThreadableLoader).
    pub fn XMLHttpRequestLoader(&self) -> Rc<RefCell<XMLHttpRequestLoader>> {
        self.xhr.clone()
    }
    /// The Page's document thread wake, which this Window's request
    /// transports call after posting their networking tasks.
    pub fn BindDocumentThreadWake(&self, wake: webapi_fetch::xml_http_request::DocumentThreadWake) {
        self.xhr.borrow_mut().BindDocumentThreadWake(wake);
    }
    /// The wrapper store's hand-off of a native request's completion,
    /// run by this Window's networking task.
    pub fn BindXMLHttpRequestCompletion(&mut self, completion: XMLHttpRequestCompletion) {
        self.xhr_completion = Some(completion);
    }
    /// The Window's media values (viewport and injected preferences).
    pub fn Viewport(&self) -> WindowViewport {
        self.scope.viewport.borrow().clone()
    }
    /// The shared media values the WebApiEngine updates without borrowing
    /// these bindings (a frame resize during this Window's script).
    pub fn ViewportCell(&self) -> std::rc::Rc<std::cell::RefCell<WindowViewport>> {
        self.scope.viewport.clone()
    }
    pub fn SetViewport(&mut self, width: f64, height: f64, scale: f64) {
        self.scope.viewport.borrow_mut().SetViewport(width, height, scale);
    }
    /// Inject a host preference; this binding never queries platform APIs.
    pub fn SetPreferredColorScheme(&mut self, preference: style::PreferredColorScheme) {
        self.scope.viewport.borrow_mut().preferred_color_scheme = preference;
    }
    pub fn SetPrefersReducedMotion(&mut self, preference: bool) {
        self.scope.viewport.borrow_mut().prefers_reduced_motion = preference;
    }
    pub fn SetForcedColors(
        &mut self,
        forced_colors: style::media_queries::forced_colors::ForcedColors,
    ) {
        self.scope.viewport.borrow_mut().forced_colors = forced_colors;
    }
    /// The frame's pointer-device Settings (WebViewImpl::
    /// ApplyWebPreferences from the host's WebPreferences).
    pub fn SetPointerDeviceSettings(
        &mut self,
        settings: style::media_queries::web_preferences::PointerDeviceSettings,
    ) {
        self.scope.viewport.borrow_mut().pointer_device = settings;
    }
    /// The embedder's User-Agent Client Hints metadata
    /// (NavigatorUA::userAgentData, navigator_ua.cc:14-38).
    pub fn SetUserAgentMetadata(
        &mut self,
        metadata: Rc<weborigin::user_agent_metadata::UserAgentMetadata>,
        platform: Rc<str>,
    ) {
        self.scope.navigator_platform = platform;
        self.scope.user_agent_metadata = metadata;
    }
    pub fn BootstrapSource() -> String {
        crate::WindowBootstrapSource()
    }
    /// ExecutionContext::GetTaskRunner (execution_context.h): the Window's
    /// task runner, held by a native poster on its own so posting never
    /// borrows these bindings (a running script call holds them).
    pub fn TaskRunner(&self) -> WindowTaskQueue {
        self.scope.host_tasks.clone()
    }
    pub fn EnqueueTask(&mut self, task: Box<dyn FnOnce()>, ready: Option<Rc<dyn Fn() -> bool>>) {
        self.scope.host_tasks.EnqueueTask(task, ready);
    }

    /// Cancellable native task on the same Window task source. EventHandler
    /// timers are task-runner timers, so DOMTimer's nesting clamp does not apply.
    pub fn EnqueueDelayedNativeTask(&mut self, delay: Duration, task: Box<dyn FnOnce()>) -> u64 {
        self.scope.host_tasks.EnqueueDelayedNativeTask(delay, task)
    }
    pub fn CancelNativeTask(&mut self, identity: u64) {
        self.scope.host_tasks.CancelNativeTask(identity);
    }

    // cpp: webapi/window_bindings.cc:354-360
    // Same host queue/readiness as EnqueueTask. Explicit runtime reborrowing
    // replaces C++ Page::Impl's retained JavaScriptRuntime pointer.
    pub fn EnqueueTaskWithRuntime(
        &mut self,
        task: RuntimeTask,
        ready: Option<Rc<dyn Fn() -> bool>>,
    ) {
        self.scope.host_tasks.EnqueueTaskWithRuntime(task, ready);
    }

    /// Prepare/poll runtime-owned resources before a task becomes runnable.
    /// Called without a Window borrow. Readiness must not execute page script.
    pub fn EnqueueTaskWithRuntimeReadiness(&mut self, task: RuntimeTask, ready: RuntimeTaskReady) {
        self.scope.host_tasks.EnqueueTaskWithRuntimeReadiness(task, ready);
    }

    pub fn SetTaskRegistrationFlusher(&mut self, flusher: TaskRegistrationFlusher) {
        self.task_registration_flusher = Some(flusher);
    }

    pub fn SetLocationNavigator(&mut self, navigator: LocationNavigator) {
        self.scope.location_navigator = Some(navigator);
    }

    pub fn SetURL(&mut self, input: String) {
        self.scope.location.SetURL(input);
    }

    /// WindowPerformance's ready Event Timing entries are reported to the
    /// Window store's PerformanceTimeline by `report`
    /// (WindowPerformance::ReportEventTimings, window_performance.cc:
    /// 1230-1284); other effects are traced by the Window area.
    pub(crate) fn BindPerformanceEffects(window: &Rc<RefCell<Self>>, report: Rc<dyn Fn(HostValue)>) {
        let timing = window.borrow().scope.performance_timing.clone();
        webapi_window::performance::BindEventTimingEffects(&timing, report);
    }
    /// The Window's clock and time origin.
    pub fn PerformanceTiming(&self) -> Rc<WindowPerformanceTiming> {
        self.scope.performance_timing.clone()
    }
    /// `window.performance`: the Window store's Performance wrapper.
    pub(crate) fn SetPerformanceWrapper(&mut self, wrapper: window_global::WrapperSource) {
        self.scope.performance_wrapper = Some(wrapper);
    }
    /// `window.scheduler`, `navigator.locks`, `navigator.permissions` and
    /// `navigator.storage`: the fetch area's objects in the Window store.
    pub(crate) fn SetScriptSupplementWrapper(&mut self, wrapper: Rc<dyn Fn(&'static str) -> Option<HostValue>>) {
        self.scope.script_supplement_wrapper = Some(wrapper);
    }
    /// The realm's interface prototype objects (the generated bootstrap's
    /// registry), for the Window-owned platform objects.
    pub(crate) fn SetInterfacePrototypes(&mut self, prototypes: window_global::InterfacePrototypes) {
        self.scope.interface_prototypes = Some(prototypes);
    }
    /// `window.getSelection()`: the document's Selection wrapper.
    pub(crate) fn SetSelectionWrapper(&mut self, wrapper: window_global::WrapperSource) {
        self.scope.selection_wrapper = Some(wrapper);
    }
    /// `visualViewport`, `screen.orientation`, `navigator.connection` and
    /// `navigator.userActivation`: the Window store's supplements.
    pub(crate) fn SetSupplementWrapper(&mut self, wrapper: window_global::SupplementWrapperSource) {
        self.scope.supplement_wrapper = Some(wrapper);
    }

    /// Whether `call` is a generated getter (`__domAttributeGetter`) or a
    /// generated member function's typed call whose receiver argument is a
    /// host object that is neither the global (id 0) nor a Window-owned
    /// platform object (`window_objects::ALL`, a superset of
    /// `bindings::GENERATED_RECEIVERS`): on this host, the current
    /// Document's own wrapper (the global host answers the current
    /// Document's id, `ObjectHost`).
    ///
    /// No Window branch can answer such a call, and it runs in the current
    /// Document's bindings (`self.dom`), as Blink's generated callback
    /// calls the receiver's C++ method directly:
    /// - every Window-object branch (`window_calls::SupplementGetter`,
    ///   `ScriptSupplementGetter`, `CryptoGetRandomValues`,
    ///   `NavigatorUADataGetHighEntropyValues`, `NavigatorSendBeacon`,
    ///   `ClipboardCall`, `DispatchWindowObject`, `WindowObjectReceiver`)
    ///   matches only a receiver in `window_objects::ALL` (through
    ///   `Unretained`, as here);
    /// - every Window-global branch (`WindowGlobalCall`, `WindowMember`,
    ///   so `IsWindowSupplementCall`) matches only the global's id 0,
    ///   undefined or null;
    /// - the remaining arms match other members (`chrome` methods,
    ///   `on*` EventHandlers, `__domHasInterface`, `__webcrypto`,
    ///   `__media`, `reportError`, `structuredClone`, the
    ///   `WINDOW_GLOBAL_NAMES`), another operation (kGet / kSet) or a
    ///   nonzero `call.receiver`. Only the Window natives
    ///   (`IsNative`, registered by name at run time) are not excluded by
    ///   this test, so every caller keeps their check before it.
    fn IsDocumentObjectCall(call: &HostCall<'_>) -> bool {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.symbol != HostSymbol::kNone
            || !(call.binding.is_some() || call.member == "__domAttributeGetter")
        {
            return false;
        }
        let Some(mut receiver) = call.arguments.first() else {
            return false;
        };
        while let HostValue::Retained(_, inner) = receiver {
            receiver = inner;
        }
        matches!(receiver, HostValue::Object(object)
            if object.id != 0 && !webapi_window::window_objects::ALL.contains(&object.id))
    }

    fn IsNative(&self, call: &HostCall<'_>) -> bool {
        call.receiver == 0 && call.symbol == HostSymbol::kNone && call.binding.is_none()
            && self.features.modules().natives.iter().any(|n| n.name == call.member)
    }

    /// A host call on the realm global: the Window's own members first
    /// (`WindowGlobalScope::Invoke`), a Window EventHandler attribute read
    /// through the realm's fixed `on*` global (the Window store's attribute
    /// event listener, as the generated accessor reads it), then the
    /// Document's (or the Window store's) bindings.
    fn invoke(
        &mut self,
        call: &HostCall<'_>,
        mut runtime: Option<&mut dyn JavaScriptHostRuntime>,
    ) -> HostResult {
        if call.operation == HostOperation::kGet && self.IsNative(call) {
            return webapi_bindings::host_result::method(0, call.member);
        }
        // A generated call on a Document object: `scope.Invoke` and the
        // EventHandler access below both decline it and `InvocationDOM`
        // selects the current Document's bindings
        // (`IsDocumentObjectCall`); the IsNative arm above answers kGet only.
        if Self::IsDocumentObjectCall(call) {
            let bindings = self.dom.clone();
            let mut bindings = bindings.borrow_mut();
            return match runtime {
                Some(runtime) => bindings.InvokeWithRuntime(call, runtime),
                None => bindings.Invoke(call),
            };
        }
        if let Some(result) = self.scope.Invoke(call, runtime.as_deref_mut()) {
            return result;
        }
        if let Some((member, arguments)) = window_global::WindowEventHandlerAccess(call) {
            let handler = HostCall {
                receiver: 0,
                operation: HostOperation::kCall,
                member,
                symbol: HostSymbol::kNone,
                arguments: &arguments,
                binding: None,
            };
            let window = self.window_dom.clone();
            let mut window = window.borrow_mut();
            return match runtime {
                Some(runtime) => window.InvokeWithRuntime(&handler, runtime),
                None => window.Invoke(&handler),
            };
        }
        let bindings = self.InvocationDOM(call);
        let mut bindings = bindings.borrow_mut();
        match runtime {
            Some(runtime) => bindings.InvokeWithRuntime(call, runtime),
            None => bindings.Invoke(call),
        }
    }
}

impl JavaScriptHostBindings for WindowJavaScriptBindings {
    fn DocumentHostObjectId(&self) -> Option<HostObjectId> {
        Some(self.scope.document_id)
    }
    fn IsWindowHost(&self) -> bool {
        true
    }
    /// The current Document's (its DOM bindings answer).
    fn NativeDocumentOwner(&self) -> Option<Rc<dyn std::any::Any>> {
        self.dom.try_borrow().ok()?.NativeDocumentOwner()
    }
    fn ArgumentNamespace(&self, call: &HostCall<'_>) -> Option<JavaScriptHostObjectNamespace> {
        // A generated call on a Document object answers in the Document's
        // namespace: AnswersInGlobalNamespace and IsWindowSupplementCall
        // both decline it (`IsDocumentObjectCall`); only a Window native of
        // the same name would answer in the global namespace.
        if Self::IsDocumentObjectCall(call) {
            return if self.IsNative(call) { None } else { self.dom_namespace.Upgrade() };
        }
        // A generated member of a Window-owned object answers with the
        // Window's own objects (navigator.plugins): its result stays in the
        // global namespace.
        if window_global::AnswersInGlobalNamespace(call) || self.IsNative(call) {
            return None;
        }
        if self.IsWindowSupplementCall(call) {
            self.window_namespace.Upgrade()
        } else {
            self.dom_namespace.Upgrade()
        }
    }
    fn BindTaskAttributionTracker(
        &mut self,
        tracker: Rc<dom_values::task_attribution::TaskAttributionTracker>,
    ) {
        self.dom.borrow_mut().BindTaskAttributionTracker(tracker);
    }

    fn OwnsGlobalHostObject(&self, id: HostObjectId) -> bool {
        webapi_window::window_objects::ALL.contains(&id)
    }
    fn ArgumentPolicy(
        &self,
        receiver: HostObjectId,
        member: &str,
    ) -> javascript::javascript_runtime::HostArgumentPolicy {
        self.dom.borrow().ArgumentPolicy(receiver, member)
    }
    fn BindingArgumentPolicy(
        &self,
        receiver: HostObjectId,
        member: HostBindingMember,
    ) -> javascript::javascript_runtime::HostArgumentPolicy {
        self.dom.borrow().BindingArgumentPolicy(receiver, member)
    }
    // The generated bootstrap's member functions name the realm's
    // registration entries, which the DOM bindings hold.
    fn BindingMember(
        &self,
        interface: &str,
        member: u32,
        kind: HostBindingKind,
    ) -> Option<HostBindingMember> {
        self.dom.borrow().BindingMember(interface, member, kind)
    }
    fn ObjectTraceSource(
        &self,
    ) -> Option<Rc<dyn javascript::javascript_runtime::HostObjectTraceSource>> {
        self.dom.borrow().ObjectTraceSource()
    }

    fn ExceptionHandler(&self) -> Option<HostExceptionHandler> {
        self.dom.try_borrow().ok()?.ExceptionHandler()
    }

    fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        // SubtleCrypto (Blink modules/crypto): completion wakes the document
        // thread. The Window settles the promise in a task (CryptoResultImpl).
        if call.receiver == 0
            && call.operation == HostOperation::kCall
            && call.symbol == HostSymbol::kNone
            && call.binding.is_none()
            && call.member == window_global::WEB_CRYPTO_NATIVE
        {
            let provider = self.scope.crypto.clone()?;
            let arguments = call.arguments.to_vec();
            let tasks = self.scope.host_tasks.clone();
            let wake = self.xhr.borrow().DocumentWake();
            return Some(Box::new(move |_runtime| {
                let operation = match webapi_bindings::web_crypto::StartCryptoOperation(&*provider, &arguments, wake) {
                    Ok(operation) => operation,
                    Err(failure) => return failure,
                };
                let slot = operation.Slot();
                tasks.EnqueueTaskWithRuntime(
                    Box::new(move |runtime, realm| {
                        if let Some((complete, arguments)) = operation.Settlement() {
                            let _ = runtime.Call(realm, &complete, &HostValue::default(), &arguments);
                        }
                    }),
                    Some(Rc::new(move || slot.IsReady())),
                );
                HostResult::default()
            }));
        }
        if call.receiver == 0 && call.operation == HostOperation::kCall
            && call.symbol == HostSymbol::kNone && call.binding.is_none()
        {
            if let Some(native) = self.features.modules().natives.iter().find(|n| n.name == call.member) {
                if !self.natives.contains_key(native.name) {
                    self.natives.insert(native.name, (native.create)(self));
                }
                return Some(self.natives[native.name].prepare(self, call.arguments));
            }
        }
        // A generated call on a Document object (`document.body`,
        // `document.getElementById(...)`): the media, reportError,
        // structuredClone and supplement arms below and every arm of
        // `scope.Prepare` decline it (`WindowPreparation::Document`), and
        // `InvocationDOM` selects the current Document's bindings
        // (`IsDocumentObjectCall`); the natives were checked above.
        if Self::IsDocumentObjectCall(call) {
            let bindings = self.dom.clone();
            let mut bindings = bindings.borrow_mut();
            return bindings.PrepareInvocation(call);
        }
        // HTMLMediaElement's native (Blink core/html/media over the `media`
        // engine): the element's algorithms run synchronously; pipeline and
        // network results arrive as Window tasks (`BindMedia`).
        if call.receiver == 0
            && call.operation == HostOperation::kCall
            && call.symbol == HostSymbol::kNone
            && call.binding.is_none()
            && call.member == window_global::MEDIA_NATIVE
        {
            let arguments = call.arguments.to_vec();
            let media = self.media.as_ref().map(|(media, _, _)| media.clone());
            return Some(Box::new(move |_runtime| match media {
                Some(media) => media.Invoke(&arguments),
                None => HostResult::default(),
            }));
        }
        // Error handlers can synchronously call back into this Window.
        if call.receiver == 0
            && call.operation == HostOperation::kCall
            && call.symbol == HostSymbol::kNone
            && call.binding.is_none()
            && call.member == "reportError"
        {
            if let Some(error) = call.arguments.first().cloned() {
                return Some(Box::new(move |runtime| runtime.ReportException(&error)));
            }
        }
        // UniversalGlobalScope::structuredClone: serialization reaches the
        // realm's platform-object delegates and a failure constructs the
        // DataCloneError DOMException through the generated constructor (a
        // host call), so it runs as a continuation, outside this host's
        // borrow.
        if call.receiver == 0
            && call.operation == HostOperation::kCall
            && call.symbol == HostSymbol::kNone
            && call.binding.is_none()
            && call.member == "structuredClone"
            && !call.arguments.is_empty()
        {
            // The Window owns MessagePorts even when its initial Document
            // has been replaced (universal_global_scope.cc:74-110).
            return self.window_dom.borrow_mut().PrepareInvocation(call);
        }
        // Partial interfaces on Window and its own objects live in the
        // original Window namespace across initial-document replacement.
        if call.member == "__domAttributeGetter"
            && !self.features.modules().supplements.is_empty()
            && (window_calls::WindowObjectReceiver(call).is_some()
                || window_calls::WindowGlobalCall(call).is_some())
        {
            if let Some(result) = self.window_dom.borrow().PrepareSupplement(call) {
                return Some(result);
            }
        }
        match self.scope.Prepare(call) {
            WindowPreparation::Continuation(continuation) => Some(continuation),
            WindowPreparation::InInvoke => None,
            WindowPreparation::Document => {
                self.InvocationDOM(call).borrow_mut().PrepareInvocation(call)
            }
        }
    }
    fn GlobalNames(&self) -> Vec<String> {
        self.globals.clone()
    }
    fn IsGlobalOperation(&self, name: &str) -> bool {
        window_global::IsGlobalOperation(name)
            || (self.scope.crypto.is_some() && name == window_global::WEB_CRYPTO_NATIVE)
            || self.features.modules().natives.iter().any(|n| n.name == name)
    }
    fn IsGlobalSameObjectAttribute(&self, name: &str) -> bool {
        window_global::IsGlobalSameObjectAttribute(name)
    }
    // Performance.prototype.now is this native function (`window_global::
    // PerformanceNow`). The timing owner is fixed for this Window's lifetime.
    fn GlobalNativeNumberOperation(
        &self,
        name: &str,
    ) -> Option<(&'static str, Rc<dyn Fn() -> f64>)> {
        if name != "__performanceNow" {
            return None;
        }
        Some(("now", window_global::PerformanceNow(&self.scope.performance_timing)))
    }
    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
        self.invoke(call, None)
    }
    fn InvokeWithRuntime(
        &mut self,
        call: &HostCall<'_>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        self.invoke(call, Some(runtime))
    }
    fn UsesOrdinaryProperties(&self, id: u64) -> bool {
        // Window still supplies Document's location/URL/cookie/domain access
        // through property interception. Its other DOM wrappers use the
        // already installed ordinary IDL descriptors supplied by DOM (the
        // Window store's Performance among them: reading performance.now is
        // a property load). Location, Navigator, Screen and the plugin
        // arrays are ordinary platform objects of the generated Window-area
        // interfaces.
        webapi_window::bindings::GENERATED_RECEIVERS.contains(&id)
            || (id != self.scope.document_id && self.dom.borrow().UsesOrdinaryProperties(id))
    }
    fn PrototypeFor(&mut self, id: u64) -> HostResult {
        if let Some(result) = self.scope.PrototypeFor(id) {
            return result;
        }
        self.dom.borrow_mut().PrototypeFor(id)
    }
    // The generated bootstrap's registrations belong to the DOM bindings.
    fn InstallInterfacePrototype(&mut self, name: &str, prototype: JavaScriptValue) {
        self.dom.borrow_mut().InstallInterfacePrototype(name, prototype);
    }
    fn RegisterBindingFunction(&mut self, name: &str, function: JavaScriptFunction) {
        self.dom.borrow_mut().RegisterBindingFunction(name, function);
    }
}
