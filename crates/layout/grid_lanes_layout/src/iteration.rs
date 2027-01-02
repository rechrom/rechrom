//! Item order within a fragmented Grid Lanes container. See Chromium
//! 156.0.8078.79, core/layout/grid_lanes/grid_lanes_item_iterator.cc:13-290.
use crate::lane_data::{LaneItems, NestedLanes};
use foundation::{kIndefiniteSize, LayoutUnit, To};
use grid_tracks::{items::GridItems, lanes::LaneTracks};
use layout_base::block_break_token::BlockBreakToken;
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, kForColumns};
use std::cmp::Ordering;
use std::ops::Range;
use std::ptr::null;

// A break token keeps the child indices in builder order and the first
// unstarted position together. Neither changes when an attempt is retried.
pub(super) struct LaneProgress {
    pending: Vec<u32>,
    next: NextStart,
}

enum NextStart {
    Columns(Vec<u32>),
    Rows(u32),
}

impl LaneProgress {
    pub fn Start(axis: GridTrackSizingDirection) -> Self {
        let next = if axis == kForColumns {
            NextStart::Columns(Vec::new())
        } else {
            NextStart::Rows(0)
        };
        Self {
            pending: Vec::new(),
            next,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ItemBreak {
    Complete,
    AtBlockEnd,
    Inside,
}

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

    fn len(&self) -> usize {
        self.lanes.len()
    }

    fn Span(&self, index: u32) -> Range<usize> {
        let span = &self.spans[index as usize];
        span.start as usize..span.end as usize
    }

    // grid_lanes_item_iterator.cc:60-116. Resume all in-flow children
    // before starting new siblings. An at-block-end token must resume,
    // but only an in-flow break inside the item holds back another start.
    pub fn WalkFragment(
        &self,
        previous: &LaneProgress,
        parent: Option<&BlockBreakToken>,
        items: &GridItems,
        tracks: &LaneTracks,
        adjustment: LayoutUnit,
        space_left: LayoutUnit,
        mut place: impl FnMut(u32, *const BlockBreakToken) -> ItemBreak,
    ) -> LaneProgress {
        let mut pending = Vec::new();
        let mut visit = |index, token| {
            let result = place(index, token);
            if result != ItemBreak::Complete {
                pending.push(index);
            }
            result
        };
        let mut interrupted = previous.pending.iter();
        let continuing = parent
            .into_iter()
            .flat_map(BlockBreakToken::ChildBreakTokens)
            .filter_map(|child| {
                let child = To::<BlockBreakToken>(child.Get());
                let node = unsafe { &*child }.InputNode();
                if node.IsOutOfFlowPositioned() {
                    return None;
                }
                let index = *interrupted.next().expect("missing Grid Lanes item");
                assert!(items.AtConst(index).node == node);
                Some((index, visit(index, child)))
            });
        let next = match &previous.next {
            NextStart::Columns(next) => {
                let mut cursor = self.WalkColumns(next);
                continuing.for_each(|(index, result)| cursor.Record(index, result));
                cursor.PlaceColumns(|index| visit(index, null()));
                if !pending.is_empty() {
                    cursor.RewindUnfinished();
                }
                NextStart::Columns(cursor.next)
            }
            NextStart::Rows(next) => {
                let mut cursor = self.WalkRows(*next);
                for (index, result) in continuing {
                    if result == ItemBreak::Inside {
                        cursor.Block(index);
                    }
                }
                NextStart::Rows(
                    cursor.PlaceRows(items, tracks, adjustment, space_left, |index| {
                        visit(index, null()) == ItemBreak::Inside
                    }),
                )
            }
        };
        debug_assert!(interrupted.next().is_none());
        LaneProgress { next, pending }
    }

    // grid_lanes_item_iterator.cc:86-105. Every item in a row starts in
    // the same fragment. Only the last started row can defer the first
    // unstarted row. Breaks in earlier rows still resume independently.
    fn WalkRows(&self, next: u32) -> RowCursor<'_> {
        debug_assert!(next as usize <= self.len());
        RowCursor {
            order: self,
            next,
            unfinished: false,
        }
    }

    fn WalkColumns<'a>(&'a self, resumed: &'a [u32]) -> ColumnCursor<'a> {
        debug_assert!(resumed.is_empty() || resumed.len() == self.len());
        ColumnCursor {
            order: self,
            resumed,
            next: if resumed.is_empty() {
                vec![0; self.len()]
            } else {
                resumed.to_vec()
            },
            state: vec![ColumnState::Open; self.len()],
        }
    }
}

// A deferred lane has no outgoing token. An at-block-end token advances
// the cursor without blocking it. Both distinctions matter at a spanner.
#[derive(Clone, Copy, PartialEq)]
enum ColumnState {
    Open,
    AtBlockEnd,
    Deferred,
    Interrupted,
}

impl ColumnState {
    fn Blocked(self) -> bool {
        matches!(self, Self::Deferred | Self::Interrupted)
    }

    fn HasToken(self) -> bool {
        matches!(self, Self::AtBlockEnd | Self::Interrupted)
    }

    fn Defer(&mut self) {
        *self = if self.HasToken() {
            Self::Interrupted
        } else {
            Self::Deferred
        };
    }
}

struct ColumnCursor<'a> {
    order: &'a LaneOrder,
    resumed: &'a [u32],
    next: Vec<u32>,
    state: Vec<ColumnState>,
}

impl ColumnCursor<'_> {
    // grid_lanes_layout_algorithm.cc:928-947,1055-1065. Record the
    // token on every wrapper once, even when the item is resuming.
    fn Record(&mut self, index: u32, result: ItemBreak) {
        if result == ItemBreak::Complete {
            return;
        }
        for state in &mut self.state[self.order.Span(index)] {
            *state = if result == ItemBreak::Inside || state.Blocked() {
                ColumnState::Interrupted
            } else {
                ColumnState::AtBlockEnd
            };
        }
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
    fn PlaceColumns(&mut self, mut place: impl FnMut(u32) -> ItemBreak) {
        for start in 0..self.order.len() {
            let mut lane = start;
            'visit: while !self.state[lane].Blocked() {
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
                if self.state[span.clone()].iter().any(|state| state.Blocked()) {
                    self.state[lane].Defer();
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
                        if self.state[owner].Blocked()
                            && self.CompareHead(owner, other) != Ordering::Greater
                        {
                            self.state[i].Defer();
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
                self.Record(index, place(index));
                lane = start;
            }
        }
    }

    // grid_lanes_layout_algorithm.cc:914-926,1076-1090 and
    // grid_lanes_item_iterator.cc:61-116. Child tokens advance the
    // occupied lanes, including wrappers. A lane with unstarted children
    // and no token of its own restarts at its incoming cursor.
    fn RewindUnfinished(&mut self) {
        for i in 0..self.order.len() {
            // Visiting an earlier sibling on another lane can stop the
            // walk before this lane reaches its own blocked spanner.
            if self.state[i].HasToken() {
                continue;
            }
            let start = self.resumed.get(i).copied().unwrap_or(0);
            if self.next[i] > start
                && self
                    .Remaining(i)
                    .iter()
                    .any(|&index| self.order.Span(index).start == i)
            {
                self.next[i] = start;
            }
        }
    }
}

// Row progress is a prefix of the occupied rows, even when one item
// spans several tracks. Only the starting row owns that item.
struct RowCursor<'a> {
    order: &'a LaneOrder,
    next: u32,
    unfinished: bool,
}

impl RowCursor<'_> {
    fn Block(&mut self, index: u32) {
        let span = &self.order.spans[index as usize];
        debug_assert!(span.end <= self.next);
        self.unfinished |= span.end == self.next;
    }

    // grid_lanes_layout_algorithm.cc:1000-1032. A continuation only
    // defers rows starting at or beyond the fragmentainer boundary.
    fn PlaceRows(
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
