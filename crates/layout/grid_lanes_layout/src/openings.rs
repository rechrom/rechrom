//! Blink core/layout/grid_lanes/grid_lanes_running_positions.cc:167-323,362-712.
//! Only dense packing and stacking-axis alignment need the skipped space.
//! The unbounded last opening starts at the ordinary running position.
use crate::lane_data::{LaneEntry, NestedLanes};
use foundation::LayoutUnit;
use grid_tracks::{items::GridItems, tracks::GridLayoutTrackCollection};
use layout_style::style::grid_area::GridSpan;

#[derive(Clone, Copy)]
struct Opening {
    start: LayoutUnit,
    end: LayoutUnit,
    // Index in placement order. An opening at the start can have no item above it.
    above: Option<u32>,
}

#[derive(Default)]
struct Track {
    gaps: Vec<Opening>,
    above_tail: Option<u32>,
}

impl Track {
    // End positions are sorted. Keep equality for exact fits and for
    // zero-size items on a shared boundary.
    fn FirstPossible(&self, start: LayoutUnit, size: LayoutUnit) -> usize {
        self.gaps
            .partition_point(|gap| gap.end < start || gap.end - start < size)
    }

    fn OccupyTail(&mut self, tail: LayoutUnit, start: LayoutUnit, index: u32) {
        if tail < start {
            self.gaps.push(Opening {
                start: tail,
                end: start,
                above: self.above_tail,
            });
        }
        self.above_tail = Some(index);
    }

    // Lines 595-678. Preserve the original predecessor above the item.
    // Any space below it now belongs to the newly inserted item.
    fn Fill(
        &mut self,
        tail: &mut LayoutUnit,
        start: LayoutUnit,
        size: LayoutUnit,
        index: u32,
    ) -> LaneEntry {
        let slot = self.FirstPossible(start, size);
        let end = start + size;
        let Some(&gap) = self.gaps.get(slot) else {
            self.OccupyTail(*tail, start, index);
            *tail = end;
            return LaneEntry::Direct;
        };
        debug_assert!(gap.start <= start && end <= gap.end);
        let upper = Opening { end: start, ..gap };
        let lower = Opening {
            start: end,
            end: gap.end,
            above: Some(index),
        };
        match (gap.start < start, end < gap.end) {
            (true, true) => {
                self.gaps[slot] = lower;
                self.gaps.insert(slot, upper);
            }
            (true, false) => self.gaps[slot] = upper,
            (false, true) => self.gaps[slot] = lower,
            (false, false) => {
                self.gaps.remove(slot);
            }
        }
        LaneEntry::Nested
    }
}

pub(super) struct Placement {
    pub span: GridSpan,
    pub auto: bool,
    pub start: LayoutUnit,
    pub size: LayoutUnit,
    pub index: u32,
}

pub(super) struct Openings {
    tracks: Vec<Track>,
    lines: Vec<LayoutUnit>,
    gutter: LayoutUnit,
    has_gaps: bool,
}

impl Openings {
    pub fn new(tracks: &GridLayoutTrackCollection, dense: bool) -> Self {
        let count = tracks.EndLineOfImplicitGrid() as usize;
        Self {
            tracks: (0..count).map(|_| Track::default()).collect(),
            lines: if dense {
                tracks.ComputeExpandedPositions()
            } else {
                Vec::new()
            },
            gutter: tracks.GutterSize(),
            has_gaps: false,
        }
    }

    pub fn Record(&mut self, ends: &[LayoutUnit], placement: &Placement) {
        let Placement {
            span, start, index, ..
        } = *placement;
        for line in span.StartLine() as usize..span.EndLine() as usize {
            self.has_gaps |= ends[line] < start;
            self.tracks[line].OccupyTail(ends[line], start, index);
        }
    }

    // Lines 362-372,691-712. All candidate spans have the same number of
    // internal gutters. Remove only the trailing gutter when comparing them.
    fn UsedSize(&self, line: usize, width: usize) -> LayoutUnit {
        let end = line + width;
        let mut size = self.lines[end] - self.lines[line];
        if end < self.tracks.len() {
            size -= self.gutter;
        }
        size
    }

    // Lines 374-435. Intersect the ordered openings without recursing on
    // the span length. A later start rules out every earlier position.
    // Retry from that lower bound if an earlier track no longer fits.
    fn Intersect(tracks: &[Track], ends: &[LayoutUnit], size: LayoutUnit) -> Option<LayoutUnit> {
        let mut start = LayoutUnit::new();
        loop {
            let previous = start;
            let mut end = LayoutUnit::Max();
            for (track, &tail) in tracks.iter().zip(ends) {
                if let Some(gap) = track.gaps.get(track.FirstPossible(start, size)) {
                    start = start.max(gap.start);
                    end = end.min(gap.end);
                } else {
                    start = start.max(tail);
                }
            }
            if end == LayoutUnit::Max() {
                // A path made entirely of tails is ordinary placement.
                return None;
            }
            if start <= end && end - start >= size {
                return Some(start);
            }
            debug_assert!(start > previous);
        }
    }

    // Lines 437-561. Compute the tolerance from all possible paths, then
    // choose the first earlier one in flow order. Explicit items can move
    // up in their own span but cannot switch tracks.
    pub fn Pack(
        &mut self,
        ends: &mut [LayoutUnit],
        placement: &Placement,
        reverse: bool,
        tolerance: LayoutUnit,
        mut nested: Option<&mut NestedLanes>,
    ) -> Option<(GridSpan, LayoutUnit, LaneEntry)> {
        if self.lines.is_empty() || !self.has_gaps {
            return None;
        }
        let Placement {
            span,
            auto,
            start: initial,
            size,
            index,
        } = *placement;
        let width = span.SpanSize() as usize;
        let first = span.StartLine() as usize;
        let used = self.UsedSize(first, width);
        let last = self.tracks.len() - width;
        let mut minimum = LayoutUnit::Max();
        let mut earlier = Vec::new();
        for i in 0..=if auto { last } else { 0 } {
            let line = if !auto {
                first
            } else if reverse {
                last - i
            } else {
                i
            };
            if self.UsedSize(line, width) != used {
                continue;
            }
            let range = line..line + width;
            let Some(start) = Self::Intersect(&self.tracks[range.clone()], &ends[range], size)
            else {
                continue;
            };
            minimum = minimum.min(start);
            if start < initial
                || (start == initial && if reverse { line > first } else { line < first })
            {
                earlier.push((line, start));
            }
        }
        let limit = minimum + tolerance;
        let (line, start) = earlier.into_iter().find(|&(_, start)| start <= limit)?;
        // grid_lanes_running_positions.cc:572-617, grid_lane_data.cc:58-75.
        // At an exact boundary a zero contribution can fit in the last
        // bounded opening and the tail. Use the opening we actually filled.
        let entry = self.tracks[line].Fill(&mut ends[line], start, size, index);
        for i in line + 1..line + width {
            let other = self.tracks[i].Fill(&mut ends[i], start, size, index);
            if matches!((&entry, other), (LaneEntry::Direct, LaneEntry::Nested)) {
                if let Some(lanes) = &mut nested {
                    lanes.Record(index, i as u32);
                }
            }
        }
        Some((
            GridSpan::TranslatedDefiniteGridSpan(line as u32, (line + width) as u32),
            start,
            entry,
        ))
    }

    // Lines 238-319. An item can use space only if it is immediately
    // above an opening in every track it spans. The last track opening
    // ends at the container edge, so return its trailing gap to the item.
    pub fn AlignmentCandidates(
        &self,
        ends: &[LayoutUnit],
        items: &GridItems,
        tracks: &GridLayoutTrackCollection,
        extent: LayoutUnit,
        gap: LayoutUnit,
    ) -> Vec<(u32, LayoutUnit)> {
        let mut available = vec![(0u32, LayoutUnit::Max()); items.Size() as usize];
        let mut order = Vec::new();
        let mut add = |index: u32, size: LayoutUnit| {
            let (count, minimum) = &mut available[index as usize];
            if *count == 0 {
                order.push(index);
            }
            *count += 1;
            *minimum = (*minimum).min(size);
        };
        for (track, &tail) in self.tracks.iter().zip(ends) {
            for opening in &track.gaps {
                if let Some(index) = opening.above {
                    add(index, opening.end - opening.start);
                }
            }
            if let Some(index) = track.above_tail {
                add(index, extent - (tail - gap));
            }
        }
        order
            .into_iter()
            .filter_map(|index| {
                let (count, size) = available[index as usize];
                (size > LayoutUnit::new()
                    && count == items.AtConst(index).SpanSize(tracks.Direction()))
                .then_some((index, size))
            })
            .collect()
    }
}
