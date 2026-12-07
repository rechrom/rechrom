//! The Page side of the navigation window: session-history snapshots, the
//! NavigationPageHost the window (script_runner::navigation_window) reaches
//! the Page through, and the window's installation on a frame.
use super::*;
use interaction::{
    embedder::navigation::{
        FrameLoadRequest, FrameLoadRequestEnvironment, NavigationInitiator, ReferrerPolicy,
        RequestorOrigin, ScriptInvocation, navigate_event_dispatch_params::*, navigation_api::*,
    },
    events::{EventTargetRef, TimeTicks},
    performance::WindowPerformance,
};
use std::time::Duration;

pub(super) mod anchor_navigation;

pub(super) use script_runner::navigation_window::{
    LoaderReferrerPolicy, NavigationInteraction, NavigationPageHost, NavigationWindowEnvironment,
    RequestorOriginFor,
};
pub use script_runner::navigation_window::RestoreHistoryRequest;

pub(super) fn SnapshotHistoryItem(
    item: &HistoryItem,
    origin: &dom::persistent_document::SecurityOrigin,
) -> Arc<navigation_history::HistoryItemSnapshot> {
    let mut snapshot = item.Snapshot();
    Arc::get_mut(&mut snapshot)
        .expect("new history snapshot")
        .committed_origin = Some(RequestorOriginFor(origin));
    snapshot
}

impl PageState {
    pub(super) fn SnapshotCurrentHistoryItem(
        &self,
        item: &HistoryItem,
    ) -> Arc<navigation_history::HistoryItemSnapshot> {
        if let Some(domain) = self.local_frames.get() {
            return domain.SnapshotHistoryItem(item, domain.root);
        }
        SnapshotHistoryItem(
            item,
            self.main.document
                .borrow()
                .GetDocument()
                .SecurityContext()
                .Origin(),
        )
    }
    pub(super) fn SaveHistoryState(&self) {
        let Some(item) = self.DocumentLoaderNavigation().CurrentHistoryItem() else {
            return;
        };
        let snapshot = self.SnapshotCurrentHistoryItem(&item);
        self.client.borrow_mut().DidUpdateHistoryState(snapshot);
    }
    pub(super) fn PublishChildHistory(&self, load: FrameLoadType) {
        let Some(item) = self.DocumentLoaderNavigation().CurrentHistoryItem() else {
            return;
        };
        let snapshot = self.SnapshotCurrentHistoryItem(&item);
        self.client
            .borrow_mut()
            .DidCommitChildHistory(snapshot, load);
        if load == FrameLoadType::Standard {
            if let Some(domain) = self.local_frames.get() {
                domain.session_entry_id.set(None);
                let mut state = domain.session_history_state.get();
                state.IncreaseHistoryListFromNavigation();
                domain.SetMirrorHistoryState(state);
            }
        }
    }
}

impl Page {
    pub fn TraverseToHistoryEntry(&self, key: &str) -> bool {
        self.scripts
            .as_ref()
            .is_some_and(|scripts| scripts.TraverseToHistoryEntry(key))
    }
}


#[allow(non_snake_case)]
impl NavigationInteraction for crate::interaction_services::PageInteraction {
    fn Engine(&self) -> &interaction::Interaction<'static> {
        crate::interaction_services::PageInteraction::Engine(self)
    }
    fn Apply(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError> {
        crate::interaction_services::PageInteraction::Apply(self, mutation)
    }
    fn BindingsForDocument(
        &self,
        document: &interaction::mutation::InteractionDocument,
    ) -> Option<Rc<RefCell<DOMJavaScriptBindings>>> {
        crate::interaction_services::PageInteraction::BindingsForDocument(self, document)
    }
    fn SetFormStateTaskRunner(&self, runner: interaction::embedder::forms::FormStateTaskRunner) {
        crate::interaction_services::PageInteraction::SetFormStateTaskRunner(self, runner)
    }
    fn State(&self) -> Rc<RefCell<dom::UserInteractionState>> {
        crate::interaction_services::PageInteraction::State(self)
    }
}

/// LocalDOMWindow::navigation for a new Window of `frame` (a dangling Weak
/// for the root document).
pub(super) fn InstallNavigationWindow(
    page: Weak<PageState>,
    frame: Weak<super::local_frame::LocalFrame>,
    document: &Rc<DocumentEngine>,
    web_api: &WebApiEngine,
    interaction: &Rc<crate::interaction_services::PageInteraction>,
    performance: Option<Rc<WindowPerformance>>,
) -> Rc<NavigationWindowEnvironment> {
    let clock = page
        .upgrade()
        .expect("Window belongs to its Page domain")
        .InteractionEventClock();
    let interaction: Rc<dyn NavigationInteraction> = interaction.clone();
    NavigationWindowEnvironment::new(
        PageNavigationHost::For(page, frame),
        clock,
        document,
        web_api,
        &interaction,
        performance,
    )
}

/// The navigation host for the root document (the Page) or a child frame.
pub(super) enum PageNavigationHost {
    Root(MainDocumentPage),
    Child(Weak<PageState>, Weak<super::local_frame::LocalFrame>),
}

impl PageNavigationHost {
    /// The host for a Window of `frame` (a dangling Weak for the root document).
    pub(super) fn For(
        page: Weak<PageState>,
        frame: Weak<super::local_frame::LocalFrame>,
    ) -> Rc<dyn NavigationPageHost> {
        if frame.upgrade().is_none() {
            Rc::new(Self::Root(MainDocumentPage::FromWeak(&page)))
        } else {
            Rc::new(Self::Child(page, frame))
        }
    }
    fn Page(&self) -> Option<Rc<PageState>> {
        match self {
            Self::Root(page) => page.upgrade(),
            Self::Child(page, _) => page.upgrade(),
        }
    }
    fn Frame(&self) -> Option<Rc<super::local_frame::LocalFrame>> {
        match self {
            Self::Root(_) => None,
            Self::Child(_, frame) => frame.upgrade(),
        }
    }
}

#[allow(non_snake_case)]
impl NavigationPageHost for PageNavigationHost {
    fn IsRoot(&self) -> bool {
        self.Frame().is_none()
    }
    fn PublishHistory(&self, item: &Rc<HistoryItem>, load: FrameLoadType, offset: i32, length: i32) {
        let Some(page) = self.Page() else {
            return;
        };
        if self.IsRoot() {
            if let Some(domain) = page.local_frames.get() {
                domain.SetMirrorHistoryState(navigation_history::SessionHistoryState { offset, length });
            }
            let snapshot = page.SnapshotCurrentHistoryItem(item);
            page.client.borrow_mut().DidCommitHistory(snapshot, load);
        } else {
            if let Some(frame) = self.Frame() {
                frame.navigation.borrow_mut().pending_history_restore = None;
            }
            page.PublishChildHistory(load);
        }
    }
    fn DocumentLoaderNavigation(&self) -> Rc<loader::document_loader::DocumentLoaderNavigationState> {
        self.Page().expect("live Page").DocumentLoaderNavigation()
    }
    fn SaveHistoryState(&self) {
        if let Some(page) = self.Page() {
            page.SaveHistoryState();
        }
    }
    fn StopAutoscroll(&self) {
        if let Some(page) = self.Page().filter(|_| self.IsRoot()) {
            if let Some(owner) = page.mouse_autoscroll.borrow().upgrade() {
                use interaction::embedder::scroll::ScrollAutoscrollController;
                owner.StopAutoscroll();
            }
        }
    }
    fn DidUpdateDocumentURL(&self, url: String) {
        if let Some(frame) = self.Frame() {
            frame.MarkNavigationDirty();
        } else if let Some(page) = self.Page() {
            if let Some(resources) = page.main.resources.borrow().as_ref() {
                resources.SetDocumentURL(url);
            }
        }
    }
    fn SessionHistoryState(&self) -> Option<navigation_history::SessionHistoryState> {
        let domain = self.Page()?.local_frames.get()?.clone();
        Some(domain.session_history_state.get())
    }
    fn DidCommit(&self, url: &str) {
        if let Some(page) = self.Page() {
            page.client.borrow_mut().DidCommit(url);
        }
    }
    fn RequestNavigation(&self, frame_request: &Rc<FrameLoadRequest>, request: URLRequest, load: FrameLoadType) {
        if let Some(frame) = self.Frame() {
            frame.RequestScriptNavigationRequest(request, load);
        } else if let Some(page) = self.Page() {
            page.client.borrow_mut().DidRequestNavigation(&NavigationRequest {
                request,
                target: "_self".into(),
                replace_history: load != FrameLoadType::Standard,
                host: Some(anchor_navigation::HostMetadata(frame_request, None)),
            });
        }
    }
    fn RequestHistoryNavigation(&self, delta: i32) {
        if let Some(page) = self.Page() {
            page.client.borrow_mut().DidRequestHistoryNavigation(delta);
        }
    }
    fn WindowPerformanceTiming(&self) -> Option<Rc<webapi::realm_global::WindowPerformanceTiming>> {
        self.Frame()
            .and_then(|frame| frame.WindowPerformanceTiming())
            .or_else(|| self.Page().map(|page| page.MainDocument().window_performance_timing.clone()))
    }
    fn SetIsLoading(&self, loading: bool) {
        if let Some(frame) = self.Frame() {
            frame.state.SetIsLoading(loading);
        }
    }
    fn FrameIsLoading(&self) -> bool {
        match self.Frame() {
            Some(frame) => frame.state.IsLoading(),
            None => self
                .Page()
                .is_some_and(|page| page.DocumentLoaderLifecycle().IsLoading()),
        }
    }
    fn DidFinishNavigation(&self) {
        if let Some(page) = self.Page() {
            page.ScheduleFrame();
        }
    }
    fn ScrollDocumentElementTo(&self, root: u64, offset: [f32; 2]) {
        let offset = Offset {
            x: offset[0] as f64,
            y: offset[1] as f64,
        };
        let source = compositor_values::scroll_source_type::ScrollSourceType::kAbsoluteScroll;
        if let Some(frame) = self.Frame() {
            if let Some(runtime) = frame.runtime.borrow().clone() {
                frame.SetProgrammaticScrollOffset(&runtime, root, offset, ViewportScrollBehavior::Instant, source);
            }
        } else if let Some(page) = self.Page() {
            page.SetProgrammaticScrollOffset(root, offset, ViewportScrollBehavior::Instant, source);
        }
    }
    fn ScrollFragmentAnchorIntoView(&self, target: u64) -> bool {
        if let Some(frame) = self.Frame() {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                return false;
            };
            let result = runtime
                .layout
                .borrow_mut()
                .ScrollMut()
                .NativeScrollSource(target)
                .map(|mut source| source.ScrollFragmentAnchorIntoView());
            if let Some(result) = result {
                frame.ApplyNativeScrollResult(&runtime, result);
                return true;
            }
        } else if let Some(page) = self.Page() {
            page.EnsureLayoutOutputForNode(target);
            let result = page
                .main.layout
                .borrow_mut()
                .ScrollMut()
                .NativeScrollSource(target)
                .map(|mut source| source.ScrollFragmentAnchorIntoView());
            if let Some(result) = result {
                page.ApplyNativeScrollResult(result);
                return true;
            }
        }
        false
    }
    fn RegisterRootNavigation(&self, window: &Rc<NavigationWindowEnvironment>) {
        if !self.IsRoot() {
            return;
        }
        if let Some(domain) = self.Page().and_then(|page| page.local_frames.get().cloned()) {
            *domain.root_navigation.borrow_mut() = Rc::downgrade(window);
        }
    }
    fn AnchorNavigationHost(&self) -> Option<Rc<dyn interaction::embedder::navigation::AnchorNavigationHost>> {
        let domain = self.Page()?.local_frames.get()?.clone();
        let identity = self.Frame().map_or(domain.root, |frame| frame.state.Identity());
        let host: Rc<dyn interaction::embedder::navigation::AnchorNavigationHost> =
            domain.AnchorNavigationHost(identity)?;
        Some(host)
    }
    fn FrameLoadRequestEnvironment(&self) -> Rc<dyn FrameLoadRequestEnvironment> {
        let domain = self
            .Page()
            .and_then(|page| page.local_frames.get().cloned())
            .expect("live Window FrameTree");
        let identity = self.Frame().map_or(domain.root, |frame| frame.state.Identity());
        domain
            .AnchorNavigationHost(identity)
            .expect("Window Frame loader service")
    }
}
