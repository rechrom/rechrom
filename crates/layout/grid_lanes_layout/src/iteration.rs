//! Item order within a fragmented Grid Lanes container. See Chromium
//! 156.0.8078.79, core/layout/grid_lanes/grid_lanes_item_iterator.cc:13-290.
use crate::lane_data::LaneItems;
use foundation::{kIndefiniteSize, LayoutUnit};
use grid_tracks::{items::GridItems, lanes::LaneTracks};
use layout_style::style::grid_enums::GridTrackSizingDirection::kForColumns;
use std::ops::Range;

// Spans index groups of tracks. The items retain their physical spans.
pub(super) struct LaneOrder {
    spans: Vec<Range<u32>>,
    lanes: LaneItems,
}

impl LaneOrder {
    pub fn new(mut spans: Vec<Range<u32>>, reverse: bool) -> Self {
        let lanes = LaneItems::new(&mut spans, reverse, None);
        Self { spans, lanes }
    }

    pub fn len(&self) -> usize {
        self.lanes.len()
    }

    fn Span(&self, index: u32) -> Range<usize> {
        let span = &self.spans[index as usize];
        span.start as usize..span.end as usize
    }

    // grid_lanes_item_iterator.cc:86-105. Every item in a row starts in
    // the same fragment. Only the last started row can defer the first
    // unstarted row. Breaks in earlier rows still resume independently.
    pub fn WalkRows(&self, next: u32) -> RowCursor<'_> {
        debug_assert!(next as usize <= self.len());
        RowCursor {
            order: self,
            next,
            unfinished: false,
        }
    }

    pub fn WalkColumns<'a>(&'a self, resumed: &'a [u32]) -> ColumnCursor<'a> {
        debug_assert!(resumed.is_empty() || resumed.len() == self.len());
        ColumnCursor {
            order: self,
            resumed,
            next: if resumed.is_empty() {
                vec![0; self.len()]
            } else {
                resumed.to_vec()
            },
            blocked: vec![false; self.len()],
        }
    }
}

// One attempt owns its cursors. A blocked group cannot start another item
// in this fragment. That decision expires when the attempt ends.
pub(super) struct ColumnCursor<'a> {
    order: &'a LaneOrder,
    resumed: &'a [u32],
    next: Vec<u32>,
    blocked: Vec<bool>,
}

impl ColumnCursor<'_> {
    pub fn Block(&mut self, index: u32) {
        self.blocked[self.order.Span(index)].fill(true);
    }

    fn Remaining(&self, lane: usize) -> &[u32] {
        &self.order.lanes.Items(lane)[self.next[lane] as usize..]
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

    // Lines 61-116,136-176,261-289. An unfinished column without its own
    // continuation is revisited after the last shared item. A spanner
    // covering just one group can still cover several physical tracks.
    pub fn Finish(mut self, items: &GridItems, pending: &[u32]) -> Vec<u32> {
        if !pending.is_empty() {
            self.blocked.fill(false);
            for &index in pending {
                self.Block(index);
            }
            for i in 0..self.order.len() {
                // grid_lanes_item_iterator.cc:55-94. A resumed child's
                // token advances the lane past that child. Reconsider only
                // starts from this attempt. Restarting a finished continuation
                // without its token would replace its earlier fragments.
                let start = self.resumed.get(i).copied().unwrap_or(0);
                if self.blocked[i] || self.next[i] == start {
                    continue;
                }
                if self
                    .Remaining(i)
                    .iter()
                    .any(|&index| self.order.Span(index).start == i)
                {
                    let lane = self.order.lanes.Items(i);
                    let next = &mut self.next[i];
                    while *next > start {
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

// Row progress is a prefix of the occupied rows, even when one item
// spans several tracks. Only the starting row owns that item.
pub(super) struct RowCursor<'a> {
    order: &'a LaneOrder,
    next: u32,
    unfinished: bool,
}

impl RowCursor<'_> {
    pub fn Block(&mut self, index: u32) {
        let span = &self.order.spans[index as usize];
        debug_assert!(span.end <= self.next);
        self.unfinished |= span.end == self.next;
    }

    // grid_lanes_layout_algorithm.cc:1000-1032. A continuation only
    // defers rows starting at or beyond the fragmentainer boundary.
    pub fn PlaceRows(
        mut self,
        items: &GridItems,
        tracks: &LaneTracks,
        adjustment: LayoutUnit,
        space_left: LayoutUnit,
        mut place: impl FnMut(u32) -> bool,
    ) -> u32 {
        while (self.next as usize) < self.order.len() {
            let row = self.order.lanes.Items(self.next as usize);
            if self.unfinished && space_left != kIndefiniteSize {
                let set = items.AtConst(row[0]).SetIndices(tracks.Direction()).begin;
                if tracks.GetSetOffset(set) - adjustment >= space_left {
                    break;
                }
            }
            self.unfinished = false;
            for &index in row {
                self.unfinished |= place(index);
            }
            self.next += 1;
        }
        self.next
    }
}
