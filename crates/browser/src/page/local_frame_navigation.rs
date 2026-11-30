//! LocalFrame's DocumentLoader/LocalDOMWindow assembly. Documents retain their
//! own parser, bindings, globals and task queues; the Page supplies the Agent's
//! one JavaScript runtime and drives all Frames from its existing task turn.
//! Source: frame_loader.cc::CommitDocumentLoader, document_loader.cc::InitializeWindow,
//! local_dom_window.cc::InstallNewDocument, script_controller.cc::WindowProxy.
use super::local_frame::{LocalFrame, LocalFrameDomain};
use super::*;
use dom::content_frames::ContentFrameSource;
use dom::frame_owner_loading::{FrameOwnerLoadEffect, FrameOwnerLoadError, FrameOwnerNavigation};

use javascript::script_engine::{ScriptExecutor, ScriptExecutorHandle};
use super::opening::{LoaderHost, RouteLoaderEffects};
use loader::{LoaderCommitRequest, LoaderEffect, LoaderResourceReport};
use script_loading::{
    LoaderCommittedDocument, LoaderDocumentServices, LoaderScriptHost, LoaderScriptServices,
    ParserServices, ScriptLoadingHost,
};

/// ScriptController's lazy main-world context factory. Sharing this service
/// shares an Agent runtime, never another Frame's global or Document binding.
pub(super) struct LocalFrameScriptFactory {
    pub(super) script: Weak<RefCell<ScriptEngine>>,
    pub(super) xhr: Rc<RefCell<Box<dyn xhr_transport::XMLHttpRequestTransport>>>,
    pub(super) user_agent: String,
    root: RefCell<RootWindowScriptBindings>,
}
struct RootWindowScriptBindings {
    bindings: Weak<RefCell<DOMJavaScriptBindings>>,
    window: Weak<RefCell<WindowJavaScriptBindings>>,
    interaction: Weak<crate::interaction_services::PageInteraction>,
}
impl LocalFrameScriptFactory {
    pub(super) fn new(
        script: Weak<RefCell<ScriptEngine>>,
        xhr: Rc<RefCell<Box<dyn xhr_transport::XMLHttpRequestTransport>>>,
        user_agent: String,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
        window: &Rc<RefCell<WindowJavaScriptBindings>>,
        interaction: &Rc<crate::interaction_services::PageInteraction>,
    ) -> Self {
        Self {
            script,
            xhr,
            user_agent,
            root: RefCell::new(RootWindowScriptBindings {
                bindings: Rc::downgrade(bindings),
                window: Rc::downgrade(window),
                interaction: Rc::downgrade(interaction),
            }),
        }
    }
    // LocalDOMWindow::InstallNewDocument / LocalWindowProxyManager::UpdateDocument:
    // the Frame service survives navigation, but every access uses its current
    // Window and Document. These aliases borrow the published owners; they never
    // retain a second Window or a Document's state.
    pub(super) fn RebindRootWindow(
        &self,
        bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
        window: &Rc<RefCell<WindowJavaScriptBindings>>,
        interaction: &Rc<crate::interaction_services::PageInteraction>,
    ) {
        *self.root.borrow_mut() = RootWindowScriptBindings {
            bindings: Rc::downgrade(bindings),
            window: Rc::downgrade(window),
            interaction: Rc::downgrade(interaction),
        };
    }
    pub(super) fn RootDOMBindings(&self) -> Option<Rc<RefCell<DOMJavaScriptBindings>>> {
        self.root.borrow().bindings.upgrade()
    }
    pub(super) fn RootWindowBindings(&self) -> Option<Rc<RefCell<WindowJavaScriptBindings>>> {
        self.root.borrow().window.upgrade()
    }
    pub(super) fn RootInteraction(
        &self,
    ) -> Option<Rc<crate::interaction_services::PageInteraction>> {
        self.root.borrow().interaction.upgrade()
    }
}
struct PendingFrameExecutor {
    script: Weak<RefCell<ScriptEngine>>,
    realm: RefCell<Option<JavaScriptRealm>>,
}
impl ScriptExecutor for PendingFrameExecutor {
    fn SupportsModules(&self) -> bool {
        self.script
            .upgrade()
            .expect("live Agent")
            .borrow()
            .SupportsModules()
    }
    fn SetModuleCompilationWake(
        &self,
        wake: Option<javascript::javascript_runtime::JavaScriptModuleCompilationWake>,
    ) {
        self.script
            .upgrade()
            .expect("live Agent")
            .borrow_mut()
            .SetModuleCompilationWake(wake);
    }
    fn WithRuntimeAndRealm(
        &self,
        callback: &mut dyn FnMut(&mut dyn JavaScriptRuntime, &JavaScriptRealm),
    ) {
        let script = self.script.upgrade().expect("live Agent");
        let realm = self
            .realm
            .borrow()
            .clone()
            .expect("Window committed before script execution");
        callback(script.borrow_mut().RuntimeMut(), &realm);
    }
}
#[derive(Default)]
pub(super) struct LocalFrameNavigation {
    pub(super) pending_history_restore: Option<Arc<navigation_history::HistoryItemSnapshot>>,
    pub(super) committed_history_restore: Option<Arc<navigation_history::HistoryItemSnapshot>>,
    pending: Option<FrameOwnerNavigation>,
    parent_delay: Option<dom::load_event_delay_count::LoadEventDelayLease>,
    srcdoc: Rc<[u16]>,
    active: Option<Rc<FrameDocumentLoader>>,
    pub(super) window: Option<Rc<super::local_frame_window::LocalFrameWindow>>,
    pub(super) proxy: Option<javascript::javascript_runtime::HostValue>,
}
/// One child navigation (Chromium's child-frame DocumentLoader). Its request
/// context exists from the start; the Document, its resource clients, the
/// frame runtime and the script executor are created when the navigation
/// commits (DocumentLoader::CommitNavigation -> InstallNewDocument).
struct FrameDocumentLoader {
    frame: Weak<LocalFrame>,
    page: Weak<PageState>,
    /// The request context this navigation fetches with before commit.
    navigation_fetcher: Rc<ResourceFetcher>,
    document: std::cell::OnceCell<Rc<DocumentEngine>>,
    resources: std::cell::OnceCell<Rc<DocumentResourceFetcher>>,
    constraints: Rc<RefCell<ConstraintSpace>>,
    engine: RefCell<LoaderEngine>,
    window: std::cell::OnceCell<Rc<super::local_frame_window::LocalFrameWindow>>,
    script_executor: std::cell::OnceCell<Option<Rc<PendingFrameExecutor>>>,
    executor: std::cell::OnceCell<Option<ScriptExecutorHandle>>,
    client: Rc<RefCell<FrameLoadClient>>,
    dynamic: RefCell<Option<Rc<script_loading::dynamic_scripts::DynamicScriptTasks>>>,
    navigation: FrameOwnerNavigation,
    cancelled: Cell<bool>,
    committed: Cell<bool>,
    runtime: std::cell::OnceCell<Rc<super::local_frame::LocalFrameRuntime>>,
}
struct FrameLoadClient {
    page: Weak<PageState>,
    frame: Weak<LocalFrame>,
}
impl ScriptLoadClient for FrameLoadClient {
    fn DidPumpParser(&mut self) {
        if let Some(frame) = self.frame.upgrade() {
            if let Some(runtime) = frame.runtime.borrow().clone() {
                dom::attribute_lifecycle::DrainAttributeLifecycle(&runtime.document.Handle());
            }
            frame.MarkNavigationDirty();
        }
    }
    fn DidApplyStyleSheet(&mut self, _: &str) {
        self.DidPumpParser();
    }
    fn DidReportScriptError(&mut self, error: &JavaScriptException) {
        if let Some(page) = self.page.upgrade() {
            page.client.borrow_mut().DidReportScriptError(error);
        }
    }
    fn DidFailResource(&mut self, url: &str, error: &str) {
        if let Some(page) = self.page.upgrade() {
            page.client.borrow_mut().DidFail(&format!("{url}: {error}"));
        }
    }
}
impl LocalFrameNavigation {
    pub(super) fn HasPendingNavigation(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn LoadType(&self) -> Option<navigation_history::FrameLoadType> {
        Some(self.active.as_ref()?.navigation.load_type)
    }
    pub(super) fn StopLoading(&mut self) {
        self.pending = None;
        self.parent_delay = None;
        if let Some(active) = self.active.take() {
            active.Cancel();
        }
    }
}
struct FormTaskRunner {
    window: Weak<RefCell<WindowJavaScriptBindings>>,
    page: Weak<PageState>,
}
struct FormTask(Rc<RefCell<Option<Box<dyn FnOnce()>>>>);
impl interaction::default::core::loader::frame_navigation_lifecycle::CancellableNavigationTask
    for FormTask
{
    fn IsActive(&self) -> bool {
        self.0.borrow().is_some()
    }
    fn Cancel(&self) {
        self.0.borrow_mut().take();
    }
}
impl interaction::default::core::loader::frame_navigation_lifecycle::FormSubmissionTaskRunner
    for FormTaskRunner
{
    fn PostDOMManipulationTask(&self, task: Box<dyn FnOnce()>) -> Rc<dyn interaction::default::core::loader::frame_navigation_lifecycle::CancellableNavigationTask>{
        let task = Rc::new(RefCell::new(Some(task)));
        if let Some(window) = self.window.upgrade() {
            let callback = task.clone();
            window.borrow_mut().EnqueueDelayedNativeTask(
                std::time::Duration::ZERO,
                Box::new(move || {
                    let task = callback.borrow_mut().take();
                    if let Some(task) = task {
                        task();
                    }
                }),
            );
        } else if let Some(page) = self.page.upgrade() {
            let document = page.document.borrow().GetDocument().RootHandle();
            page.popup_tasks.Post(
                document,
                0.0,
                super::popup_tasks::PageInteractionTask::FormNavigation(task.clone()),
            );
        }
        Rc::new(FormTask(task))
    }
}
pub(super) struct FormNavigationPreparation {
    domain: Weak<LocalFrameDomain>,
    source: u64,
}
impl FormNavigationPreparation {
    pub(super) fn new(domain: &Rc<LocalFrameDomain>, source: u64) -> Self {
        Self {
            domain: Rc::downgrade(domain),
            source,
        }
    }
}
impl interaction::FormNavigationPreparation for FormNavigationPreparation {
    fn Prepare(
        &self,
        target: &super::NavigationTarget,
        events: &dyn interaction::default::core::loader::frame_navigation_lifecycle::FrameLifecycleEventDispatcher,
    ) -> bool {
        let Some(domain) = self.domain.upgrade() else {
            return false;
        };
        let Some(target) = domain.ResolveNavigationTarget(self.source, target) else {
            return true;
        };
        let frame = domain.Frame(target);
        let lifecycle = frame.as_ref().map_or_else(
            || domain.navigation_lifecycle.clone(),
            |frame| frame.navigation_lifecycle.clone(),
        );
        if !lifecycle.IsNavigationAllowed() {
            return false;
        }
        if let Some(document) = domain.Document(target) {
            if target == self.source {
                let mut cancellation = document.borrow().GetDocument().BeginCancelParsing(true);
                loop {
                    use dom::document_parser_lifecycle::CancelParsingStage;
                    match cancellation.Next() {
                        CancelParsingStage::RegisterParserAbortedStickyFeature => {
                            lifecycle.RegisterParserAbortedStickyFeature()
                        }
                        CancelParsingStage::ReadyStateChanged => events.DispatchReadyStateChanged(),
                        CancelParsingStage::CancelledHttpRefresh => {}
                        CancelParsingStage::Done => break,
                    }
                }
            }
            document
                .borrow()
                .GetDocument()
                .CancelPendingJavaScriptUrls();
        }
        lifecycle.ClearClientNavigation();
        if let Some(frame) = frame {
            frame.navigation.borrow_mut().pending = None;
        }
        true
    }
}
impl LocalFrameDomain {
    pub(super) fn ResolveNavigationTarget(
        &self,
        source: u64,
        target: &super::NavigationTarget,
    ) -> Option<u64> {
        use super::NavigationTarget;
        match target {
            NavigationTarget::SelfFrame => Some(source),
            NavigationTarget::Parent => {
                Some(self.Frame(source).map_or(self.root, |frame| frame.parent))
            }
            NavigationTarget::Top => Some(self.root),
            NavigationTarget::NewContext => None,
            NavigationTarget::Named(name) => {
                fn find(domain: &LocalFrameDomain, parent: u64, name: &[u16]) -> Option<u64> {
                    for frame in domain.Children(parent) {
                        if frame.name.borrow().as_ref() == name {
                            return Some(frame.state.Identity());
                        }
                        if let Some(found) = find(domain, frame.state.Identity(), name) {
                            return Some(found);
                        }
                    }
                    None
                }
                let name = name.encode_utf16().collect::<Vec<_>>();
                let current = self
                    .Frame(source)
                    .filter(|frame| frame.name.borrow().as_ref() == name.as_slice())
                    .map(|frame| frame.state.Identity());
                current
                    .or_else(|| find(self, source, &name))
                    .or_else(|| find(self, self.root, &name))
            }
        }
    }
    /// FrameTree::FindFrameForNavigation resolves reserved names and named
    /// descendants against the same native owners used by WindowProxy.
    pub(super) fn RouteTargetNavigation(
        &self,
        source: u64,
        mut request: NavigationRequest,
        scheduling: Option<interaction::FormSubmissionScheduling>,
    ) {
        let target = self.ResolveNavigationTarget(source, &request.target);
        let external = target.is_none();
        let target = target.unwrap_or(source);
        let target_frame = self.Frame(target);
        let lifecycle = target_frame.as_ref().map_or_else(
            || self.navigation_lifecycle.clone(),
            |frame| frame.navigation_lifecycle.clone(),
        );
        if !lifecycle.IsNavigationAllowed() {
            return;
        }
        let window = if target == self.root {
            self.script_factory
                .get()
                .and_then(|factory| factory.RootWindowBindings())
                .map_or_else(Weak::new, |window| Rc::downgrade(&window))
        } else {
            target_frame
                .as_ref()
                .and_then(|frame| {
                    frame
                        .navigation
                        .borrow()
                        .window
                        .as_ref()
                        .map(|window| Rc::downgrade(window.web_api.WindowBindings()))
                })
                .unwrap_or_default()
        };
        let Some(page) = self.page.upgrade() else {
            return;
        };
        let weak_domain = Rc::downgrade(page.local_frames.get().unwrap());
        let generation = target_frame.as_ref().map(|frame| frame.generation.get());
        let document = self
            .Document(source)
            .map(|document| Rc::downgrade(&document));
        let task_token = scheduling
            .as_ref()
            .map(|scheduling| scheduling.task.clone());
        let runner = FormTaskRunner {
            window,
            page: self.page.Downgrade(),
        };
        let navigate = Box::new(move || {
            let Some(domain) = weak_domain.upgrade() else {
                return;
            };
            if let Some(scheduling) = scheduling {
                let Some(document) = document.as_ref().and_then(Weak::upgrade) else {
                    return;
                };
                let valid = {
                    let owner = document.borrow();
                    let document = owner.GetDocument();
                    scheduling.task.IsCurrent()
                        && document.Token() == scheduling.document_token
                        && document.IsActive()
                        && document
                            .FindNodeById(scheduling.form_owner.Id())
                            .is_some_and(|index| {
                                document.NodeHandle(index) == scheduling.form_owner
                                    && document.IsConnectedToDocument(index)
                            })
                };
                if !valid {
                    return;
                }
            }
            if external {
                if let Some(page) = domain.page.upgrade() {
                    page.client.borrow_mut().DidRequestNavigation(&request);
                }
            } else if target == domain.root {
                request.target = NavigationTarget::SelfFrame;
                if let Some(page) = domain.page.upgrade() {
                    page.client.borrow_mut().DidRequestNavigation(&request);
                }
            } else if let Some(frame) = domain.Frame(target) {
                if frame.generation.get() != generation.unwrap()
                    || frame.state.Lifecycle().GetState()
                        != dom::frame_lifecycle::FrameLifecycleState::Attached
                {
                    return;
                }
                frame.RequestScriptNavigationRequest(
                    request.request,
                    if request.replace_history {
                        navigation_history::FrameLoadType::ReplaceCurrentItem
                    } else {
                        navigation_history::FrameLoadType::Standard
                    },
                );
            }
        });
        if external {
            interaction::default::core::loader::frame_navigation_lifecycle::FrameNavigationLifecycle::PostFormSubmissionTask(&runner, task_token, navigate);
        } else {
            // The target Frame and originating form independently version the
            // task, matching replacement and cross-target cancellation.
            let cancel =
                lifecycle.ScheduleFormSubmissionTaskWithToken(&runner, task_token, navigate);
            drop(cancel);
        }
    }

    pub(super) fn RouteNavigationEffect(
        &self,
        effect: &FrameOwnerLoadEffect,
    ) -> Result<(), FrameOwnerLoadError> {
        match effect {
            FrameOwnerLoadEffect::Navigate { frame, navigation }
            | FrameOwnerLoadEffect::StartNavigation { frame, navigation } => {
                let target = self
                    .Frame(frame.State().Identity())
                    .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
                if target.state.Owner() != Some(navigation.owner) {
                    return Err(FrameOwnerLoadError::WrongOwnerDocument);
                }
                {
                    let mut pending = target.navigation.borrow_mut();
                    if pending.parent_delay.is_none() {
                        if let Some(parent) = target.owner_document.upgrade() {
                            let parent = parent.borrow();
                            let doc = parent.GetDocument();
                            pending.parent_delay = Some(
                                doc.LoadEventDelayCounterForDocument(doc.RootHandle())
                                    .Acquire(),
                            );
                        }
                    }
                }
                let mut navigation = navigation.clone();
                self.RestoreChildNavigation(&target, &mut navigation);
                target.navigation.borrow_mut().pending = Some(navigation);
                target.MarkNavigationDirty();
                Ok(())
            }
            FrameOwnerLoadEffect::SrcDocChanged {
                frame_identity,
                value,
            } => {
                let frame = self
                    .Frame(*frame_identity)
                    .ok_or(FrameOwnerLoadError::UnexpectedCreatedFrame)?;
                frame.navigation.borrow_mut().srcdoc = value.clone();
                Ok(())
            }
            _ => Err(FrameOwnerLoadError::HostEffect),
        }
    }
    /// Each Page rendering opportunity (BeginMainFrame) covers every attached
    /// LocalFrame, since the main LocalFrameView lifecycle updates child local
    /// frames, so each committed child loader reaches its first rendering
    /// opportunity with the Page. Without it a child's DOMContentLoaded and
    /// load wait on a rendering gate that never opens.
    pub(super) fn DidBeginRendering(&self) {
        let frames: Vec<_> = self.frames.borrow().values().cloned().collect();
        for frame in frames {
            let active = frame.navigation.borrow().active.clone();
            if let Some(active) = active {
                let committed = active.committed.get();
                let engine = active.engine.try_borrow();
                browser_tracing::instant(
                    "loader",
                    "ChildFrameRenderingOpportunity",
                    &[
                        ("committed", committed as u8 as f64),
                        ("engine_available", engine.is_ok() as u8 as f64),
                    ],
                );
                if let (true, Ok(engine)) = (committed, engine) {
                    engine.DidBeginRendering();
                }
            }
        }
    }
    pub(super) fn HasPendingNavigations(&self) -> bool {
        self.frames.borrow().values().any(|frame| {
            let navigation = frame.navigation.borrow();
            navigation.pending.is_some()
                || navigation
                    .active
                    .as_ref()
                    .is_some_and(|active| active.engine.borrow().IsLoading())
        })
    }
    /// This entry runs after the current JS/DOM invocation has unwound, just as
    /// a browser-process navigation commit enters the renderer as a new task.
    pub(super) fn AdvanceNavigations(&self, milliseconds: f64) -> io::Result<()> {
        let frames: Vec<_> = self.frames.borrow().values().cloned().collect();
        for frame in frames {
            let pending = frame.navigation.borrow_mut().pending.take();
            if let Some(pending) = pending {
                if !pending.load_type.IsTraversal() {
                    if let Some(page) = self.page.upgrade() {
                        page.SaveHistoryState();
                    }
                }
                let next = FrameDocumentLoader::Create(&frame, pending, self.script_factory.get())?;
                let previous = frame.navigation.borrow_mut().active.replace(next.clone());
                if let Some(previous) = previous {
                    previous.Cancel();
                }
                frame.state.SetIsLoading(true);
                next.Start()?;
            }
            let active = frame.navigation.borrow().active.clone();
            if let Some(active) = active {
                active.Advance(milliseconds)?;
            } else if let Some(window) = frame.navigation.borrow().window.clone() {
                window.RunTaskTurn(milliseconds);
            }
        }
        Ok(())
    }
}
impl LocalFrame {
    pub(super) fn WindowPerformanceTiming(
        &self,
    ) -> Option<Rc<webapi::window_bindings::WindowPerformanceTiming>> {
        Some(self.window_performance_timing.borrow().clone())
    }
    pub(super) fn MarkNavigationDirty(&self) {
        if let Some(domain) = self.domain.upgrade() {
            domain.dirty.set(true);
            if let Some(page) = domain.page.upgrade() {
                page.dirty.set(true);
                page.scroll_only.set(false);
                if let Some(runtime) = self.runtime.borrow().as_ref() {
                    runtime
                        .document
                        .borrow()
                        .GetDocument()
                        .Lifecycle()
                        .ScheduleVisualUpdate();
                }
            }
        }
    }
    pub(super) fn NavigationLoadType(&self) -> Option<navigation_history::FrameLoadType> {
        self.navigation.borrow().LoadType()
    }
    pub(super) fn RequestScriptNavigation(&self, url: String, replace: bool) {
        self.RequestScriptNavigationWithLoadType(
            url,
            if replace {
                navigation_history::FrameLoadType::ReplaceCurrentItem
            } else {
                navigation_history::FrameLoadType::Standard
            },
        );
    }
    pub(super) fn RequestScriptNavigationWithLoadType(
        &self,
        url: String,
        load_type: navigation_history::FrameLoadType,
    ) {
        self.RequestScriptNavigationRequest(
            URLRequest {
                url,
                ..Default::default()
            },
            load_type,
        );
    }
    pub(super) fn RequestScriptNavigationRequest(
        &self,
        request: URLRequest,
        load_type: navigation_history::FrameLoadType,
    ) {
        let Some(domain) = self.domain.upgrade() else {
            return;
        };
        let Some(parent) = self.owner_document.upgrade() else {
            return;
        };
        let Some(runtime) = self.runtime.borrow().clone() else {
            return;
        };
        let Some(owner) = self.state.Owner() else {
            return;
        };
        let policy = {
            let parent = parent.borrow();
            let doc = parent.GetDocument();
            let Some(node) = doc.FindNodeById(owner.Id()) else {
                return;
            };
            let Some(policy) = doc.FrameOwnerPolicy(node) else {
                return;
            };
            policy
        };
        let navigation = FrameOwnerNavigation {
            owner,
            request: dom::frame_owner_loading::FrameOwnerResourceRequest {
                url: runtime
                    .document
                    .borrow()
                    .GetDocument()
                    .CompleteURLValue(&request.url),
                method: request.method,
                referrer: request.referrer,
                headers: request.headers,
                body: request.body,
                encoded_body: request.encoded_body,
                navigation: request.navigation,
                referrer_policy: match runtime.resources.ReferrerPolicy() {
                    url_loader::ReferrerPolicy::NoReferrer => {
                        navigation_history::ReferrerPolicy::Never
                    }
                    url_loader::ReferrerPolicy::NoReferrerWhenDowngrade => {
                        navigation_history::ReferrerPolicy::NoReferrerWhenDowngrade
                    }
                    url_loader::ReferrerPolicy::Origin => {
                        navigation_history::ReferrerPolicy::Origin
                    }
                    url_loader::ReferrerPolicy::OriginWhenCrossOrigin => {
                        navigation_history::ReferrerPolicy::OriginWhenCrossOrigin
                    }
                    url_loader::ReferrerPolicy::SameOrigin => {
                        navigation_history::ReferrerPolicy::SameOrigin
                    }
                    url_loader::ReferrerPolicy::StrictOrigin => {
                        navigation_history::ReferrerPolicy::StrictOrigin
                    }
                    url_loader::ReferrerPolicy::StrictOriginWhenCrossOrigin => {
                        navigation_history::ReferrerPolicy::StrictOriginWhenCrossOrigin
                    }
                    url_loader::ReferrerPolicy::UnsafeUrl => {
                        navigation_history::ReferrerPolicy::Always
                    }
                },
                trust_token: None,
                bypass_cache: false,
                skip_service_worker: false,
            },
            policy,
            load_type,
            reason: dom::frame_owner_loading::FrameOwnerNavigationReason::FrameNavigation,
            is_container_initiated: false,
        };
        let Some(frame) = domain.Frame(self.state.Identity()) else {
            return;
        };
        domain
            .RouteNavigationEffect(&FrameOwnerLoadEffect::StartNavigation { frame, navigation })
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    pub(super) fn StopNavigation(&self) {
        let active = self.navigation.borrow_mut().active.take();
        self.navigation.borrow_mut().pending = None;
        if let Some(active) = active {
            active.Cancel();
        }
        if let Some(window) = self.navigation.borrow_mut().window.take() {
            window
                .document
                .borrow()
                .GetDocument()
                .SetLifecycleActive(false);
            if let Ok(mut bindings) = window.web_api.WindowBindings().try_borrow_mut() {
                bindings.ResetForNewWindow();
            }
        }
    }
}
impl FrameDocumentLoader {
    fn Create(
        frame: &Rc<LocalFrame>,
        navigation: FrameOwnerNavigation,
        _factory: Option<&Rc<LocalFrameScriptFactory>>,
    ) -> io::Result<Rc<FrameDocumentLoader>> {
        let domain = frame
            .domain
            .upgrade()
            .ok_or_else(|| io::Error::other("detached frame"))?;
        let page = domain
            .page
            .upgrade()
            .ok_or_else(|| io::Error::other("detached Page"))?;
        let parent_resources = domain
            .Resources(frame.parent)
            .ok_or_else(|| io::Error::other("missing parent FetchContext"))?;
        let constraints = Rc::new(RefCell::new(
            frame
                .runtime
                .borrow()
                .as_ref()
                .expect("initialized frame")
                .constraints
                .borrow()
                .clone(),
        ));
        let navigation_fetcher = parent_resources.ChildNavigationFetcher();
        // The script executor is selected at commit from the committed
        // Document's scripting state, and reaches the engine through
        // LoaderCommittedDocument::installation.
        let mut engine = LoaderEngine::new(navigation_fetcher.clone(), None);
        if let Some(wake) = domain.loading_wake.borrow().clone() {
            engine.SetWakeCallback(wake);
        }
        engine.BindRequiredDocumentPolicy(navigation.policy.required_document.clone());
        engine.NavigationState().SetLoadType(navigation.load_type);
        let client = Rc::new(RefCell::new(FrameLoadClient {
            page: Rc::downgrade(&page),
            frame: Rc::downgrade(frame),
        }));
        Ok(Rc::new(FrameDocumentLoader {
            frame: Rc::downgrade(frame),
            page: Rc::downgrade(&page),
            navigation_fetcher,
            document: Default::default(),
            resources: Default::default(),
            constraints,
            engine: RefCell::new(engine),
            window: Default::default(),
            script_executor: Default::default(),
            executor: Default::default(),
            client,
            dynamic: Default::default(),
            navigation,
            cancelled: Cell::new(false),
            committed: Cell::new(false),
            runtime: Default::default(),
        }))
    }
}
impl FrameDocumentLoader {
    fn Document(&self) -> &Rc<DocumentEngine> {
        self.document.get().expect("child Document is created at commit")
    }
    fn Resources(&self) -> &Rc<DocumentResourceFetcher> {
        self.resources.get().expect("child resources are created at commit")
    }
    fn Runtime(&self) -> &Rc<super::local_frame::LocalFrameRuntime> {
        self.runtime.get().expect("child frame runtime is created at commit")
    }
    fn ScriptExecutor(&self) -> Option<&Rc<PendingFrameExecutor>> {
        self.script_executor.get().and_then(Option::as_ref)
    }
    fn Executor(&self) -> Option<&ScriptExecutorHandle> {
        self.executor.get().and_then(Option::as_ref)
    }
    /// document_loader.cc CommitNavigation -> InitializeWindow /
    /// InstallNewDocument for a child frame: create the committed Document
    /// from the parent and the owner's policy, its resource clients over the
    /// navigation's request context, the frame runtime, and the script
    /// executor its scripting state selects. Returns that executor for the
    /// Loader.
    fn InstallCommittedDocument(&self, url: &str) -> io::Result<Option<ScriptExecutorHandle>> {
        let frame = self
            .frame
            .upgrade()
            .ok_or_else(|| io::Error::other("detached frame"))?;
        let domain = frame
            .domain
            .upgrade()
            .ok_or_else(|| io::Error::other("detached frame"))?;
        let parent = domain
            .Document(frame.parent)
            .ok_or_else(|| io::Error::other("detached parent"))?;
        let parent_resources = domain
            .Resources(frame.parent)
            .ok_or_else(|| io::Error::other("missing parent FetchContext"))?;
        let document = Rc::new(DocumentEngine::FromHandle(loader::CreateChildFrameDocument(
            &parent.borrow(),
            &self.navigation.policy,
            url,
        )));
        let resources = parent_resources.ForChildDocumentWithFetcher(
            self.navigation_fetcher.clone(),
            document.Handle(),
            self.constraints.clone(),
        );
        let image_document = document.Handle();
        resources.SetHTMLImageFetchSecurity(Rc::new(move || {
            FrameFetchSecurity(image_document.borrow().GetDocument())
        }));
        resources.SetFontFetchSecuritySource(Rc::new(FrameFetchSecurity));
        let runtime = frame
            .PrepareDocument(
                document.clone(),
                None,
                resources.clone(),
                self.constraints.clone(),
            )
            .map_err(|error| io::Error::other(format!("{error:?}")))?;
        let script_executor = if document.borrow().GetDocument().ScriptingEnabled() {
            let factory = domain.script_factory.get().ok_or_else(|| {
                io::Error::other("script-enabled LocalFrame requires its Page Agent factory")
            })?;
            Some(Rc::new(PendingFrameExecutor {
                script: factory.script.clone(),
                realm: Default::default(),
            }))
        } else {
            None
        };
        let executor = script_executor
            .as_ref()
            .map(|executor| executor.clone() as ScriptExecutorHandle);
        let installed = self.document.set(document).is_ok()
            && self.resources.set(resources).is_ok()
            && self.runtime.set(runtime).is_ok()
            && self.script_executor.set(script_executor).is_ok()
            && self.executor.set(executor.clone()).is_ok();
        if !installed {
            return Err(io::Error::other("child navigation committed twice"));
        }
        Ok(executor)
    }
    fn Window(&self) -> &Rc<super::local_frame_window::LocalFrameWindow> {
        self.window
            .get()
            .expect("Window installed before parser entry")
    }
    fn Cancel(&self) {
        self.cancelled.set(true);
        // Detach the original shared parser lifecycle synchronously, even if
        // cancellation reenters from a script borrowing its loader/runtime.
        if let Some(document) = self.document.get() {
            document.borrow().GetDocument().DetachParser();
            document.borrow().GetDocument().SetLifecycleActive(false);
        }
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            engine.Stop();
        }
        if let Some(window) = self.window.get() {
            if let Ok(mut bindings) = window.web_api.WindowBindings().try_borrow_mut() {
                bindings.ResetForNewWindow();
            }
        }
    }
    fn Start(self: &Rc<Self>) -> io::Result<()> {
        let url = self.navigation.request.url.AsStr();
        let request = URLRequest {
            url: url.to_owned(),
            method: self.navigation.request.method.clone(),
            referrer: self.navigation.request.referrer.clone(),
            headers: self.navigation.request.headers.clone(),
            body: self.navigation.request.body.clone(),
            encoded_body: self.navigation.request.encoded_body.clone(),
            navigation: self.navigation.request.navigation.clone(),
            destination: url_loader::RequestDestination::kDocument,
            ..Default::default()
        };
        let mut host = FrameLoaderHost(self.clone());
        if url.starts_with("about:") {
            let source = if url == "about:srcdoc" {
                let frame = self
                    .frame
                    .upgrade()
                    .ok_or_else(|| io::Error::other("detached frame"))?;
                let parent = frame
                    .owner_document
                    .upgrade()
                    .ok_or_else(|| io::Error::other("detached owner Document"))?;
                let parent = parent.borrow();
                let doc = parent.GetDocument();
                let node = doc
                    .FindNodeById(self.navigation.owner.Id())
                    .ok_or_else(|| io::Error::other("removed frame owner"))?;
                doc.Node(node)
                    .FindAttribute("srcdoc")
                    .map_or_else(String::new, |attribute| attribute.value.clone())
            } else {
                String::new()
            };
            let mut engine = self.engine.borrow_mut();
            engine.AdmitSuppliedDocumentRequest(&request)?;
            let committed = engine.CommitURL(url.to_owned())?;
            RouteLoaderEffects(&mut engine, &mut host, committed)?;
            engine.ParseSuppliedDocument(&mut LoaderScriptHost(&mut host), &source, 4096, 4096)?;
            engine.FinishSuppliedStyleSheets(&mut LoaderScriptHost(&mut host))?;
            let finished = engine.FinishSuppliedLoad(&mut LoaderScriptHost(&mut host));
            RouteLoaderEffects(&mut engine, &mut host, vec![finished])?;
        } else {
            self.engine
                .borrow_mut()
                .Open(request, document_loader::DocumentLoadBudget::default())?;
        }
        Ok(())
    }
    fn Advance(self: &Rc<Self>, milliseconds: f64) -> io::Result<()> {
        if self.cancelled.get() {
            self.Cancel();
            return Ok(());
        }
        let mut host = FrameLoaderHost(self.clone());
        {
            let mut engine = self.engine.borrow_mut();
            engine.BeginTaskTurn(milliseconds);
            let result = match engine.Advance(&mut LoaderScriptHost(&mut host)) {
                Ok(effects) => RouteLoaderEffects(&mut engine, &mut host, effects),
                Err(error) => Err(error),
            };
            if let Err(error) = &result {
                if let LoaderEffect::LoadFailed(message) = engine.Fail(error) {
                    host.DidFailLoad(&message);
                }
            }
            result?;
            engine.RunScriptTaskTurn(milliseconds, |pipeline, limit| {
                let (scheduler, executor) =
                    pipeline.SchedulerMut().expect("RunScriptTaskTurn runs a script pipeline");
                let mut progressed = 0;
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    progressed = scheduler.PumpModules(runtime, realm, limit);
                });
                Ok(progressed)
            })?;
            engine.EndTaskTurn();
        }
        if self.cancelled.get() {
            self.Cancel();
            return Ok(());
        }
        if self.committed.get() && self.Executor().is_some() {
            if let Some(dynamic) = self.dynamic.borrow().as_ref() {
                dynamic.EnqueuePreparedTasks(
                    self.Window().web_api.WindowBindings(),
                    self.client.clone(),
                );
            }
            self.Executor()
                .expect("script-enabled frame")
                .WithRuntimeAndRealm(&mut |runtime, realm| {
                    self.Window()
                        .web_api
                        .RunTaskTurn(runtime, realm, milliseconds, &mut |error| {
                            self.client.borrow_mut().DidReportScriptError(error)
                        });
                    runtime.PerformMicrotaskCheckpoint();
                });
            if let Some(dynamic) = self.dynamic.borrow().as_ref() {
                dynamic.EnqueuePreparedTasks(
                    self.Window().web_api.WindowBindings(),
                    self.client.clone(),
                );
            }
        }
        Ok(())
    }
}
struct FrameLoaderHost(Rc<FrameDocumentLoader>);
impl FrameLoaderHost {
    fn InitializeWindowNavigation(
        &mut self,
        loader: Rc<document_loader::DocumentLoaderNavigationState>,
    ) {
        loader.EnsureHistoryItemForWindow(self.0.Document().borrow().GetDocument());
        let frame = self.0.frame.upgrade().expect("attached LocalFrame commit");
        let domain = frame.domain.upgrade().expect("live frame domain");
        let _ = self.0.Runtime().navigation_state.set(loader.clone());
        frame.navigation.borrow_mut().pending_history_restore = None;
        if let Some(item) = loader.CurrentHistoryItem() {
            item.SetTarget(frame.unique_name.borrow().Value().to_owned());
        }
        frame.unique_name.borrow_mut().Freeze();
        domain.InstallHistoryRestore(frame.state.Identity(), &loader);
        if let (Some(window), Some(executor)) = (self.0.window.get(), self.0.Executor()) {
            executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                let _ = runtime.WithHostRuntime(realm, &mut |host_runtime| {
                    window
                        .navigation
                        .InitializeCommitted(loader.clone(), host_runtime)
                });
            });
        } else if let Some(page) = self.0.page.upgrade() {
            page.PublishChildHistory(
                loader
                    .LoadType()
                    .unwrap_or(navigation_history::FrameLoadType::ReplaceCurrentItem),
            );
        }
    }
    fn CommitURL(&mut self, url: &str) {
        let owner = &self.0;
        let frame = owner.frame.upgrade().expect("attached LocalFrame commit");
        let domain = frame.domain.upgrade().expect("live frame domain");
        // The Document was created for this committed URL at commit
        // (InstallCommittedDocument).
        owner
            .Document()
            .borrow()
            .GetDocument()
            .CommitNavigationDocumentToken();
        owner.Resources().SetDocumentURL(url.to_owned());
        for child in domain.Children(frame.state.Identity()) {
            child.DetachForRemove();
        }
        frame.InstallPreparedDocument(owner.Runtime().clone());
        if let Some(executor) = owner.ScriptExecutor() {
            let factory = domain.script_factory.get().expect("Frame Agent factory");
            let window = factory
                .CreateNavigationWindow(&frame, owner.Runtime().clone())
                .unwrap_or_else(|error| std::panic::panic_any(error));
            *executor.realm.borrow_mut() = Some(window.realm.clone());
            assert!(owner.window.set(window.clone()).is_ok());
            frame.navigation.borrow_mut().window = Some(window);
            domain.BindChildEventHandler(frame.state.Identity());
        }
        owner.committed.set(true);
        frame.MarkNavigationDirty();
    }
    fn PrepareDocumentServices(&mut self, _: &str) -> LoaderDocumentServices {
        let owner = self.0.clone();
        LoaderDocumentServices {
            document: owner.Document().Handle(),
            parser: ParserServices {
                resources: owner.Resources().clone(),
                scripts: owner.window.get().map(|window| LoaderScriptServices {
                    bindings: window.web_api.DOMBindings().clone(),
                    pending_host_errors: None,
                }),
                render_blocking_media_matches: Rc::new(move |query| {
                    let Some(page) = owner.page.upgrade() else {
                        return false;
                    };
                    let constraints = owner.constraints.borrow();
                    let data = crate::style_services::MediaValuesForLayout(
                        &constraints,
                        page.preferred_color_scheme.get(),
                        page.forced_colors.get(),
                    );
                    let evaluator =
                        style::production_style_sheet::ProductionMediaQueryEvaluator::FromCachedData(
                            &data,
                        );
                    evaluator.EvalSet(
                        &style::media_queries::media_query_backend::ParseMediaQuerySet(query),
                    )
                }),
            },
        }
    }
    fn DeliverDocumentResources(&mut self, allowance: usize) -> io::Result<usize> {
        let owner = self.0.clone();
        let mut client = FrameResourceClient(owner.clone());
        owner.Resources().QueueReferencedImages()?;
        let styles = owner
            .Resources()
            .PollPendingStyleSheetsWithBudget(&mut client, allowance);
        let images = owner
            .Resources()
            .PollPendingImagesWithBudget(&mut client, allowance.saturating_sub(styles));
        owner.Resources().PrepareFontFaces();
        owner.Resources().StartPendingFonts();
        let fonts = owner
            .Resources()
            .PollPendingFontsWithBudget(&mut client, allowance.saturating_sub(styles + images));
        Ok(styles + images + fonts)
    }
    fn DidFailLoad(&mut self, message: &str) {
        self.0
            .client
            .borrow_mut()
            .DidFailResource(self.0.navigation.request.url.AsStr(), message);
        if let Some(frame) = self.0.frame.upgrade() {
            frame.state.SetIsLoading(false);
            frame.navigation.borrow_mut().parent_delay = None;
        }
    }
}
impl ScriptLoadingHost for FrameLoaderHost {
    fn WithScriptLoadClient(&mut self, callback: &mut dyn FnMut(&mut dyn ScriptLoadClient)) {
        callback(&mut *self.0.client.borrow_mut());
    }
    fn InstallDynamicScriptHooks(
        &mut self,
        dynamic: &Rc<script_loading::dynamic_scripts::DynamicScriptTasks>,
    ) {
        let prepare = Rc::downgrade(dynamic);
        self.0
            .Window()
            .connected
            .SetScriptPreparer(Some(Rc::new(move |document, node| {
                if let Some(dynamic) = prepare.upgrade() {
                    dynamic.PrepareConnectedScript(document, node, true)?;
                }
                Ok(())
            })));
        *self.0.dynamic.borrow_mut() = Some(dynamic.clone());
    }
    fn DispatchLoadEvent(
        &mut self,
        scheduler: &mut script_loading::script_scheduler::ScriptScheduler,
        executor: &dyn ScriptExecutor,
    ) {
        self.0
            .Window()
            .web_api
            .ApplyMutation(WebApiMutation::SetDocumentReadyState("complete".into()));
        executor.WithRuntimeAndRealm(&mut |runtime, realm| {
            scheduler.DispatchLifecycleEvent(
                script_loading::script_scheduler::LifecycleEventType::kReadyStateChange,
                runtime,
                realm,
                &mut *self.0.client.borrow_mut(),
            );
            scheduler.DispatchLifecycleEvent(
                script_loading::script_scheduler::LifecycleEventType::kLoad,
                runtime,
                realm,
                &mut *self.0.client.borrow_mut(),
            );
            runtime.PerformMicrotaskCheckpoint();
        });
    }
}
impl LoaderHost for FrameLoaderHost {
    fn CommitNavigation(
        &mut self,
        request: LoaderCommitRequest,
    ) -> io::Result<LoaderCommittedDocument> {
        // The child Document is created at commit for the committed URL; its
        // Window follows in CommitURL.
        browser_tracing::instant(
            "loader",
            "ChildFrameCommit",
            &[("commit_url", request.commit_url as u8 as f64)],
        );
        let installation = if self.0.document.get().is_none() {
            let script_executor = self.0.InstallCommittedDocument(&request.url)?;
            Some(script_loading::LoaderDocumentWindowInstallation { script_executor })
        } else {
            None
        };
        if request.commit_url {
            self.CommitURL(&request.url);
            self.InitializeWindowNavigation(request.owners.navigation.clone());
        }
        Ok(LoaderCommittedDocument {
            installation,
            services: self.PrepareDocumentServices(&request.url),
        })
    }
    fn UpdateDocumentResources(
        &mut self,
        allowance: usize,
        _: bool,
    ) -> io::Result<LoaderResourceReport> {
        let completed = self.DeliverDocumentResources(allowance)?;
        if completed != 0 {
            // A finished sheet, image or font changes this child Document's
            // style or paint (Document::ScheduleVisualUpdate). The Page must
            // render it; that paint is also the child's first rendering
            // opportunity, which releases its DOMContentLoaded and load.
            if let Some(frame) = self.0.frame.upgrade() {
                frame.MarkNavigationDirty();
            }
        }
        Ok(LoaderResourceReport {
            completed,
            pending_image_events: self
                .0
                .window
                .get()
                .is_some_and(|window| window.PendingEvents() != 0),
            pending_load_blocking_images: self.0.Resources().HasPendingLoadBlockingImages(),
        })
    }
    fn DidFinishLoad(&mut self) {
        if let Some(frame) = self.0.frame.upgrade() {
            frame.state.SetIsLoading(false);
            let delay = frame.navigation.borrow_mut().parent_delay.take();
            if let Some(domain) = frame.domain.upgrade() {
                domain.QueueOwnerLoadEvent(&frame, delay);
            }
            frame.MarkNavigationDirty();
        }
    }
}
struct FrameResourceClient(Rc<FrameDocumentLoader>);
impl document_resources::DocumentResourceFetcherClient for FrameResourceClient {
    fn ApplyResourceMutation(&mut self, mutation: ResourceMutation) {
        match mutation {
            ResourceMutation::PlatformImageResourceReady(image) => {
                self.0.constraints.borrow_mut().PushImage(image)
            }
            ResourceMutation::ImageResourceReady(image) => {
                dom::image_resource::AddImageResourceWithContent(
                    &mut self.0.Document().borrow_mut(),
                    &mut self.0.constraints.borrow_mut(),
                    image.source,
                    image.image,
                    image.content,
                );
            }
            ResourceMutation::FontFaceResourceChanged { owner, font } => {
                let mut constraints = self.0.constraints.borrow_mut();
                if let Some(engine) = &constraints.font_engine {
                    let mutation = match font {
                        Some(font) => {
                            font_engine::FontMutation::UpsertRule(font_engine::FontRule {
                                id: owner,
                                family: font.family.clone(),
                                state: font_engine::FontFaceState::Ready(font),
                            })
                        }
                        None => font_engine::FontMutation::RemoveRule(owner),
                    };
                    engine
                        .with_mut(|engine| engine.ApplyMutation(mutation))
                        .expect("child FontFaceCache mutation");
                    constraints.fonts = engine.with_mut(|engine| engine.ResolvedFaces());
                }
                self.0.Document().borrow_mut().InvalidateLayoutGeometry();
            }
            ResourceMutation::FontResourceReady(font) => {
                let mut constraints = self.0.constraints.borrow_mut();
                constraints.fonts.push(font.font);
                if let Some(engine) = &constraints.font_engine {
                    let faces = constraints.fonts.iter().cloned().collect();
                    engine
                        .with_mut(|engine| {
                            engine.ApplyMutation(font_engine::FontMutation::SetFaces(faces))
                        })
                        .expect("child FontFaceCache admission");
                    constraints.fonts = engine.with_mut(|engine| engine.ResolvedFaces());
                }
                self.0.Document().borrow_mut().InvalidateLayoutGeometry();
            }
            ResourceMutation::ResourceLoadFailed(failure) => {
                if failure.kind == page_mutation::ResourceKind::kImage {
                    if let Some(source) = failure.source {
                        self.0
                            .Document()
                            .borrow_mut()
                            .GetDocumentMut()
                            .SetImageResourceFailed(source);
                    }
                }
                self.0
                    .client
                    .borrow_mut()
                    .DidFailResource(&failure.url, &failure.error);
            }
            ResourceMutation::DocumentImageFrameChanged(update) => {
                let mut constraints = self.0.constraints.borrow_mut();
                let image = constraints
                    .ImagesMut()
                    .iter_mut()
                    .find(|image| image.id == update.frame.resource_id)
                    .expect("child document image owner");
                image.revision = update.frame.revision;
                image.UpdateDocumentFrameMetadata(&update.frame);
                image.document_container_key = Some(update.frame.container_key.clone());
                let image_resource::PaintImageContent::Document(content) = &image.content else {
                    panic!("document frame targeted child bitmap resource")
                };
                image.content =
                    image_resource::PaintImageContent::Document(Arc::new(content.with_variant(
                        update.frame.container_key.clone(),
                        update.frame.record.clone(),
                    )));
                let snapshot = Arc::new(image.clone());
                drop(constraints);
                if let Some(content) = self
                    .0
                    .Document()
                    .borrow()
                    .GetDocument()
                    .ImageResourceContentFor(&update.source)
                {
                    content.SetImageSnapshot(snapshot);
                }
            }
            ResourceMutation::DocumentImageIntrinsicSizeChanged(update) => {
                let mut constraints = self.0.constraints.borrow_mut();
                let image = constraints
                    .ImagesMut()
                    .iter_mut()
                    .find(|image| image.id == update.resource_id)
                    .expect("child document image owner");
                image.width = update.size.width;
                image.height = update.size.height;
                image.revision = update.revision;
                let metadata = dom::ImageResourceMetadata {
                    id: image.id,
                    natural_width: image.width as f64 / image.resolution_scale,
                    natural_height: image.height as f64 / image.resolution_scale,
                    resolution_scale: image.resolution_scale,
                    orientation: image.orientation,
                    known_to_be_opaque: false,
                    is_cors_same_origin: image.is_cors_same_origin,
                };
                drop(constraints);
                self.0
                    .Document()
                    .borrow_mut()
                    .GetDocumentMut()
                    .UpdateImageResourceIntrinsicSize(&update.source, metadata);
            }
            ResourceMutation::VideoFrameChanged(_) => {
                std::panic::panic_any(FrameOwnerLoadError::HostEffect)
            }
        }
        if let Some(frame) = self.0.frame.upgrade() {
            frame.MarkNavigationDirty();
        }
    }
    fn DispatchImageEvent(&mut self, id: u64, loaded: bool) {
        if let Some(window) = self.0.window.get() {
            window.QueueImageEvent(id, loaded);
        }
    }
    fn DispatchStyleSheetEvent(&mut self, id: u64, signature: String, loaded: bool) {
        if let Some(window) = self.0.window.get() {
            window.QueueStyleSheetEvent(id, signature, loaded);
        }
    }
    fn HasJavaScript(&self) -> bool {
        self.0.Executor().is_some()
    }
}
