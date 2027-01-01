// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:757-1029.
#![allow(non_snake_case)]

mod insignificant;
mod rebalance;
mod split;

use interaction_editing_core::core::editing::commands::structural_editing_context::StructuralCommand;
pub use interaction_editing_core::core::editing::commands::whitespace_rebalance::{
    IWhitespaceRebalanceEngine, WhitespaceEdit, WhitespaceRebalanceMode, WhitespaceRebalanceResult,
};

pub struct WhitespaceRebalanceEngine;

impl IWhitespaceRebalanceEngine for WhitespaceRebalanceEngine {
    fn Rebalance(
        &self,
        command: &StructuralCommand,
        edit: WhitespaceEdit<'_>,
    ) -> WhitespaceRebalanceResult {
        match edit {
            WhitespaceEdit::Inserted {
                start,
                end,
                text,
                mode,
            } => rebalance::Inserted(command, start, end, text, mode),
            WhitespaceEdit::Boundary(position) => rebalance::At(command, position),
            WhitespaceEdit::BeforeSplit(position) => split::Prepare(command, position),
            WhitespaceEdit::DeleteInsignificantDownstream(position) => {
                insignificant::Downstream(command, position)
            }
        }
    }
}
