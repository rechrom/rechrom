// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:931-1264.
#![allow(non_snake_case)]

mod geometry;
mod root;

use geometry::Action;
use interaction_editing_core::core::editing::commands::paragraph_break::ParagraphExit;
pub use interaction_editing_core::core::editing::commands::typing_deletion::{
    DeleteDirection, ITypingDeletionEngine, TypingDeletionContext, TypingDeletionResult,
};

pub struct TypingDeletionEngine;

impl ITypingDeletionEngine for TypingDeletionEngine {
    fn Delete(&self, context: &TypingDeletionContext<'_>) -> TypingDeletionResult {
        if !context.HasFrame() {
            return Ok(());
        }
        let ending = context.EndingSelection();
        let raw = context.RawSelection(&ending);
        if raw.anchor.IsNull() {
            return Ok(());
        }
        if raw.anchor != raw.focus {
            return context.DeleteRange(&ending, &ending);
        }
        let action = match context.direction {
            DeleteDirection::Backward => Backward(context)?,
            DeleteDirection::Forward => {
                context.PrepareCaretDeletion();
                let starting = context.StartingSelection();
                let directional = context.IsDirectional();
                context.ReadGeometry(|view| {
                    geometry::ForwardDeletionGeometry(
                        view,
                        &ending,
                        &starting,
                        directional,
                        context.granularity,
                        context.kill_ring,
                    )
                })?
            }
        };
        match action {
            Action::None => Ok(()),
            Action::Select(selection) => {
                context.Select(&selection);
                Ok(())
            }
            Action::Delete {
                selection,
                after_undo,
            } => context.DeleteRange(&selection, after_undo.as_ref().unwrap_or(&selection)),
        }
    }
}

fn Backward(context: &TypingDeletionContext<'_>) -> TypingDeletionResult<Action> {
    if context
        .EditAtCaret(|command, caret| command.ExitEmptyParagraph(caret, ParagraphExit::MailQuote))?
    {
        // A mail quote exit publishes and continues from the updated caret.
        context.Publish(&context.EndingSelection());
    }
    context.PrepareCaretDeletion();
    let ending = context.EndingSelection();
    let directional = context.IsDirectional();
    let geometry = context.ReadGeometry(|view| {
        geometry::BeginBackwardDeletionGeometry(
            view,
            &ending,
            directional,
            context.granularity,
            context.kill_ring,
        )
    })?;
    if geometry.needs_list_breakout
        && context.EditAtCaret(|command, caret| {
            command.ExitEmptyParagraph(caret, ParagraphExit::ListItem)
        })?
    {
        context.Publish(&context.EndingSelection());
        return Ok(Action::None);
    }
    if context.ReadGeometry(|view| geometry::BackwardDeletionNeedsEmptyRoot(view, &geometry))?
        && context.EditAtCaret(root::MakeEditableRootEmpty)?
    {
        context.Publish(&context.EndingSelection());
        return Ok(Action::None);
    }
    let ending = context.EndingSelection();
    let starting = context.StartingSelection();
    context.ReadGeometry(|view| {
        geometry::FinishBackwardDeletionGeometry(
            view,
            geometry,
            &ending,
            &starting,
            context.granularity,
        )
    })
}
