//! One frame's Document and the per-document engines its LocalFrameView
//! runs (Blink LocalFrame / Document / LocalFrameView members): the main
//! frame's lives in the Page, each child frame's in its FrameDocument.
//! Code that works on "a frame's document" takes `&FrameDocument` and so
//! serves both.
use super::*;

pub(crate) struct FrameDocument {
    /// The frame's Document (and its DOM arena).
    pub(crate) document: Rc<DocumentEngine>,
    /// Document::GetStyleEngine.
    pub(crate) style: RefCell<style::StyleEngine>,
    /// LocalFrameView's LayoutView and the resident LayoutObject tree.
    pub(crate) layout: RefCell<layout::LayoutEngine>,
    /// FrameSelection / FrameCaret state Layout paints.
    pub(crate) editing: Rc<layout::values::LayoutEditingState>,
    /// Document hover, active and focus state.
    pub(crate) interaction_state: Rc<RefCell<UserInteractionState>>,
    /// The frame's blocking wheel-handler registry needs a rebuild.
    pub(crate) blocking_wheel_registry_dirty: Cell<bool>,
    /// The frame's LocalFrameView (size, throttling, first layout, rect in
    /// parent).
    pub(crate) view: Rc<super::local_frame::LocalFrameView>,
    /// The frame's ResourceFetcher (FrameFetchContext), set when the
    /// Document connects its resources.
    pub(crate) resources: RefCell<Option<Rc<DocumentResourceFetcher>>>,
    /// The frame's ConstraintSpace (the main frame shares the Page's).
    pub(crate) constraints: Rc<RefCell<ConstraintSpace>>,
    /// Window credentialless (iframe credentialless attribute).
    pub(crate) window_credentialless: bool,
    /// A child frame's DocumentLoader (the main frame's is the Page's LoaderEngine).
    pub(crate) loader: Option<RefCell<loader::document_loader::DocumentLoader>>,
    pub(crate) navigation_state:
        std::cell::OnceCell<Rc<loader::document_loader::DocumentLoaderNavigationState>>,
    pub(crate) hit_test: interaction::embedder::hit_test::LayoutViewHitTestState,
    pub(crate) interaction_scroll:
        RefCell<Option<super::local_frame_scroll::ChildInteractionScroll>>,
    pub(crate) compositor_scroll_pending: Cell<bool>,
    pub(crate) frame_interaction: std::cell::OnceCell<super::local_frame_focus::FrameInteraction>,
    pub(crate) pending_text_overflow_layout_invalidations: RefCell<Vec<u64>>,
    pub(crate) positions: std::cell::OnceCell<Rc<super::local_frame::ChildResidentEditingPositions>>,
    /// The element event tasks the Document posts to its Window (ImageLoader,
    /// HTMLLinkElement and selectionchange tasks; `frame_events`).
    pub(crate) events: super::frame_events::FrameEventTasks,
    /// The Document's LocalDOMWindow (Blink LocalFrame::DomWindow() for the
    /// frame's current Document), for the main frame and every child frame.
    /// Set when the Window is installed for this Document; taken when the
    /// Document is replaced or its frame stops, since the Window's DOM host
    /// holds this FrameDocument.
    pub(super) window: RefCell<Option<Rc<super::local_frame_window::FrameWindow>>>,
}

impl FrameDocument {
    pub(crate) fn new(
        document: Rc<DocumentEngine>,
        style: style::StyleEngine,
        layout: layout::LayoutEngine,
        view: Rc<super::local_frame::LocalFrameView>,
        constraints: Rc<RefCell<ConstraintSpace>>,
    ) -> Self {
        Self {
            document,
            style: RefCell::new(style),
            layout: RefCell::new(layout),
            editing: Rc::new(Default::default()),
            interaction_state: Default::default(),
            blocking_wheel_registry_dirty: Cell::new(false),
            view,
            resources: RefCell::new(None),
            constraints,
            window_credentialless: false,
            loader: None,
            navigation_state: Default::default(),
            hit_test: Default::default(),
            interaction_scroll: Default::default(),
            compositor_scroll_pending: Default::default(),
            frame_interaction: Default::default(),
            pending_text_overflow_layout_invalidations: Default::default(),
            positions: Default::default(),
            events: Default::default(),
            window: Default::default(),
        }
    }
    /// The Document's Window, once installed.
    pub(super) fn Window(&self) -> Option<Rc<super::local_frame_window::FrameWindow>> {
        self.window.borrow().clone()
    }
    /// LocalDOMWindow::InstallNewDocument: `window` becomes this Document's
    /// Window.
    pub(super) fn SetWindow(&self, window: Rc<super::local_frame_window::FrameWindow>) {
        *self.window.borrow_mut() = Some(window);
    }
    /// The Document leaves its Window (navigation commit, frame stop or
    /// teardown).
    pub(super) fn TakeWindow(&self) -> Option<Rc<super::local_frame_window::FrameWindow>> {
        self.window.borrow_mut().take()
    }
    /// The frame's ResourceFetcher once connected.
    pub(crate) fn Resources(&self) -> Option<Rc<DocumentResourceFetcher>> {
        self.resources.borrow().clone()
    }
    /// ScrollableArea::SetScrollOffset (core/scroll/scrollable_area.cc) on
    /// the frame's resident PaintLayerScrollableArea, the offset's only
    /// owner, then PaintLayerScrollableArea::UpdateScrollOffset's Document
    /// side (core/paint/paint_layer_scrollable_area.cc:427-509): the
    /// frame's own Document enqueues the scroll event
    /// (Document::EnqueueScrollEventForNode) and marks the scroller dirty.
    /// The caller applies the returned invalidation to its frame.
    pub(crate) fn SetScrollOffset(&self, m: document::ScrollMutation) -> LifecycleInvalidation {
        let before = self
            .layout
            .borrow_mut()
            .ScrollMut()
            .SetScrollOffset(m.target_node_id, m.offset, m.scroll_type)
            .unwrap_or_default();
        self.document
            .SetScrollOffset(m.target_node_id, before, m.offset, m.scroll_type)
    }
}
