// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.cc:868-943.
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand,
    },
    editing_utilities::IsCollapsibleWhitespace,
    position::{Position, PositionTree},
};
pub(super) fn Prepare(c: &StructuralCommand, p: &mut Position<u64>) -> EditResult {
    let Some(text) = p
        .AnchorNode()
        .copied()
        .filter(|n| c.IsText(n) && c.NodeFacts(*n).richly_editable)
    else {
        return Ok(());
    };
    let facts = c.NodeFacts(text);
    if c.CharacterDataLength(&text) == Some(0) || facts.has_layout && facts.preserve_spaces {
        return Ok(());
    }
    let upstream = c.MostBackwardCaretPosition(p);
    let tracked = c.Track(&upstream)?;
    crate::insignificant::DeleteInsignificant(c, &upstream, &c.MostForwardCaretPosition(p))?;
    c.UpdateStyleAndLayout();
    *p = c.MostForwardCaretPosition(&c.Tracked(&tracked));
    let previous = if c.EditingUseDomPositionApi() {
        c.MoveByGrapheme(p, false)
    } else {
        c.PreviousPosition(&c.VisibleDeepEquivalent(p))
    };
    ReplaceCollapsibleWhitespace(c, &previous)?;
    c.UpdateStyleAndLayout();
    let position = if c.EditingUseDomPositionApi() {
        p.clone()
    } else {
        c.VisibleDeepEquivalent(p)
    };
    ReplaceCollapsibleWhitespace(c, &position)
}
fn ReplaceCollapsibleWhitespace(c: &StructuralCommand, p: &Position<u64>) -> EditResult {
    if !IsCollapsibleWhitespace(c.CharacterAtVisibleBoundary(p, false)) {
        return Ok(());
    }
    let p = c.MostForwardCaretPosition(p);
    if let Some(text) = p.ComputeContainerNode(c).filter(|n| c.IsText(n)) {
        c.ReplaceText(text, p.ComputeOffsetInContainerNode(c), 1, &[0xA0])?;
    }
    Ok(())
}
