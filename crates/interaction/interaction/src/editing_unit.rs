//! Frame-local access to editing. The geometry handle can outlive the
//! frame through a retained hit. It holds only a weak frame reference.
//! The editing branch owns Editor, IME, FrameSelection and caret state.

use interaction_editing::core::editing::editing_owners::PageEditingOwners;
use std::rc::Rc;

/// LocalFrame::Selection(): the frame's FrameSelection and its host
/// interface (`interaction_editing`).
pub use interaction_editing::core::editing::local_frame_selection as frame_selection;

/// FrameCaret::UpdateAppearance, DragCaret and LayoutSelection::Commit's
/// paint invalidation for the frame.
pub(crate) mod frame_caret;
/// The frame editing owner hit nodes reach (Node::GetDocument().GetFrame():
/// PositionForPoint, caret positions, FrameSelection::Contains, the cursor
/// queries), answered by [`frame_editing_positions::FrameEditingPositions`] over the frame's FrameHost.
pub(crate) mod frame_editing_positions;
/// EventHandler dispatches the DOM TextEvent and runs the Editor default
/// action within this turn (event_handler.cc:2504-2535).
pub(crate) mod text_input;
pub(crate) mod selection_focus;

pub use frame_editing_positions::DetachedEditingPositions;

impl crate::frame::FrameUnits {
    pub(crate) fn Editor(&self) -> &Rc<PageEditingOwners> {
        self.editing
            .Editor(|| self.event_handling.Page().preferences)
    }
}

impl<'a> crate::frame::Interaction<'a> {
    /// Node::GetDocument().GetFrame()'s editing owners as a hit node reaches
    /// them (`FrameView::editing_positions`): this frame's EditingUnit
    /// owners, over its FrameHost.
    pub fn EditingPositions(
        &self,
    ) -> Rc<dyn interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries>
    {
        self.units
            .components
            .hit_testing
            .as_ref()
            .and_then(|hit| hit.EditingPositions(self))
            .unwrap_or_else(|| Rc::new(frame_editing_positions::DetachedEditingPositions))
    }
}
