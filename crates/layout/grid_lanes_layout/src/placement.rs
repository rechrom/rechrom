//! Blink core/layout/grid_lanes/grid_lanes_running_positions.cc:19-236,738-772.
//! Non-dense placement only needs the open end of each track.
use crate::lane_data::{LaneEntry, NestedLanes};
use crate::openings::{Openings, Placement};
use foundation::LayoutUnit;
use grid_tracks::{
    items::{GridItemData, GridItems},
    tracks::GridLayoutTrackCollection,
};
use layout_style::style::grid_area::GridSpan;
use std::collections::VecDeque;

pub(super) struct RunningPositions {
    ends: Vec<LayoutUnit>,
    cursor: usize,
    reverse: bool,
    tolerance: LayoutUnit,
    pub(super) gap: LayoutUnit,
    openings: Option<Openings>,
}

impl RunningPositions {
    pub fn new(count: u32, reverse: bool, tolerance: LayoutUnit, gap: LayoutUnit) -> Self {
        let count = count as usize;
        Self {
            ends: vec![LayoutUnit::new(); count],
            cursor: if reverse { count } else { 0 },
            reverse,
            tolerance,
            gap,
            openings: None,
        }
    }

    pub fn TrackOpenings(&mut self, tracks: &GridLayoutTrackCollection, dense: bool) {
        self.openings = Some(Openings::new(tracks, dense));
    }

    pub fn AlignmentCandidates(
        &self,
        items: &GridItems,
        tracks: &GridLayoutTrackCollection,
        extent: LayoutUnit,
    ) -> Vec<(u32, LayoutUnit)> {
        self.openings
            .as_ref()
            .expect("stacking alignment tracks openings")
            .AlignmentCandidates(&self.ends, items, tracks, extent, self.gap)
    }

    // grid_lanes_running_positions.h:108-112, .cc:324-359.
    // A collapsed auto-fit track cannot receive an item or grow the stack.
    pub fn Collapse(&mut self, collapsed: &[u32]) {
        for &line in collapsed {
            self.ends[line as usize] = LayoutUnit::Max();
        }
    }

    // A candidate starts at the largest running position in its span.
    // Keep the maxima in decreasing order as the window advances.
    fn Candidates(&self, width: usize) -> impl Iterator<Item = LayoutUnit> + '_ {
        let mut maxima = VecDeque::<usize>::new();
        self.ends.iter().enumerate().filter_map(move |(i, &end)| {
            if maxima.front().is_some_and(|&j| j + width <= i) {
                maxima.pop_front();
            }
            while maxima.back().is_some_and(|&j| self.ends[j] <= end) {
                maxima.pop_back();
            }
            maxima.push_back(i);
            (i + 1 >= width).then(|| self.ends[maxima[0]])
        })
    }

    pub fn Resolve(&self, span: GridSpan) -> (GridSpan, LayoutUnit) {
        if !span.IsIndefinite() {
            let range = span.StartLine() as usize..span.EndLine() as usize;
            let start = *self.ends[range].iter().max().unwrap();
            return (span, start);
        }

        // Among positions within the tolerance of the minimum, choose the
        // first at the cursor in track order, wrapping at most once.
        let width = span.IndefiniteSpanSize() as usize;
        let maxima;
        let candidates = if width == 1 {
            self.ends.as_slice()
        } else {
            maxima = self.Candidates(width).collect::<Vec<_>>();
            maxima.as_slice()
        };
        let limit = *candidates.iter().min().unwrap() + self.tolerance;
        let eligible = |&i: &usize| candidates[i] <= limit;
        let line = if self.reverse {
            let split = self.cursor.saturating_sub(width - 1);
            (0..split)
                .rev()
                .chain((split..candidates.len()).rev())
                .find(eligible)
        } else {
            let split = self.cursor.min(candidates.len());
            (split..candidates.len()).chain(0..split).find(eligible)
        }
        .expect("a minimum position is always eligible");
        let start = candidates[line];
        (
            GridSpan::TranslatedDefiniteGridSpan(line as u32, (line + width) as u32),
            start,
        )
    }

    // grid_lanes_layout_algorithm.cc:1393-1435,1530-1566. Place only
    // after measuring the outer size. Filling a skipped space preserves
    // the ordinary cursor, even when the item switches to another span.
    pub fn Place(
        &mut self,
        index: u32,
        item: &mut GridItemData,
        tracks: &GridLayoutTrackCollection,
        start: LayoutUnit,
        size: LayoutUnit,
        nested: Option<&mut NestedLanes>,
    ) -> (LayoutUnit, LaneEntry) {
        let axis = tracks.Direction();
        let span = *item.Span(axis);
        if let Some(openings) = &mut self.openings {
            let placement = Placement {
                span,
                auto: item.is_auto_placed,
                start,
                size: (size + self.gap).ClampNegativeToZero(),
                index,
            };
            if let Some((packed, offset, entry)) = openings.Pack(
                &mut self.ends,
                &placement,
                self.reverse,
                self.tolerance,
                nested,
            ) {
                // The chosen span already uses translated track indices.
                item.UpdateSpan(&packed, axis, 0, tracks);
                return (offset, entry);
            }
            openings.Record(&self.ends, &placement);
        }
        self.Advance(span, item.is_auto_placed, start, size);
        (start, LaneEntry::Direct)
    }

    // grid_lanes_layout_algorithm.cc:1379-1393,1533-1567. Negative
    // margins cannot move the open end backwards. Only auto items move
    // the cursor, even when an explicit item occupies the next track.
    pub fn Advance(&mut self, span: GridSpan, auto: bool, start: LayoutUnit, size: LayoutUnit) {
        let begin = span.StartLine() as usize;
        let end = span.EndLine() as usize;
        self.ends[begin..end].fill(start + (size + self.gap).ClampNegativeToZero());
        if auto {
            self.cursor = if self.reverse { begin } else { end };
        }
    }

    pub fn Size(&self) -> LayoutUnit {
        (self
            .ends
            .iter()
            .copied()
            .filter(|&end| end != LayoutUnit::Max())
            .max()
            .unwrap_or_default()
            - self.gap)
            .ClampNegativeToZero()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanning_candidates_wrap_at_both_ends_and_respect_tolerance() {
        let px = LayoutUnit::from_signed;
        for reverse in [false, true] {
            for tolerance in [px(0), px(4), LayoutUnit::Max()] {
                let mut positions = RunningPositions::new(5, reverse, tolerance, px(2));
                positions.ends = [11, 3, 7, 4, 11].map(px).to_vec();
                for width in 1..=5 {
                    let candidates: Vec<_> = positions
                        .ends
                        .windows(width)
                        .map(|span| *span.iter().max().unwrap())
                        .collect();
                    let limit = *candidates.iter().min().unwrap() + tolerance;
                    for cursor in 0..=5 {
                        positions.cursor = cursor;
                        let mut lines: Vec<_> = (0..candidates.len())
                            .filter(|&i| candidates[i] <= limit)
                            .collect();
                        if reverse {
                            lines.reverse();
                        }
                        let expected = *lines
                            .iter()
                            .find(|&&line| {
                                if reverse {
                                    line + width <= cursor
                                } else {
                                    line >= cursor
                                }
                            })
                            .unwrap_or(&lines[0]);
                        let (span, start) =
                            positions.Resolve(GridSpan::IndefiniteGridSpan(width as u32));
                        assert_eq!(span.StartLine() as usize, expected);
                        assert_eq!(span.EndLine() as usize, expected + width);
                        assert_eq!(start, candidates[expected]);
                    }
                }
            }
        }
    }

    #[test]
    fn explicit_items_leave_the_cursor_and_negative_margins_never_rewind() {
        let px = LayoutUnit::from_signed;
        let mut positions = RunningPositions::new(3, false, LayoutUnit::Max(), px(4));
        let (span, start) = positions.Resolve(GridSpan::IndefiniteGridSpan(1));
        positions.Advance(span, true, start, px(12));
        let (span, start) = positions.Resolve(GridSpan::TranslatedDefiniteGridSpan(0, 2));
        assert_eq!(start, px(16));
        positions.Advance(span, false, start, px(-20));
        let (next, top) = positions.Resolve(GridSpan::IndefiniteGridSpan(1));
        assert_eq!(next.StartLine(), 1);
        assert_eq!(top, px(16));
        assert_eq!(positions.Size(), px(12));
    }
}
