// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_block_element_command.cc:304-497.
//! Keep the live selection and the next paragraph aligned across text splits.
use super::{EditResult, EditingAborted, Position, StructuralCommand};
use interaction_editing_core::core::editing::position::PositionTree as _;

fn TextContainer(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    if !p.IsOffsetInAnchor() {
        return None;
    }
    p.ComputeContainerNode(c)
        .filter(|n| c.IsText(n) && c.NodeFacts(*n).has_layout)
}
fn IsNewLine(c: &StructuralCommand, p: &Position<u64>) -> bool {
    p.ComputeContainerNode(c).is_some_and(|n| {
        c.IsText(&n) && c.TextCodeUnit(n, p.ComputeOffsetInContainerNode(c)) == Some(10)
    })
}
/// :330-426. SplitTextNode retains the original text as the right half. All
/// source offsets are adjusted immediately before the next lifecycle query.
pub(super) fn RangeForParagraphSplittingTextNodesIfNeeded(
    c: &StructuralCommand,
    current_end: &Position<u64>,
    last_end: &mut Position<u64>,
) -> EditResult<(Position<u64>, Position<u64>)> {
    let mut start = c.StartOfParagraph(current_end);
    let mut end = current_end.clone();
    let mut same = false;
    if let Some(start_text) = TextContainer(c, &start) {
        same = TextContainer(c, &end) == Some(start_text);
        let same_last = TextContainer(c, last_end) == Some(start_text);
        let facts = c.NodeFacts(start_text);
        if facts.preserve_breaks
            && IsNewLine(c, &start)
            && !IsNewLine(c, &start.PreviousCodeUnitPosition(c))
            && start.ComputeOffsetInContainerNode(c) > 0
        {
            start = c.StartOfParagraph(&end.PreviousCodeUnitPosition(c));
        }
        let offset = start.ComputeOffsetInContainerNode(c);
        if facts.preserve_spaces && offset > 0 {
            let text = start.ComputeContainerNode(c).ok_or(EditingAborted)?;
            c.SplitText(text, offset)?;
            c.UpdateStyleAndLayout();
            start = Position::FirstPositionInNode(text);
            if same {
                end = Position::new(
                    text,
                    end.ComputeOffsetInContainerNode(c).saturating_sub(offset),
                );
            }
            if same_last {
                *last_end = Position::new(
                    text,
                    last_end
                        .ComputeOffsetInContainerNode(c)
                        .saturating_sub(offset),
                );
            }
        }
    }
    if let Some(end_text) = TextContainer(c, &end) {
        let same_last = TextContainer(c, last_end) == Some(end_text);
        let facts = c.NodeFacts(end_text);
        let offset = end.ComputeOffsetInContainerNode(c);
        let length = c.CharacterDataLength(&end_text).ok_or(EditingAborted)?;
        if facts.preserve_breaks
            && start == end
            && offset < length
            && same_last
            && offset >= last_end.ComputeOffsetInContainerNode(c)
        {
            *last_end = end.clone();
        }
        if c.Editable(end_text) && facts.preserve_spaces && offset > 0 && offset < length {
            c.SplitText(end_text, offset)?;
            c.UpdateStyleAndLayout();
            let previous = c.PreviousSibling(&end_text).ok_or(EditingAborted)?;
            if same {
                start = Position::FirstPositionInOrBeforeNode(c, &previous);
            }
            if same_last {
                *last_end = if last_end.ComputeOffsetInContainerNode(c) == offset {
                    Position::LastPositionInOrAfterNode(c, &previous)
                } else {
                    Position::new(
                        end_text,
                        last_end
                            .ComputeOffsetInContainerNode(c)
                            .saturating_sub(offset),
                    )
                };
            }
            end = Position::LastPositionInNode(c, &previous);
        }
    }
    Ok((start, end))
}
/// :428-497. A leading preserved newline is isolated before cloning trims the
/// moved range, so iteration keeps the same next paragraph owner.
pub(super) fn EndOfNextParagraphSplittingTextNodesIfNeeded(
    c: &StructuralCommand,
    current_end: &Position<u64>,
    last_end: &mut Position<u64>,
    start: &mut Position<u64>,
    end: &mut Position<u64>,
) -> EditResult<Position<u64>> {
    let next = c.EndOfParagraph(&c.NextPosition(current_end));
    let Some(text) = TextContainer(c, &next) else {
        return Ok(next);
    };
    let offset = next.ComputeOffsetInContainerNode(c);
    if !c.NodeFacts(text).preserve_breaks
        || offset == 0
        || !IsNewLine(c, &Position::FirstPositionInNode(text))
    {
        return Ok(next);
    }
    if c.CharacterDataLength(&text).is_some_and(|len| len > 1) {
        c.SplitText(text, 1)?;
    }
    c.UpdateStyleAndLayout();
    let previous = c.PreviousSibling(&text).filter(|n| c.IsText(n));
    if start.ComputeContainerNode(c) == Some(text) {
        if let Some(previous) = previous {
            *start = Position::new(previous, start.ComputeOffsetInContainerNode(c));
        }
    }
    if end.ComputeContainerNode(c) == Some(text) {
        if let Some(previous) = previous {
            *end = Position::new(previous, end.ComputeOffsetInContainerNode(c));
        }
    }
    if last_end.ComputeContainerNode(c) == Some(text) {
        let last_offset = last_end.ComputeOffsetInContainerNode(c);
        if last_offset < offset {
            if let Some(previous) = previous.filter(|n| {
                c.CharacterDataLength(n)
                    .is_some_and(|len| last_offset <= len)
            }) {
                *last_end = Position::new(previous, last_offset);
            }
        } else {
            *last_end = Position::new(text, last_offset - 1);
        }
    }
    Ok(c.VisibleDeepEquivalent(&Position::new(text, offset - 1)))
}
