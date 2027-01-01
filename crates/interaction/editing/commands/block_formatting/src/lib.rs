// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_block_element_command.cc:61-302.
//! Prepare a visible selection, run its command-specific action, and
//! restore the endpoints in their original editable scope.
#![allow(non_snake_case)]

mod split;

pub use interaction_editing_core::core::editing::commands::block_formatting::{
    BlockElementFormatter, BlockFormattingContext, BlockFormattingResult, IBlockFormattingEngine,
};
use interaction_editing_core::core::editing::{
    commands::{
        composite_edit_command,
        paragraph_editing_context::{EditResult, EditingAborted},
        paragraph_iteration,
        structural_editing_context::StructuralCommand,
    },
    position::{Position, PositionDOM as _},
};
use split::{
    EndOfNextParagraphSplittingTextNodesIfNeeded, RangeForParagraphSplittingTextNodesIfNeeded,
};

pub struct BlockFormattingEngine;

impl IBlockFormattingEngine for BlockFormattingEngine {
    fn Apply(&self, context: BlockFormattingContext<'_>) -> BlockFormattingResult {
        let BlockFormattingContext {
            command: c,
            formatter,
            start,
            end,
        } = context;
        let mut start = c.VisibleDeepEquivalent(&start);
        let mut end = c.VisibleDeepEquivalent(&end);
        let Some(_root) = start
            .ComputeContainerNode(c)
            .and_then(|n| c.RootEditable(n))
        else {
            return Ok(());
        };
        if start.IsNull() || end.IsNull() {
            return Ok(());
        }
        if c.EditingUseDomPositionApiEnabled() {
            let (dom_start, dom_end) = c.EndingDomRange();
            if [&dom_start, &dom_end]
                .iter()
                .any(|p| p.IsNull() || !p.AnchorNode().is_some_and(|n| c.IsConnected(n)))
            {
                return Ok(());
            }
            if dom_start != dom_end
                && dom_end.IsEquivalent(c, &c.StartOfParagraph(&dom_end))
                && !dom_end.AtLastEditingPositionForNode(c)
            {
                let previous = c.PreviousPositionWithinEditable(&dom_end);
                let previous = if previous.IsNull() {
                    dom_start.clone()
                } else {
                    previous
                };
                c.SetEndingRange(&dom_start, &previous);
                start = c.VisibleDeepEquivalent(&dom_start);
                end = c.VisibleDeepEquivalent(&previous);
                if start.IsNull() || end.IsNull() {
                    return Err(EditingAborted);
                }
            }
        } else if start != end && c.IsStartOfParagraph(&end) {
            let previous = c.PreviousPositionWithinEditable(&end);
            end = if previous.IsNull() {
                start.clone()
            } else {
                previous
            };
            c.SetEndingRange(&start, &end);
        }
        let (start, end) = paragraph_iteration::SelectionForParagraphIteration(c, start, end);
        if [&start, &end]
            .iter()
            .any(|p| !p.ComputeContainerNode(c).is_some_and(|n| c.Editable(n)))
        {
            return Ok(());
        }
        let [start_index, end_index] = c.VisiblePositionIndices(&start, &end);
        formatter.FormatSelection(c, &start, &end, &|| {
            FormatSelection(c, formatter, &start, &end)
        })?;
        c.UpdateStyleAndLayout();
        if let (Some((start_scope, start)), Some((end_scope, end))) = (start_index, end_index) {
            if start_scope == end_scope && start <= end {
                if let Some((start, end)) = c.VisibleRangeForIndices(start_scope, start, end) {
                    c.SetEndingRange(&start, &end);
                }
            }
        }
        Ok(())
    }
}

/// apply_block_element_command.cc:197-302. Keep relocatable next-paragraph
/// positions through each derived range mutation and table-cell boundary.
fn FormatSelection(
    c: &StructuralCommand,
    formatter: &dyn BlockElementFormatter,
    start: &Position<u64>,
    end: &Position<u64>,
) -> EditResult {
    let caret = c.MostForwardCaretPosition(start);
    if caret
        .AnchorNode()
        .is_some_and(|n| Some(*n) == c.RootEditable(*n) || c.NodeFacts(*n).table_cell)
    {
        let block = formatter.CreateBlockElement(c)?;
        composite_edit_command::InsertNodeAt(c, block, &caret)?;
        let br = c.CreateElement("br")?;
        c.Append(br, block)?;
        c.SetEndingPosition(&Position::BeforeNode(br));
        return Ok(());
    }
    let mut last = c.EndOfParagraph(end);
    let after_last = c.EndOfParagraph(&c.NextPosition(&last));
    let after_last = if after_last.IsNull() {
        None
    } else {
        Some(c.Track(&after_last)?)
    };
    let mut current = c.EndOfParagraph(start);
    let mut target_quote = None;
    loop {
        if current.IsNull() || after_last.as_ref().is_some_and(|p| current == c.Tracked(p)) {
            break;
        }
        let at_end = current == last;
        let (mut from, mut to) =
            RangeForParagraphSplittingTextNodesIfNeeded(c, &current, &mut last)?;
        current = c.VisibleDeepEquivalent(&to);
        let next = EndOfNextParagraphSplittingTextNodesIfNeeded(
            c, &current, &mut last, &mut from, &mut to,
        )?;
        let mut next = if next.IsNull() {
            None
        } else {
            Some(c.Track(&next)?)
        };
        let old_end = c.Track(&to)?;
        let cell = paragraph_iteration::EnclosingTableCell(c, &from);
        c.SetEndingRange(&from, &from);
        formatter.FormatRange(c, &from, &to, end, &mut target_quote, &mut next)?;
        if at_end {
            break;
        }
        let Some(next) = next else {
            break;
        };
        let next = c.Tracked(&next);
        if next.IsNull() || c.Tracked(&old_end).IsEquivalent(c, &next) {
            break;
        }
        if cell.is_some() && cell != paragraph_iteration::EnclosingTableCell(c, &next) {
            target_quote = None;
        }
        c.UpdateStyleAndLayout();
        let next = c.VisibleDeepEquivalent(&next);
        current = next;
    }
    Ok(())
}
