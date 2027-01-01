//! Borrow the installed modifier with both views of the same layout.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// typing_command.cc:179-193,931-1067,1124-1223.
use crate::core::editing::editing_position_context::NativeDOMSelection;
use crate::core::editing::selection_modifier::{
    ISelectionModifierEngine, ISelectionMovementQuery, ModifyDirection, SelectionModifyAlteration,
    SelectionMove, SelectionMovement,
};
use crate::core::editing::{
    editing_owners::ImeTypingSelection as Selection, visible_selection::VisibleSelection,
};
pub use interaction_query::deletion::IDeletionQuery;

pub struct TypingDeletionGeometry<'a> {
    modifier: &'a dyn ISelectionModifierEngine,
    flat: &'a dyn ISelectionMovementQuery,
    dom: &'a dyn IDeletionQuery,
}
impl<'a> TypingDeletionGeometry<'a> {
    pub(crate) fn new(
        flat: &'a dyn ISelectionMovementQuery,
        dom: &'a dyn IDeletionQuery,
        modifier: &'a dyn ISelectionModifierEngine,
    ) -> Self {
        Self {
            modifier,
            flat,
            dom,
        }
    }

    pub fn Extend(
        &self,
        state: &mut SelectionMovement,
        direction: ModifyDirection,
        granularity: crate::core::editing::text_granularity::TextGranularity,
    ) {
        self.modifier.Modify(
            self.flat,
            state,
            SelectionModifyAlteration::Extend,
            SelectionMove::Step {
                direction,
                granularity,
            },
        );
    }

    pub fn Geometry(&self) -> &dyn ISelectionMovementQuery {
        self.flat
    }
    pub fn DOMGeometry(&self) -> &dyn IDeletionQuery {
        self.dom
    }
    pub fn RawDOMSelection(&self, selection: &Selection) -> VisibleSelection<u64> {
        VisibleSelection::FromDOMSelection(selection.0)
    }
    pub fn ConvertRawDOMSelectionToFlat(&self, selection: &Selection) -> VisibleSelection<u64> {
        self.flat.FlatSelectionPositions(selection.0)
    }
    pub fn ComputeVisibleDOMSelection(&self, selection: &Selection) -> VisibleSelection<u64> {
        self.dom.VisibleSelectionForDeletion(selection.0)
    }
    pub fn BuildDOMSelection(&self, selection: &VisibleSelection<u64>) -> Selection {
        Selection(
            NativeDOMSelection(&selection.anchor, &selection.focus, selection.affinity)
                .expect("nonnull source deletion selection"),
        )
    }
}
