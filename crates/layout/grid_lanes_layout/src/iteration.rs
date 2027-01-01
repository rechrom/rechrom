//! Item order within a fragmented Grid Lanes container. See Chromium
//! 156.0.8078.79, core/layout/grid_lanes/grid_lanes_item_iterator.cc:13-290.
use foundation::{kIndefiniteSize, LayoutUnit};
use grid_tracks::{items::GridItems, lanes::LaneTracks};
use layout_style::style::grid_enums::GridTrackSizingDirection::kForColumns;
use std::ops::Range;

// Between two consecutive item boundaries every occupied track has the
// same item sequence. Store that sequence once. Spans below index groups
// of tracks, never physical grid lines. The items retain their real spans.
pub(super) struct LaneOrder {
    spans: Vec<Range<u32>>,
    ends: Vec<usize>,
    items: Vec<u32>,
}

impl LaneOrder {
    pub fn new(mut spans: Vec<Range<u32>>, reverse: bool) -> Self {
        enum Edge {
            Start(usize),
            End(usize),
        }
        let mut edges = Vec::with_capacity(2 * spans.len());
        for (index, span) in spans.iter().enumerate() {
            if !span.is_empty() {
                edges.push((span.start, Edge::Start(index)));
                edges.push((span.end, Edge::End(index)));
            }
        }
        edges.sort_unstable_by_key(|&(line, _)| line);

        // Count memberships while mapping physical boundaries to group
        // indices. Closing and opening at the same line share one index.
        let mut ends = Vec::new();
        let mut previous = 0;
        let mut active = 0usize;
        let mut count = 0usize;
        for (line, edge) in edges {
            if line != previous && active != 0 {
                ends.push(count);
                count += active;
            }
            previous = line;
            let group = ends.len() as u32;
            match edge {
                Edge::Start(index) => {
                    spans[index].start = group;
                    active += 1;
                }
                Edge::End(index) => {
                    spans[index].end = group;
                    active -= 1;
                }
            }
        }
        debug_assert_eq!(active, 0);

        // Each write advances a group's start until it becomes its end.
        // Filling in placement order keeps shared items ordered identically
        // in every group, including when the fill direction is reversed.
        let mut items = vec![0; count];
        for i in 0..spans.len() {
            let index = if reverse { spans.len() - i - 1 } else { i };
            let span = &spans[index];
            for end in &mut ends[span.start as usize..span.end as usize] {
                items[*end] = index as u32;
                *end += 1;
            }
        }
        debug_assert_eq!(ends.last().copied().unwrap_or(0), count);
        Self { spans, ends, items }
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    fn Span(&self, index: u32) -> Range<usize> {
        let span = &self.spans[index as usize];
        span.start as usize..span.end as usize
    }

    fn Items(&self, lane: usize) -> &[u32] {
        let start = if lane == 0 { 0 } else { self.ends[lane - 1] };
        &self.items[start..self.ends[lane]]
    }

    pub fn Walk(&self, next: Vec<u32>) -> LaneCursor<'_> {
        debug_assert_eq!(next.len(), self.len());
        LaneCursor {
            order: self,
            next,
            blocked: vec![false; self.len()],
        }
    }
}

// One attempt owns its cursors. A blocked group cannot start another item
// in this fragment. That decision expires when the attempt ends.
pub(super) struct LaneCursor<'a> {
    order: &'a LaneOrder,
    next: Vec<u32>,
    blocked: Vec<bool>,
}

impl LaneCursor<'_> {
    pub fn Block(&mut self, index: u32) {
        self.blocked[self.order.Span(index)].fill(true);
    }

    fn Remaining(&self, lane: usize) -> &[u32] {
        &self.order.Items(lane)[self.next[lane] as usize..]
    }

    // Lines 136-174,200-283. A spanner waits for earlier items on every
    // occupied track. Advance the entire span together before placing it.
    pub fn PlaceColumns(&mut self, mut place: impl FnMut(u32) -> bool) {
        for start in 0..self.order.len() {
            let mut lane = start;
            while !self.blocked[lane] {
                let Some(&index) = self.Remaining(lane).first() else {
                    break;
                };
                let span = self.order.Span(index);
                if self.blocked[span.clone()].contains(&true) {
                    self.blocked[lane] = true;
                    break;
                }
                if let Some(earlier) = span.clone().find(|&i| self.Remaining(i)[0] != index) {
                    lane = earlier;
                    continue;
                }
                for next in &mut self.next[span] {
                    *next += 1;
                }
                if place(index) {
                    self.Block(index);
                }
                lane = start;
            }
        }
    }

    // grid_lanes_layout_algorithm.cc:1000-1032,1102-1127. Row siblings
    // fragment in parallel. Only the starting row owns a spanning item.
    pub fn PlaceRows(
        &mut self,
        items: &GridItems,
        tracks: &LaneTracks,
        adjustment: LayoutUnit,
        space_left: LayoutUnit,
        mut place: impl FnMut(u32) -> bool,
    ) {
        let mut unfinished = false;
        for i in 0..self.order.len() {
            let lane = self.order.Items(i);
            let remaining = &lane[self.next[i] as usize..];
            if let Some(&first) = remaining.first() {
                let set = items.AtConst(first).SetIndices(tracks.Direction()).begin;
                let start = tracks.GetSetOffset(set) - adjustment;
                if unfinished && space_left != kIndefiniteSize && start >= space_left {
                    break;
                }
                for &index in remaining {
                    self.blocked[i] |= place(index);
                }
                self.next[i] = lane.len() as u32;
            }
            unfinished = self.blocked[i];
        }
    }

    // Lines 61-116,136-176,261-289. An unfinished column without its own
    // continuation is revisited after the last shared item. A spanner
    // covering just one group can still cover several physical tracks.
    pub fn Finish(mut self, items: &GridItems, columns: bool, pending: &[u32]) -> Vec<u32> {
        if columns && !pending.is_empty() {
            self.blocked.fill(false);
            for &index in pending {
                self.Block(index);
            }
            for i in 0..self.order.len() {
                if self.blocked[i] || self.next[i] == 0 {
                    continue;
                }
                if self
                    .Remaining(i)
                    .iter()
                    .any(|&index| self.order.Span(index).start == i)
                {
                    let lane = self.order.Items(i);
                    let next = &mut self.next[i];
                    while *next > 0 {
                        let index = lane[*next as usize - 1];
                        if items.AtConst(index).SpanSize(kForColumns) != 1 {
                            break;
                        }
                        *next -= 1;
                    }
                }
            }
        }
        self.next
    }
}
