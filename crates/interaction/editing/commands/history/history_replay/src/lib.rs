// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/undo_step.cc:46-136.
#![allow(non_snake_case)]

pub use interaction_editing_core::core::editing::frame_editing::history::{
    HistoryDirection, HistoryReplayContext,
};
use interaction_editing_core::core::editing::set_selection_options::SetSelectionOptions;

// Kept: the embedder can replace or decline replay without replacing
// command availability, beforeinput targeting or the retained undo stack.
pub trait IHistoryReplayEngine {
    /// Returning false before WithStep leaves the pending entry untouched.
    fn Replay(&self, context: &HistoryReplayContext<'_>) -> bool;
}

pub struct HistoryReplayEngine;

impl IHistoryReplayEngine for HistoryReplayEngine {
    fn Replay(&self, context: &HistoryReplayContext<'_>) -> bool {
        context.WithStep(|step| {
            context.UpdateStyleAndLayout();
            match context.direction {
                HistoryDirection::Undo => {
                    for command in step.Commands().rev() {
                        command.DoUnapply();
                    }
                }
                HistoryDirection::Redo => {
                    for command in step.Commands() {
                        command.DoReapply();
                    }
                }
            }

            let _scope = context.EventQueueScope();
            let starting = context.RootEditableElement(&step.StartingSelection());
            let ending = context.RootEditableElement(&step.EndingSelection());
            context.DispatchEditableContentChangedEvents(starting.as_ref(), ending.as_ref());
            context.DispatchHistoryInput(starting.as_ref(), ending.as_ref());

            let target = match context.direction {
                HistoryDirection::Undo => step.StartingSelection(),
                HistoryDirection::Redo => step.EndingSelection(),
            };
            let selection = context.CorrectedSelectionAfterCommand(&target);
            context.ChangeSelectionAfterCommand(
                &selection,
                SetSelectionOptions {
                    should_close_typing: true,
                    should_clear_typing_style: true,
                    is_directional: step.SelectionIsDirectional(),
                    ..Default::default()
                },
            );
            context.ClearLastEditCommand();
            match context.direction {
                HistoryDirection::Undo => context.RegisterRedoStep(step),
                HistoryDirection::Redo => context.RegisterUndoStep(step),
            }
            // A focus handler may have changed the selection during the setter.
            context.RespondToChangedContentsForFrameSelection();
        });
        // A listener may have emptied the stack after the enabled check.
        true
    }
}
