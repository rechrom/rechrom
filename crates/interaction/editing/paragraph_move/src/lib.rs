// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:1277-1990.
#![allow(non_snake_case)]

mod cleanup;
mod cloning;
mod nodes;
mod serialized;

pub use interaction_editing_core::core::editing::commands::paragraph_move::{
    IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
    ParagraphMoveResult, ParagraphTransferContext,
};

pub struct ParagraphMoveEngine;

impl IParagraphMoveEngine for ParagraphMoveEngine {
    fn MoveNodes(&self, context: ParagraphMoveContext<'_>) -> ParagraphMoveResult<MovedParagraph> {
        nodes::Move(context)
    }

    fn MoveWithClones(&self, context: ParagraphCloneContext<'_>) -> ParagraphMoveResult {
        cloning::Move(context)
    }

    fn MoveWithFragment(
        &self,
        context: ParagraphTransferContext<'_, '_, '_>,
    ) -> ParagraphMoveResult {
        serialized::Move(context)
    }
}
