// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:706-852,931-1264.
#![allow(non_snake_case)]

pub use interaction_editing_core::core::editing::commands::typing::{
    ITypingEngine, ImeTypingSelection, TypingBreak, TypingContext, TypingText,
};
pub use text_insertion::{
    ITextInsertionEngine, InsertedText, TextInsertionContext, TextInsertionEngine,
    TextInsertionResult,
};
pub use typing_deletion::{
    DeleteDirection, ITypingDeletionEngine, TypingDeletionContext, TypingDeletionEngine,
    TypingDeletionResult,
};

pub struct TypingEngine {
    insertion: Box<dyn ITextInsertionEngine>,
    deletion: Box<dyn ITypingDeletionEngine>,
}
impl TypingEngine {
    pub fn new(
        insertion: Box<dyn ITextInsertionEngine>,
        deletion: Box<dyn ITypingDeletionEngine>,
    ) -> Self {
        Self {
            insertion,
            deletion,
        }
    }
}
impl Default for TypingEngine {
    fn default() -> Self {
        Self::new(
            Box::new(TextInsertionEngine),
            Box::new(TypingDeletionEngine),
        )
    }
}

impl ITypingEngine for TypingEngine {
    fn InsertText(
        &self,
        context: &TypingContext<'_>,
        input: TypingText<'_>,
    ) -> Option<ImeTypingSelection> {
        // Empty input can still replace a selection. Single-line input uses
        // the same installed child as each run of a multiline insertion.
        let insert = |text: &[u16], selection: &ImeTypingSelection| {
            context.InsertRun(
                self.insertion.as_ref(),
                TypingText {
                    text,
                    selection,
                    ..input
                },
            )
        };
        let mut lines = input.text.split(|&unit| unit == 10);
        let first = lines.next().unwrap();
        if first.len() == input.text.len() {
            return insert(first, input.selection);
        }
        let mut ending = if first.is_empty() {
            input.selection.clone()
        } else {
            insert(first, input.selection)?
        };
        for line in lines {
            if context.CanInsertNewline(&ending)? {
                ending = context.InsertBreak(&ending, TypingBreak::Paragraph)?;
            }
            if !line.is_empty() {
                ending = insert(line, &ending)?;
            }
        }
        Some(ending)
    }

    fn InsertBreak(&self, context: &TypingContext<'_>, mut kind: TypingBreak) -> bool {
        let ending = context.EndingSelection();
        if kind == TypingBreak::QuotedParagraph && context.StartsInTable(&ending) {
            kind = TypingBreak::Paragraph;
        }
        if kind != TypingBreak::QuotedParagraph {
            match context.CanInsertNewline(&ending) {
                None => return false,
                Some(false) => return true,
                Some(true) => {}
            }
        }
        context.InsertBreak(&ending, kind).is_some()
    }

    fn Delete(&self, context: &TypingDeletionContext<'_>) -> TypingDeletionResult {
        self.deletion.Delete(context)
    }
}
