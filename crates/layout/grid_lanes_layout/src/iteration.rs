//! Item order within a fragmented Grid Lanes container. See Chromium
//! 156.0.8078.79, core/layout/grid_lanes/grid_lanes_item_iterator.cc:13-290.
use crate::lane_data::{LaneItems, NestedLanes};
use foundation::{kIndefiniteSize, LayoutUnit};
use grid_tracks::{items::GridItems, lanes::LaneTracks};
use std::cmp::Ordering;
use std::ops::Range;

// Spans index groups of tracks. The items retain their physical spans.
pub(super) struct LaneOrder {
    spans: Vec<Range<u32>>,
    lanes: LaneItems,
    reverse: bool,
    nested: NestedLanes,
}

impl LaneOrder {
    pub fn new(mut spans: Vec<Range<u32>>, reverse: bool, mut nested: NestedLanes) -> Self {
        let lanes = LaneItems::new(&mut spans, reverse, None, &mut nested);
        Self {
            spans,
            lanes,
            reverse,
            nested,
        }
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

    // Group slices follow the same fill order. A completed group's
    // cursor can already be past a spanner revisited by another group.
    fn CompareHead(&self, lane: usize, index: u32) -> Ordering {
        let Some(&head) = self.Remaining(lane).first() else {
            return Ordering::Greater;
        };
        if self.order.reverse {
            index.cmp(&head)
        } else {
            head.cmp(&index)
        }
    }

    // Lines 136-174,200-283. A spanner waits for earlier items on every
    // occupied track. Only the starting lane can cause it to be laid out.
    pub fn PlaceColumns(&mut self, mut place: impl FnMut(u32) -> bool) {
        for start in 0..self.order.len() {
            let mut lane = start;
            'visit: while !self.blocked[lane] {
                let Some(&index) = self.Remaining(lane).first() else {
                    break;
                };
                let span = self.order.Span(index);
                if span.start != lane && self.CompareHead(span.start, index) == Ordering::Greater {
                    // A wrapper left in an unfinished column has no start
                    // of its own. Its owner already completed this item.
                    self.next[lane] += 1;
                    lane = start;
                    continue;
                }
                if self.blocked[span.clone()].contains(&true) {
                    self.blocked[lane] = true;
                    break;
                }
                // grid_lane_data.cc:58-75, grid_lanes_item_iterator.cc:136-181.
                // Only a direct wrapper stops the walk at a pending spanner.
                // A nested wrapper leaves the rest of this lane to visit.
                for i in span.clone() {
                    let nested = self.order.nested.Contains(index, i);
                    while nested || self.CompareHead(i, index) == Ordering::Less {
                        let Some(&other) = self.Remaining(i).first() else {
                            break;
                        };
                        let owner = self.order.Span(other).start;
                        if owner == i {
                            lane = i;
                            continue 'visit;
                        }
                        if self.blocked[owner]
                            && self.CompareHead(owner, other) != Ordering::Greater
                        {
                            self.blocked[i] = true;
                            lane = start;
                            continue 'visit;
                        }
                        self.next[i] += 1;
                    }
                }
                for i in span {
                    if self.Remaining(i).first() == Some(&index) {
                        self.next[i] += 1;
                    }
                }
                if place(index) {
                    self.Block(index);
                }
                lane = start;
            }
        }
    }

    // grid_lanes_layout_algorithm.cc:914-926,1076-1090 and
    // grid_lanes_item_iterator.cc:61-116. Child tokens advance the
    // occupied lanes, including wrappers. A lane with unstarted children
    // and no token of its own restarts at its incoming cursor.
    pub fn Finish(mut self, pending: &[u32]) -> Vec<u32> {
        if !pending.is_empty() {
            self.blocked.fill(false);
            for &index in pending {
                self.Block(index);
            }
            for i in 0..self.order.len() {
                let start = self.resumed.get(i).copied().unwrap_or(0);
                if !self.blocked[i]
                    && self.next[i] > start
                    && self
                        .Remaining(i)
                        .iter()
                        .any(|&index| self.order.Span(index).start == i)
                {
                    self.next[i] = start;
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
