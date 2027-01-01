//! Normalize non-breaking spaces in the inserted region after paste or drop.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! replace_selection_command.cc:2411-2492.
#![allow(non_snake_case)]

use foundation::RuntimeEnabledFeatures;
use interaction_editing_core::core::editing::{
    commands::{
        paragraph_editing_context::EditResult, replace_selection_command::ReplacementRange,
        structural_editing_context::StructuralCommand,
    },
    editing_utilities::IsWhitespace,
    ephemeral_range::EphemeralRange,
    position::{Position, PositionTree},
};
use std::ops::Range;

// Kept: the editor can preserve non-breaking spaces independently of the
// earlier decision to add space at a fragment boundary.
pub trait INbspNormalizationEngine {
    fn Normalize(&self, command: &StructuralCommand, range: &ReplacementRange) -> EditResult;
}

pub struct NbspNormalizationEngine;

impl INbspNormalizationEngine for NbspNormalizationEngine {
    fn Normalize(&self, ctx: &StructuralCommand, range: &ReplacementRange) -> EditResult {
        if !RuntimeEnabledFeatures::NormalizeNbspForPasteAndDropEnabled() {
            return Ok(());
        }
        let Some(anchor) = ctx.EndingAnchorNode() else {
            return Ok(());
        };
        let eligible = if RuntimeEnabledFeatures::NormalizeNbspRichTextOnlyEnabled() {
            ctx.NodeFacts(anchor).richly_editable
        } else {
            ctx.Editable(anchor)
        };
        if !eligible {
            return Ok(());
        }
        let source = EphemeralRange::new(range.start.clone(), range.end.clone());
        if source.IsNull() {
            return Ok(());
        }
        ctx.UpdateStyleAndLayout();

        // Read all original neighbors before any ReplaceText can reenter editing.
        let mut replacements = Vec::new();
        for node in source.Nodes(ctx).filter(|n| ctx.IsText(n)) {
            let facts = ctx.NodeFacts(node);
            if !facts.has_layout || (facts.preserve_spaces && facts.richly_editable) {
                continue;
            }
            let Some(data) = ctx.GetDocument().TextNodeData(node) else {
                continue;
            };
            let start = if range.start.AnchorNode() == Some(&node) {
                range.start.ComputeOffsetInContainerNode(ctx)
            } else {
                0
            };
            let end = if range.end.AnchorNode() == Some(&node) {
                range.end.ComputeOffsetInContainerNode(ctx)
            } else {
                data.len()
            };
            if let Some(text) = NormalizeText(&data, start..end, |before| {
                let offset = if before { 0 } else { data.len() };
                ctx.CharacterAtVisibleBoundary(&Position::new(node, offset), before)
            }) {
                replacements.push((node, text));
            }
        }
        for (node, text) in replacements {
            ctx.ReplaceText(node, 0, text.len(), &text)?;
        }
        Ok(())
    }
}

// The document retains the immutable UTF-16 data until the first change.
fn NormalizeText(
    data: &[u16],
    offsets: Range<usize>,
    boundary: impl Fn(bool) -> u16,
) -> Option<Vec<u16>> {
    let mut replacement = None;
    for i in offsets.start..offsets.end.min(data.len()) {
        if data[i] != 0xa0 {
            continue;
        }
        let previous = if i == 0 { boundary(true) } else { data[i - 1] };
        let next = data.get(i + 1).copied().unwrap_or_else(|| boundary(false));
        if previous != 0 && !IsWhitespace(previous) && next != 0 && !IsWhitespace(next) {
            replacement.get_or_insert_with(|| data.to_vec())[i] = 0x20;
        }
    }
    replacement
}

#[cfg(test)]
mod tests {
    use super::NormalizeText;

    #[test]
    fn normalized_range_keeps_neighboring_spaces_and_utf16() {
        let text = [97, 160, 98, 160, 0xd83d, 0xde42, 160, 99];
        let changed = NormalizeText(&text, 2..7, |_| unreachable!()).unwrap();
        assert_eq!(changed, [97, 160, 98, 32, 0xd83d, 0xde42, 32, 99]);
        assert_eq!(text[3], 160);
    }

    #[test]
    fn unchanged_text_needs_no_replacement_or_unrelated_boundary_reads() {
        for text in [&[97, 98][..], &[97, 160, 160, 98], &[97, 32, 160, 98]] {
            assert!(NormalizeText(text, 0..text.len(), |_| unreachable!()).is_none());
        }
        assert!(NormalizeText(&[160, 97], 0..2, |_| 0).is_none());
        assert_eq!(
            NormalizeText(&[160, 97], 0..2, |before| {
                assert!(before);
                98
            }),
            Some(vec![32, 97])
        );
    }
}
