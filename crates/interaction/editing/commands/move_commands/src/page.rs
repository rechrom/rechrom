//! move_commands.cc:65-164. Compute the step from the focused box and
//! publish only after the frame has released the layout borrow.
use super::{movement, EditorCommandError, MoveCommandContext};
use interaction_editing_core::core::editing::{
    editing_position_context::NativeDOMSelection,
    selection_modifier::{
        SelectionModifyAlteration, SelectionModifyVerticalDirection, SelectionMove,
        SelectionMovement,
    },
};

impl MoveCommandContext<'_> {
    pub(super) fn MovePage(
        &self,
        alteration: SelectionModifyAlteration,
        direction: SelectionModifyVerticalDirection,
    ) -> Result<bool, EditorCommandError> {
        let frame = self.FrameSelection();
        frame.PrepareEditing();
        let Some(selection) = frame.Current() else {
            return Ok(false);
        };
        let settings = frame
            .InteractionTextSettings()
            .ok_or(EditorCommandError::RequiredPort(
                "page movement environment",
            ))?;
        let focused = self
            .dispatch
            .KeyboardState()
            .borrow()
            .focused_element
            .map(|el| el.Id());
        let limit = frame.PageOverlapLimit();
        let directional = frame.SelectionIsDirectional();
        let selection = frame
            .WithSelectionModifier(&settings, |flat, engine| {
                let id = focused?;
                let (overflow, padding, height) = flat.PageMovementFacts(id)?;
                let distance = VerticalScrollDistance(
                    overflow,
                    flat.IsEditableNode(&id),
                    padding,
                    height,
                    limit,
                );
                if distance == 0 {
                    return None;
                }
                let mut movement =
                    SelectionMovement::new(flat.FlatSelectionPositions(selection), directional);
                if !engine.Modify(
                    flat,
                    &mut movement,
                    alteration,
                    SelectionMove::Page {
                        direction,
                        distance,
                    },
                ) {
                    return None;
                }
                let moved = movement.Selection(flat);
                NativeDOMSelection(&moved.anchor, &moved.focus, moved.affinity)
            })
            .ok_or(EditorCommandError::RequiredPort("page selection movement"))?;
        let Some(selection) = selection else {
            return Ok(false);
        };
        frame.SetSelection(
            Some(selection),
            movement::PageMovementSelectionOptions(alteration, settings.editing_behavior),
        );
        Ok(true)
    }
}

/// move_commands.cc:65-112. The host supplies resident LayoutBox/viewport facts.
fn VerticalScrollDistance(
    overflow_scrollable: bool,
    editable: bool,
    padding_height: i32,
    visible_height: i32,
    page_overlap_limit: Option<u32>,
) -> i32 {
    if !overflow_scrollable && !editable {
        return 0;
    }
    interaction_scrolling::cc::input::scroll_utils::ScrollUtils::CalculatePageStep(
        padding_height.min(visible_height),
        page_overlap_limit,
    )
}
