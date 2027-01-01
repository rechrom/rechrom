// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:931-1264.
//! All edits and notifications belong to the open typing command. Geometry
//! borrows expire before the engine publishes an edit or calls into the DOM.
use super::{
    paragraph_editing_context::EditResult,
    structural_editing_context::StructuralCommand,
    typing_command::{CommandType, TypingCommand, TypingCommandState},
};
use crate::core::editing::{
    editing_owners::ImeTypingSelection,
    frame_editing::TypingHost,
    position::Position, text_granularity::TextGranularity,
};
use std::rc::Rc;

mod geometry;
pub use geometry::{IDeletionQuery, TypingDeletionGeometry};

pub use crate::core::editing::frame_editing::DeleteDirection;

pub type TypingDeletionResult<T = ()> = EditResult<T>;

// Kept: the embedder can replace directional typing deletion separately
// from command dispatch and the structural range deletion engine.
pub trait ITypingDeletionEngine {
    fn Delete(&self, context: &TypingDeletionContext<'_>) -> TypingDeletionResult;
}

pub struct TypingDeletionContext<'a> {
    pub(super) typing: &'a TypingCommand,
    pub(super) host: &'a TypingHost<'a, 'a>,
    pub(super) command: &'a Rc<TypingCommandState>,
    pub direction: DeleteDirection,
    pub granularity: TextGranularity,
    pub kill_ring: bool,
}

impl TypingDeletionContext<'_> {
    pub fn HasFrame(&self) -> bool {
        self.host.HasFrame()
    }
    pub fn EndingSelection(&self) -> ImeTypingSelection {
        self.command.composite.EndingSelection()
    }
    pub fn StartingSelection(&self) -> ImeTypingSelection {
        self.command.composite.StartingSelection()
    }
    pub fn RawSelection(
        &self,
        selection: &ImeTypingSelection,
    ) -> crate::core::editing::visible_selection::VisibleSelection<u64> {
        self.host.RawDOMSelection(selection)
    }
    pub fn IsDirectional(&self) -> bool {
        self.command.composite.SelectionIsDirectional()
    }
    pub fn PrepareCaretDeletion(&self) {
        self.command.smart_delete.set(false);
        self.host.UpdateStyleAndLayoutForEditing();
    }
    pub fn ReadGeometry<T>(&self, read: impl FnOnce(&TypingDeletionGeometry<'_>) -> T) -> EditResult<T> {
        self.host.ReadDeletionGeometry(read)
    }
    pub fn EditAtCaret(
        &self,
        edit: impl FnOnce(&StructuralCommand, &Position<u64>) -> EditResult<bool>,
    ) -> EditResult<bool> {
        self.host.DeletionAtCaret(&self.command.composite, edit)
    }
    pub fn Publish(&self, ending: &ImeTypingSelection) {
        if self.HasFrame() {
            let kind = match self.direction {
                DeleteDirection::Forward => CommandType::ForwardDeleteKey,
                DeleteDirection::Backward => CommandType::DeleteKey,
            };
            self.typing
                .TypingAddedToOpenCommand(self.host, self.command, ending, kind, None);
        }
    }

    pub fn Select(&self, selection: &ImeTypingSelection) {
        self.command.composite.SetEndingSelection(selection.clone());
        if self.host.EditingUseDomPositionApiEnabled() {
            self.command
                .composite
                .SetEndingDomSelection(selection.clone());
        }
        self.Publish(selection);
    }

    /// typing_command.cc:1068-1123,1224-1264. Keep kill-ring, undo selection,
    /// accessibility and input publication on the caller's current frame.
    pub fn DeleteRange(
        &self,
        selection: &ImeTypingSelection,
        after_undo: &ImeTypingSelection,
    ) -> TypingDeletionResult {
        let raw = self.host.RawDOMSelection(selection);
        if raw.anchor.IsNull() || raw.anchor == raw.focus {
            return Ok(());
        }
        if self.kill_ring {
            self.host.AddToKillRing(selection)?;
        }
        let forward = self.direction == DeleteDirection::Forward;
        if self.host.ShouldUndoOfDeleteSelectText()
            && (forward || self.command.opened_by_backward_delete.get())
        {
            self.command
                .composite
                .SetStartingSelection(after_undo.clone());
            if self.host.EditingUseDomPositionApiEnabled() {
                self.command
                    .composite
                    .SetStartingDomSelection(after_undo.clone());
            }
        }
        if !forward {
            self.host
                .NotifyAccessibilityOfDeletionInTextField(selection);
        }
        let ending = self.host.RawDOMSelection(&self.EndingSelection());
        let expand = !ending.anchor.IsNull() && ending.anchor != ending.focus;
        let ending = self.host.DeleteSelectionIfRange(
            selection,
            &self.command.composite,
            self.command.smart_delete.get(),
            expand,
        )?;
        self.command.smart_delete.set(false);
        self.Publish(&ending);
        Ok(())
    }
}
