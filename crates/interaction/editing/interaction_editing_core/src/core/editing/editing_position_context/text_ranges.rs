//! Plain text offsets and DOM ranges shared by typing, IME and caret painting.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! editing/plain_text_range.cc:59-205.
use super::text_run_positions::TextRunPositions;
use super::*;
use crate::core::editing::{
    iterators::{
        text_iterator::{self, TextIterator},
        text_iterator_behavior::TextIteratorBehavior,
    },
    plain_text_range::PlainTextRange,
};
use dom::DOMStaticRange;

pub fn RangePositions(range: DOMStaticRange) -> (Position<u64>, Position<u64>) {
    (
        Position::new(range.start.node_id, range.start.offset),
        Position::new(range.end.node_id, range.end.offset),
    )
}
pub fn RangeForOffsets(
    context: &EditingPositionContext<'_>,
    root: u64,
    offsets: PlainTextRange,
) -> Option<DOMStaticRange> {
    CreateRangeWithBehavior(
        context,
        root,
        offsets,
        TextIteratorBehavior::EmitsObjectReplacementCharacterBehavior(),
    )
}
pub(super) fn CreateRangeWithBehavior(
    context: &EditingPositionContext<'_>,
    root: u64,
    offsets: PlainTextRange,
    behavior: TextIteratorBehavior,
) -> Option<DOMStaticRange> {
    if offsets.start < 0 || offsets.end < offsets.start {
        return None;
    }
    let start = Position::FirstPositionInNode(root);
    let end = Position::LastPositionInNode(context, &root);
    let mut iterator = TextIterator::new(context, &start, &end, behavior);
    if offsets.start == 0 && offsets.end == 0 && iterator.AtEnd() {
        let point = DOMBoundaryPoint {
            node_id: iterator.CurrentContainer(),
            offset: 0,
        };
        return Some(DOMStaticRange {
            start: point,
            end: point,
        });
    }
    let mut count = 0;
    let mut result_start = None;
    let mut last_end = None;
    while !iterator.AtEnd() {
        let len = iterator.length();
        let mut run = TextRunPositions::Current(context, &iterator);
        let found_start =
            (offsets.start as usize) >= count && (offsets.start as usize) <= count + len;
        let found_end = (offsets.end as usize) >= count && (offsets.end as usize) <= count + len;
        if found_end {
            run.ResolveEnd(context, &mut iterator, Rule::CanCross);
        }
        if found_start {
            result_start = Some(run.PositionAt(context, offsets.start as usize - count));
        }
        if found_end {
            let result_end = run.PositionAt(context, offsets.end as usize - count);
            return Some(DOMStaticRange {
                start: Boundary(context, &result_start?)?,
                end: Boundary(context, &result_end)?,
            });
        }
        count += len;
        last_end = Some(run.end);
        iterator.Advance();
    }
    Some(DOMStaticRange {
        start: Boundary(context, &result_start?)?,
        end: Boundary(context, &last_end?)?,
    })
}
pub fn RangeOffsets(
    context: &EditingPositionContext<'_>,
    root: u64,
    range: DOMStaticRange,
) -> Option<PlainTextRange> {
    for point in [range.start, range.end] {
        if point.node_id != root && !context.IsDescendant(&point.node_id, &root) {
            return None;
        }
    }
    let (start, end) = RangePositions(range);
    let origin = Position::FirstPositionInNode(root);
    let behavior = TextIteratorBehavior::DefaultRangeLengthBehavior();
    let start_offset = text_iterator::RangeLength(context, &origin, &start, behavior);
    let end_offset = if range.Collapsed() {
        start_offset
    } else {
        text_iterator::RangeLength(context, &origin, &end, behavior)
    };
    Some(PlainTextRange {
        start: start_offset.try_into().ok()?,
        end: end_offset.try_into().ok()?,
    })
}

/// Caret painting already holds the lifecycle guard and the layout read.
/// Reuse that exact context for both ends of the composition selection.
pub fn CompositionSelectionOffsets(
    context: &EditingPositionContext<'_>,
    root: u64,
    selection: DOMSelection,
) -> Option<PlainTextRange> {
    context
        .SelectionOffsetsWithDirection(root, selection)
        .map(|(offsets, _)| offsets)
}

impl EditingPositionContext<'_> {
    /// Compute offsets and direction from the same ordered pair, even for
    /// a backward selection. Each layout read has one document and one range.
    pub(crate) fn SelectionOffsetsWithDirection(
        &self,
        root: u64,
        selection: DOMSelection,
    ) -> Option<(PlainTextRange, bool)> {
        let (range, forward) = self.SelectionRangeWithDirection(selection)?;
        Some((RangeOffsets(self, root, range)?, forward))
    }
}
