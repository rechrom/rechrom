//! One frame's Document and the per-document engines its LocalFrameView
//! runs (Blink LocalFrame / Document / LocalFrameView members): the main
//! frame's lives in the Page, each child frame's in its LocalFrameRuntime.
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
    /// The element event tasks the Document posts to its Window (ImageLoader,
    /// HTMLLinkElement and selectionchange tasks; `frame_events`).
    pub(crate) events: super::frame_events::FrameEventTasks,
}

impl FrameDocument {
    pub(crate) fn new(
        document: Rc<DocumentEngine>,
        style: style::StyleEngine,
        layout: layout::LayoutEngine,
        view: Rc<super::local_frame::LocalFrameView>,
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
            events: Default::default(),
        }
    }
    /// The frame's ResourceFetcher once connected.
    pub(crate) fn Resources(&self) -> Option<Rc<DocumentResourceFetcher>> {
        self.resources.borrow().clone()
    }
}
