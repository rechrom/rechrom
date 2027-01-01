// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source visible_units_paragraph.cc:161-183.
//! Paragraph-edge equivalence over the command's live positions.
use super::position::Position;
use crate::core::editing::commands::structural_editing_context::StructuralCommand;
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};

pub fn IsParagraphEdge(ctx: &StructuralCommand, p: &Position<u64>, start: bool) -> bool {
    if start {
        ctx.IsStartOfParagraph(p)
    } else {
        ctx.IsEndOfParagraph(p)
    }
}
