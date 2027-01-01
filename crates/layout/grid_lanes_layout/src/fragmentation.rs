//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:225-256,
//! 310-377,423-436,832-1006 and grid_lanes_break_token_data.h:11-42.
use crate::{
    algorithm::{Base, BuildSpace},
    positioned::{FinishPlacement, GridLanesLayoutData},
    sizing::SizedTracks,
};
use foundation::{
    kIndefiniteSize, DowncastFrom, LayoutUnit, MakeGarbageCollected, Member, To, Traceable, Visitor,
};
use grid_tracks::items::{GridItemDataCalculateAvailableSizeProvider, GridItems};
use layout_base::{
    block_break_token::BlockBreakToken,
    break_token_algorithm_data::{BreakTokenAlgorithmData, BreakTokenAlgorithmDataType},
    internal::{
        block_node::BlockNode,
        constraint_space::LayoutResultCacheSlot,
        fragmentation_utils::{FinishFragmentation, IsBreakInside},
        length_utils::{ClampIntrinsicBlockSize, ComputeBlockSizeForFragment},
    },
    layout_result::{EStatus, LayoutResult},
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{logical_offset::LogicalOffset, logical_size::LogicalSize};
use layout_style::style::grid_enums::GridTrackSizingDirection::{kForColumns, kForRows};
use std::{
    ops::Range,
    ptr::{null, null_mut},
};

// One immutable placement for the entire fragmented container. The token
// keeps no measured results or pointers into a previous fragment builder.
struct Placement {
    geometry: Member<GridLanesLayoutData>,
    items: GridItems,
    offsets: Vec<LogicalOffset>,
    lanes: Vec<Vec<u32>>,
    intrinsic: LayoutUnit,
}

impl Traceable for Placement {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.geometry);
        self.items.Trace(visitor);
    }
}

impl Placement {
    fn ColumnSpan(&self, index: u32) -> Range<usize> {
        let span = self.items.AtConst(index).Span(kForColumns);
        span.StartLine() as usize..span.EndLine() as usize
    }

    // Chromium 156.0.8078.79 grid_lanes_item_iterator.cc:136-174,200-283.
    // Each lane has the same relative order for shared items. If a spanner
    // isn't at the front of every lane yet, visit an earlier sibling first.
    // The cursors advance together so each spanner is laid out only once.
    fn PlaceColumns(
        &self,
        next: &mut [usize],
        blocked: &mut [bool],
        mut place: impl FnMut(u32) -> bool,
    ) {
        for start in 0..self.lanes.len() {
            let mut lane = start;
            while !blocked[lane] && next[lane] < self.lanes[lane].len() {
                let index = self.lanes[lane][next[lane]];
                let span = self.ColumnSpan(index);
                if blocked[span.clone()].contains(&true) {
                    blocked[lane] = true;
                    break;
                }
                if let Some(earlier) = span.clone().find(|&i| self.lanes[i][next[i]] != index) {
                    lane = earlier;
                    continue;
                }
                for i in span.clone() {
                    next[i] += 1;
                }
                if place(index) {
                    blocked[span].fill(true);
                }
                lane = start;
            }
        }
    }

    fn PlaceRows(
        &self,
        next: &mut [usize],
        blocked: &mut [bool],
        adjustment: LayoutUnit,
        space_left: LayoutUnit,
        mut place: impl FnMut(u32) -> bool,
    ) {
        let data = unsafe { &*self.geometry.Get() };
        let tracks = &data.tracks;
        // Chromium 156 grid_lanes_layout_algorithm.cc:1000-1032,1102-1127.
        // Row siblings fragment in parallel. Rows beyond this fragment
        // wait when a previous row already has a continuation.
        let mut unfinished = false;
        for (i, lane) in self.lanes.iter().enumerate() {
            if let Some(&first) = lane.get(next[i]) {
                let item = self.items.AtConst(first);
                let set = item.SetIndices(tracks.Direction()).begin;
                let start = tracks.GetSetOffset(set) - adjustment;
                if unfinished && space_left != kIndefiniteSize && start >= space_left {
                    break;
                }
                for &index in &lane[next[i]..] {
                    blocked[i] |= place(index);
                }
                next[i] = lane.len();
            }
            if !lane.is_empty() {
                unfinished = blocked[i];
            }
        }
    }

    // Chromium 156 grid_lanes_item_iterator.cc:61-116,136-176,261-289.
    // A completed lane has no more starts. An unfinished lane without its
    // own continuation is visited again from its first direct start, past
    // any spanner already handled jointly with a neighboring lane.
    fn PrepareContinuation(&self, next: &mut [usize], pending: &[u32], resuming: &mut [bool]) {
        resuming.fill(false);
        for &index in pending {
            resuming[self.ColumnSpan(index)].fill(true);
        }
        for (i, lane) in self.lanes.iter().enumerate() {
            if resuming[i] || next[i] == 0 || next[i] == lane.len() {
                continue;
            }
            if lane[next[i]..]
                .iter()
                .any(|&index| self.ColumnSpan(index).start == i)
            {
                while next[i] > 0 && self.ColumnSpan(lane[next[i] - 1]).len() == 1 {
                    next[i] -= 1;
                }
            }
        }
    }
}

// grid_lanes_item_iterator.cc:13-165. Retain the next unstarted item per
// lane. A retry copies only this progress, keeping its input token intact.
#[repr(C)]
struct GridLanesBreakTokenData {
    base: BreakTokenAlgorithmData,
    placement: Member<Placement>,
    next: Vec<usize>,
    pending: Vec<u32>,
}

const _: () = assert!(std::mem::offset_of!(GridLanesBreakTokenData, base) == 0);

impl DowncastFrom<BreakTokenAlgorithmData> for GridLanesBreakTokenData {
    fn AllowFrom(data: &BreakTokenAlgorithmData) -> bool {
        data.IsGridLanesType()
    }
}

impl Traceable for GridLanesBreakTokenData {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.placement);
    }
}

// grid_lane_data.cc:36-73. Packed items inside an earlier opening belong
// to the item below it, not to the sequence of direct starts. The Blink
// iterator does not yet visit this nested sequence during fragmentation
// (grid_lanes_item_iterator.cc:136-146 in Chromium 156).
pub(super) struct Collection {
    pub offsets: Vec<LogicalOffset>,
    lanes: Vec<Vec<u32>>,
}

impl Collection {
    pub fn new(size: usize, count: u32) -> Self {
        Self {
            offsets: Vec::with_capacity(size),
            lanes: vec![Vec::new(); count as usize],
        }
    }

    pub fn Record(
        &mut self,
        item: &grid_tracks::items::GridItemData,
        columns: bool,
        nested: bool,
        offset: LogicalOffset,
    ) {
        let index = self.offsets.len() as u32;
        self.offsets.push(offset);
        if nested {
            return;
        }
        let span = item.Span(if columns { kForColumns } else { kForRows });
        let end = if columns {
            span.EndLine()
        } else {
            span.StartLine() + 1
        };
        for lane in &mut self.lanes[span.StartLine() as usize..end as usize] {
            lane.push(index);
        }
    }
}

pub(super) fn Start(
    base: &mut Base,
    sized: SizedTracks,
    items: GridItems,
    collection: Collection,
    intrinsic: LayoutUnit,
    positioned: Vec<BlockNode>,
) -> *const LayoutResult {
    let Collection { offsets, mut lanes } = collection;
    if sized.tracks.Direction() == kForColumns && base.Style().IsReverseGridLanesFillDirection() {
        for lane in &mut lanes {
            lane.reverse();
        }
    }
    let next = vec![0; lanes.len()];
    let placement = MakeGarbageCollected(Placement {
        geometry: Member::from_ptr(GridLanesLayoutData::new(sized)),
        items,
        offsets,
        lanes,
        intrinsic,
    });
    LayoutFragment(base, placement, next, &[], positioned)
}

pub(super) fn Resume(base: &mut Base) -> *const LayoutResult {
    let token = unsafe { &*base.GetBreakToken() };
    let data = unsafe { &*To::<GridLanesBreakTokenData>(token.TokenData()) };
    LayoutFragment(
        base,
        data.placement.Get(),
        data.next.clone(),
        &data.pending,
        Vec::new(),
    )
}

fn LayoutFragment(
    base: &mut Base,
    placement: *mut Placement,
    mut next: Vec<usize>,
    previous: &[u32],
    positioned: Vec<BlockNode>,
) -> *const LayoutResult {
    let plan = unsafe { &*placement };
    let data = unsafe { &*plan.geometry.Get() };
    let parent = unsafe { base.GetBreakToken().as_ref() };
    let consumed = parent.map_or(LayoutUnit::default(), BlockBreakToken::ConsumedBlockSize);
    let edges = *base.BorderScrollbarPadding();
    let columns = data.tracks.Direction() == kForColumns;
    let space_left = base.FragmentainerSpaceLeftForChildren();
    let adjustment = if IsBreakInside(base.GetBreakToken()) {
        consumed - edges.block_start
    } else {
        LayoutUnit::default()
    };
    let mut intrinsic = edges.block_start;
    let mut pending = Vec::new();
    let mut blocked = vec![false; plan.lanes.len()];

    // Lines 890-985. Resume interrupted items before starting new siblings.
    // Chromium 156 grid_lanes_layout_algorithm.cc:566-589,928-947,1055-1065
    // propagates a break across the child's entire column span.
    let mut place = |index: u32, token: *const BlockBreakToken| {
        let item = plan.items.AtConst(index);
        let mut offset = plan.offsets[index as usize];
        if IsBreakInside(token) {
            offset.block_offset = edges.block_start;
        } else {
            offset.block_offset -= adjustment;
        }
        let mut available = *base.ChildAvailableSize();
        let extent = GridItemDataCalculateAvailableSizeProvider(item, &data.tracks, null_mut());
        if columns {
            available.inline_size = extent;
        } else {
            available.block_size = extent;
        }
        let space = BuildSpace(
            base,
            item,
            available,
            LayoutResultCacheSlot::kLayout,
            LogicalSize::new(kIndefiniteSize, kIndefiniteSize),
            Some(&data.tracks),
            Some(offset.block_offset),
        );
        let result = unsafe { &*item.node.Layout(&space, token, null(), null()) };
        debug_assert_eq!(result.Status(), EStatus::kSuccess);
        let physical = unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment()) };
        let fragment =
            LogicalBoxFragment::new(base.GetConstraintSpace().GetWritingDirection(), physical);
        if columns {
            intrinsic = intrinsic.max(offset.block_offset + fragment.BlockSize());
        }
        base.container_builder_
            .AddResult(result, offset, None, None, null());
        if let Some(token) = unsafe { physical.GetBreakToken().as_ref() } {
            pending.push(index);
            return !token.IsAtBlockEnd();
        }
        false
    };

    if let Some(parent) = parent {
        let mut interrupted = previous.iter();
        for child in parent.ChildBreakTokens() {
            let child = To::<BlockBreakToken>(child.Get());
            let node = unsafe { &*child }.InputNode();
            if node.IsOutOfFlowPositioned() {
                continue;
            }
            let index = *interrupted.next().expect("missing Grid Lanes item");
            let item = plan.items.AtConst(index);
            assert!(item.node == node);
            if place(index, child) {
                if columns {
                    blocked[plan.ColumnSpan(index)].fill(true);
                } else {
                    blocked[item.Span(data.tracks.Direction()).StartLine() as usize] = true;
                }
            }
        }
    }
    if columns {
        plan.PlaceColumns(&mut next, &mut blocked, |index| place(index, null()));
    } else {
        plan.PlaceRows(&mut next, &mut blocked, adjustment, space_left, |index| {
            place(index, null())
        });
        intrinsic = intrinsic.max(plan.intrinsic - edges.block_end - adjustment);
        if space_left != kIndefiniteSize {
            intrinsic = intrinsic.min(space_left);
        }
    }
    if columns && !pending.is_empty() {
        plan.PrepareContinuation(&mut next, &pending, &mut blocked);
    }

    if !base.container_builder_.HasInflowChildBreakInside() {
        base.container_builder_.SetHasSeenAllChildren();
    }
    if plan.items.Size() == 0 && base.Node().HasLineIfEmpty() {
        intrinsic = (plan.intrinsic - edges.block_end - consumed).ClampNegativeToZero();
    }
    intrinsic = ClampIntrinsicBlockSize(
        base.GetConstraintSpace(),
        base.Node(),
        base.GetBreakToken(),
        &edges,
        intrinsic + edges.block_end,
        None,
    );
    // Chromium 156 grid_lanes_layout_algorithm.cc:335-341. The fragment's
    // intrinsic size may end at a child break before the end of the grid.
    let block = ComputeBlockSizeForFragment(
        base.GetConstraintSpace(),
        base.Node(),
        base.BorderPadding(),
        plan.intrinsic,
        base.container_builder_.InlineSize(),
        kIndefiniteSize,
    );
    let builder = &mut base.container_builder_;
    builder.SetFragmentsTotalBlockSize(block);
    builder.SetIntrinsicBlockSize(intrinsic);
    FinishFragmentation(builder);
    FinishPlacement(base, plan.geometry.Get(), block, positioned);
    let builder = &mut base.container_builder_;
    let snapshot = GridLanesBreakTokenData {
        base: BreakTokenAlgorithmData::new(BreakTokenAlgorithmDataType::kGridLanesData),
        placement: Member::from_ptr(placement),
        next,
        pending,
    };
    builder.SetBreakTokenData(MakeGarbageCollected(snapshot).cast());
    builder.HandleOofsAndSpecialDescendants();
    builder.ToBoxFragment()
}
