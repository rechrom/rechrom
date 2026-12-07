//! The Page side of the navigation window: session-history snapshots, the
//! NavigationPageHost the window (script_runner::navigation_window) reaches
//! the Page through, and the window's installation on a frame.
use super::*;
use super::frame_api::FrameDocumentRef;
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

impl PageState {
    pub(super) fn SnapshotCurrentHistoryItem(
        &self,
        item: &HistoryItem,
    ) -> Arc<navigation_history::HistoryItemSnapshot> {
        let domain = self.FrameTree();
        domain.SnapshotHistoryItem(item, domain.root)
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
            let domain = self.FrameTree();
            domain.session_entry_id.set(None);
            let mut state = domain.session_history_state.get();
            state.IncreaseHistoryListFromNavigation();
            domain.SetMirrorHistoryState(state);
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

/// LocalDOMWindow::navigation for a new Window of `frame` and its Document
/// (the main frame's included).
pub(super) fn InstallNavigationWindow(
    page: Weak<PageState>,
    frame: FrameDocumentRef,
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
        PageNavigationHost::For(frame),
        clock,
        document,
        web_api,
        &interaction,
        performance,
    )
}

/// The DocumentLoader owners a frame's Document carries (the DocumentLoader
/// of the frame's FrameLoader, for the main frame and an iframe alike).
#[allow(non_snake_case)]
impl FrameDocument {
    /// DocumentLoader's navigation state for this Document: the owners the
    /// committing LoaderEngine published on it, else the committed
    /// DocumentLoader state the frame installed at InitializeWindow.
    pub(super) fn DocumentLoaderNavigation(
        &self,
    ) -> Option<Rc<loader::document_loader::DocumentLoaderNavigationState>> {
        self.document_loader_owners
            .borrow()
            .as_ref()
            .map(|owners| owners.navigation.clone())
            .or_else(|| self.navigation_state.get().cloned())
    }
    /// The published DocumentLoader lifecycle is still loading.
    fn DocumentLoaderIsLoading(&self) -> bool {
        self.document_loader_owners
            .borrow()
            .as_ref()
            .is_some_and(|owners| owners.lifecycle.IsLoading())
    }
}

/// The navigation host of one frame's Window (LocalDOMWindow's LocalFrame),
/// one path for the main frame and an iframe: the Window reaches its
/// LocalFrame, FrameLoader and DocumentLoader through the frame while its
/// Document is the frame's current Document (LocalDOMWindow::GetFrame is
/// null once the Window's Document was replaced). The only main-frame
/// differences are Blink's: the top-level session history the main frame
/// publishes to the browser (PublishHistory), and the main frame's
/// navigations, which the browser runs (LocalFrame::StartNavigation).
pub(super) struct PageNavigationHost(FrameDocumentRef);

impl PageNavigationHost {
    /// The host for a Window of `frame` bound to its Document.
    pub(super) fn For(frame: FrameDocumentRef) -> Rc<dyn NavigationPageHost> {
        Rc::new(Self(frame))
    }
    /// LocalDOMWindow::GetFrame: the frame while the Window's Document is
    /// its current Document.
    fn Frame(&self) -> Option<Rc<super::local_frame::LocalFrame>> {
        Some(self.0.CurrentOwners()?.0)
    }
    /// Frame::GetPage.
    fn Page(&self) -> Option<Rc<PageState>> {
        self.Frame()?.Page()
    }
}

#[allow(non_snake_case)]
impl NavigationPageHost for PageNavigationHost {
    fn IsRoot(&self) -> bool {
        self.0.IsMainFrame()
    }
    fn PublishHistory(&self, item: &Rc<HistoryItem>, load: FrameLoadType, offset: i32, length: i32) {
        let Some(frame) = self.Frame() else {
            return;
        };
        let Some(page) = frame.Page() else {
            return;
        };
        frame.navigation.borrow_mut().pending_history_restore = None;
        // RenderFrameImpl::DidCommitNavigation: the outermost main frame's
        // commit is the session-history entry the browser records; a
        // subframe's commit updates that entry's frame tree.
        if frame.IsMainFrame() {
            page.FrameTree()
                .SetMirrorHistoryState(navigation_history::SessionHistoryState { offset, length });
            let snapshot = page.SnapshotCurrentHistoryItem(item);
            page.client.borrow_mut().DidCommitHistory(snapshot, load);
        } else {
            page.PublishChildHistory(load);
        }
    }
    fn DocumentLoaderNavigation(&self) -> Rc<loader::document_loader::DocumentLoaderNavigationState> {
        // A Document without DocumentLoader state of its own (an iframe's
        // initial empty Document whose Window script created) reads the
        // Page's, as it did before the frame committed a navigation.
        self.0
            .document
            .upgrade()
            .and_then(|document| document.DocumentLoaderNavigation())
            .or_else(|| self.0.Frame()?.Page().map(|page| page.DocumentLoaderNavigation()))
            .expect("live frame DocumentLoader")
    }
    fn SaveHistoryState(&self) {
        if let Some(page) = self.Page() {
            page.SaveHistoryState();
        }
    }
    // DocumentLoader::CommitSameDocumentNavigationInternal
    // (document_loader.cc:1902-1911): a hashchange stops the frame's
    // EventHandler autoscroll, the Page's AutoscrollController
    // (EventHandler::StopAutoscroll -> Page::GetAutoscrollController).
    fn StopAutoscroll(&self) {
        if let Some(page) = self.Page() {
            if let Some(owner) = page.mouse_autoscroll.borrow().upgrade() {
                use interaction::embedder::scroll::ScrollAutoscrollController;
                owner.StopAutoscroll();
            }
        }
    }
    // Document::SetURL: the Document's fetch context follows its URL and
    // the frame schedules its rendering update (:target, fragment anchor).
    fn DidUpdateDocumentURL(&self, url: String) {
        let Some((frame, document)) = self.0.CurrentOwners() else {
            return;
        };
        if let Some(resources) = document.Resources() {
            resources.SetDocumentURL(url);
        }
        frame.ScheduleVisualUpdate();
    }
    fn SessionHistoryState(&self) -> Option<navigation_history::SessionHistoryState> {
        let domain = self.Page()?.FrameTree().clone();
        Some(domain.session_history_state.get())
    }
    fn DidCommit(&self, url: &str) {
        if let Some(page) = self.Page() {
            page.client.borrow_mut().DidCommit(url);
        }
    }
    fn RequestNavigation(&self, frame_request: &Rc<FrameLoadRequest>, request: URLRequest, load: FrameLoadType) {
        if let Some(frame) = self.Frame() {
            frame.StartNavigation(
                NavigationRequest {
                    request,
                    target: "_self".into(),
                    replace_history: load != FrameLoadType::Standard,
                    host: Some(anchor_navigation::HostMetadata(frame_request, None)),
                },
                load,
            );
        }
    }
    fn RequestHistoryNavigation(&self, delta: i32) {
        if let Some(page) = self.Page() {
            page.client.borrow_mut().DidRequestHistoryNavigation(delta);
        }
    }
    fn WindowPerformanceTiming(&self) -> Option<Rc<webapi::realm_global::WindowPerformanceTiming>> {
        self.Frame()?.WindowPerformanceTiming()
    }
    // LocalFrame::SetIsLoading from the frame's ProgressTracker.
    fn SetIsLoading(&self, loading: bool) {
        if let Some(frame) = self.Frame() {
            frame.state.SetIsLoading(loading);
        }
    }
    // Frame::IsLoading: the frame's progress, or its DocumentLoader still
    // loading the committed Document.
    fn FrameIsLoading(&self) -> bool {
        self.0.CurrentOwners().is_some_and(|(frame, document)| {
            frame.state.IsLoading() || document.DocumentLoaderIsLoading()
        })
    }
    fn DidFinishNavigation(&self) {
        if let Some(page) = self.Page() {
            page.ScheduleFrame();
        }
    }
    // ScrollableArea::SetScrollOffset(kAbsoluteScroll) of the frame's
    // document element (scroll restoration), on the frame's own Document.
    fn ScrollDocumentElementTo(&self, root: u64, offset: [f32; 2]) {
        let offset = Offset {
            x: offset[0] as f64,
            y: offset[1] as f64,
        };
        let source = compositor_values::scroll_source_type::ScrollSourceType::kAbsoluteScroll;
        if let Some((frame, document)) = self.0.CurrentOwners() {
            frame.SetProgrammaticScrollOffsetInDocument(
                &document,
                root,
                offset,
                ViewportScrollBehavior::Instant,
                source,
            );
        }
    }
    // FragmentAnchor::Invoke -> Element::ScrollIntoViewNoVisualUpdate, after
    // Document::UpdateStyleAndLayoutForNode, in the frame's own Document.
    fn ScrollFragmentAnchorIntoView(&self, target: u64) -> bool {
        let Some((frame, document)) = self.0.CurrentOwners() else {
            return false;
        };
        // The update borrows the Document mutably: no Document borrow is held.
        let lifecycle = document.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.UpdateStyleAndLayoutForNode(target);
        let result = document
            .layout
            .borrow_mut()
            .ScrollMut()
            .NativeScrollSource(target)
            .map(|mut source| source.ScrollFragmentAnchorIntoView());
        let Some(result) = result else {
            return false;
        };
        super::local_frame_scroll::InteractionScrollOwner::new(&frame, &document)
            .ApplyNativeScrollResult(result);
        true
    }
    fn AnchorNavigationHost(&self) -> Option<Rc<dyn interaction::embedder::navigation::AnchorNavigationHost>> {
        let frame = self.Frame()?;
        let host: Rc<dyn interaction::embedder::navigation::AnchorNavigationHost> =
            frame.Tree()?.AnchorNavigationHost(frame.state.Identity())?;
        Some(host)
    }
    fn FrameLoadRequestEnvironment(&self) -> Rc<dyn FrameLoadRequestEnvironment> {
        let frame = self.0.Frame().expect("live Window Frame");
        frame
            .Tree()
            .and_then(|tree| tree.AnchorNavigationHost(frame.state.Identity()))
            .expect("Window Frame loader service")
    }
}
