//! editor_command.cc:430-659,693-716. The event target range can differ
//! from the editing granularity, notably at a line or paragraph boundary.
use super::{Command as C, DeleteCommandContext, Source};
use interaction_editing_core::core::editing::{
    commands::paragraph_editing_context::EditingAborted,
    frame_selection::{RevealExtentOption, SelectionAlignment},
    ime::local_input_method_controller::{
        DeleteDirection::{Backward, Forward},
        DeleteEditorSelection, DeleteKeyPressed, DeleteSelectionToKillRing,
    },
    text_granularity::TextGranularity as G,
};

impl DeleteCommandContext<'_> {
    pub(super) fn Delete(&self) -> Result<bool, EditingAborted> {
        // DOM Delete and ForwardDelete edit at the caret without revealing
        // the selection or appending to the process-global kill ring.
        if self.command == C::Delete && self.source == Source::kMenuOrKeyBinding {
            DeleteEditorSelection(self.dispatch)?;
            return Ok(true);
        }
        let (direction, granularity) = match self.command {
            C::Delete
            | C::BackwardDelete
            | C::DeleteBackward
            | C::DeleteBackwardByDecomposingPreviousCharacter => (Backward, G::kCharacter),
            C::DeleteForward | C::ForwardDelete => (Forward, G::kCharacter),
            C::DeleteToBeginningOfLine => (Backward, G::kLineBoundary),
            C::DeleteToEndOfLine => (Forward, G::kLineBoundary),
            C::DeleteToBeginningOfParagraph => (Backward, G::kParagraphBoundary),
            C::DeleteToEndOfParagraph => (Forward, G::kParagraphBoundary),
            C::DeleteWordBackward => (Backward, G::kWord),
            C::DeleteWordForward => (Forward, G::kWord),
            _ => return Ok(false),
        };
        let frame = self.FrameSelection();
        let kill_ring = granularity != G::kCharacter;
        if kill_ring
            && frame
                .CreateVisibleSelection(frame.Current())
                .is_some_and(|s| s.anchor != s.focus)
        {
            DeleteSelectionToKillRing(self.dispatch, direction)?;
        } else {
            DeleteKeyPressed(self.dispatch, direction, granularity, kill_ring)?;
            if kill_ring {
                // Selection publication starts a new sequence. Consecutive
                // kills must continue appending to the existing one.
                self.dispatch
                    .EditingOwners()
                    .ime_typing
                    .editor
                    .SetStartNewKillRingSequence(false);
            }
        }
        if self.source == Source::kMenuOrKeyBinding
            && !self
                .dispatch
                .EditingOwners()
                .ime_typing
                .editor
                .PreventRevealSelection()
            && frame.IsAvailable()
        {
            frame.RevealSelection(
                SelectionAlignment::EdgeIfNeeded,
                RevealExtentOption::kDoNotRevealExtent,
            );
        }
        Ok(true)
    }
}
