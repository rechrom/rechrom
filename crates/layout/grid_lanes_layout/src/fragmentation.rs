//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:225-256,
//! 310-377,423-436,832-1006 and grid_lanes_break_token_data.h:11-42.
use crate::{
    algorithm::Base, geometry::GridLanesGeometry, iteration::LaneOrder, sizing::SizedTracks,
};
use foundation::{
    kIndefiniteSize, DowncastFrom, LayoutUnit, MakeGarbageCollected, Member, To, Traceable, Visitor,
};
use grid_tracks::items::{GridItemData, GridItems};
use layout_base::{
    block_break_token::BlockBreakToken,
    break_token_algorithm_data::{BreakTokenAlgorithmData, BreakTokenAlgorithmDataType},
    internal::{
        block_node::BlockNode,
        fragmentation_utils::{FinishFragmentation, IsBreakInside},
        length_utils::{ClampIntrinsicBlockSize, ComputeBlockSizeForFragment},
    },
    layout_result::{EStatus, LayoutResult},
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, kForColumns};
use std::{ops::Range, ptr::null};

// One immutable placement for the entire fragmented container. The token
// keeps no measured results or pointers into a previous fragment builder.
struct Placement {
    geometry: GridLanesGeometry,
    items: GridItems,
    offsets: Vec<LogicalOffset>,
    lanes: LaneOrder,
    intrinsic: LayoutUnit,
}

impl Traceable for Placement {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.geometry);
        self.items.Trace(visitor);
    }
}

// grid_lanes_item_iterator.cc:13-165. Retain one next-item cursor per
// occupied group. A retry copies progress and shares the same placement.
#[repr(C)]
pub(super) struct GridLanesBreakTokenData {
    base: BreakTokenAlgorithmData,
    placement: Member<Placement>,
    next: Vec<u32>,
    pending: Vec<u32>,
    // Chromium 156 grid_lanes_break_token_data.h:14-43. Static positions
    // beyond this fragment belong to a later attempt in the sequence.
    positioned: Vec<BlockNode>,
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
        visitor.Trace(&self.positioned);
    }
}

// grid_lane_data.cc:36-73. Packed items inside an earlier opening belong
// to the item below it, not to the sequence of direct starts. The Blink
// iterator does not yet visit this nested sequence during fragmentation
// (grid_lanes_item_iterator.cc:136-146 in Chromium 156).
pub(super) struct FragmentPlacement {
    pub offsets: Vec<LogicalOffset>,
    spans: Vec<Range<u32>>,
    axis: GridTrackSizingDirection,
}

impl FragmentPlacement {
    pub fn new(size: usize, axis: GridTrackSizingDirection) -> Self {
        Self {
            offsets: Vec::with_capacity(size),
            spans: Vec::with_capacity(size),
            axis,
        }
    }

    pub fn Record(&mut self, item: &GridItemData, nested: bool, offset: LogicalOffset) {
        self.offsets.push(offset);
        let span = item.Span(self.axis);
        self.spans.push(if nested {
            // Keep the placement index for alignment without a direct start.
            0..0
        } else if self.axis == kForColumns {
            span.StartLine()..span.EndLine()
        } else {
            span.StartLine()..span.StartLine() + 1
        });
    }

    pub fn Layout(
        self,
        base: &mut Base,
        sized: SizedTracks,
        items: GridItems,
        intrinsic: LayoutUnit,
        stacking_size: LayoutUnit,
        positioned: Vec<BlockNode>,
    ) -> *const LayoutResult {
        debug_assert_eq!(self.axis, sized.tracks.Direction());
        debug_assert_eq!(self.spans.len(), items.DirectItems().len());
        let reverse = self.axis == kForColumns && base.Style().IsReverseGridLanesFillDirection();
        let lanes = LaneOrder::new(self.spans, reverse);
        let next = vec![0; lanes.len()];
        let placement = MakeGarbageCollected(Placement {
            geometry: GridLanesGeometry::new(sized),
            items,
            offsets: self.offsets,
            lanes,
            intrinsic,
        });
        LayoutFragment(base, placement, stacking_size, next, &[], positioned)
    }
}

impl GridLanesBreakTokenData {
    pub fn FromToken(token: &BlockBreakToken) -> &Self {
        unsafe { &*To::<Self>(token.TokenData()) }
    }

    pub fn Resume(&self, base: &mut Base) -> *const LayoutResult {
        LayoutFragment(
            base,
            self.placement.Get(),
            // Lines 245-256,714-725. Only initial placement measures
            // the stacking axis. A resumed pass starts with zero extent.
            LayoutUnit::default(),
            self.next.clone(),
            &self.pending,
            self.positioned.clone(),
        )
    }
}

fn LayoutFragment(
    base: &mut Base,
    placement: *mut Placement,
    stacking_size: LayoutUnit,
    next: Vec<u32>,
    previous: &[u32],
    mut positioned: Vec<BlockNode>,
) -> *const LayoutResult {
    let plan = unsafe { &*placement };
    let tracks = plan.geometry.Tracks();
    let parent = unsafe { base.GetBreakToken().as_ref() };
    let consumed = parent.map_or(LayoutUnit::default(), BlockBreakToken::ConsumedBlockSize);
    let edges = *base.BorderScrollbarPadding();
    let columns = tracks.Direction() == kForColumns;
    let space_left = base.FragmentainerSpaceLeftForChildren();
    let adjustment = if IsBreakInside(base.GetBreakToken()) {
        consumed - edges.block_start
    } else {
        LayoutUnit::default()
    };
    let mut intrinsic = edges.block_start;
    let mut pending = Vec::new();
    let mut cursor = plan.lanes.Walk(next);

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
        let space = crate::space::ForFragment(base, item, tracks, offset.block_offset);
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
                cursor.Block(index);
            }
        }
        debug_assert!(interrupted.next().is_none());
    }
    if columns {
        cursor.PlaceColumns(|index| place(index, null()));
    } else {
        cursor.PlaceRows(&plan.items, tracks, adjustment, space_left, |index| {
            place(index, null())
        });
        intrinsic = intrinsic.max(plan.intrinsic - edges.block_end - adjustment);
        if space_left != kIndefiniteSize {
            intrinsic = intrinsic.min(space_left);
        }
    }
    let next = cursor.Finish(&plan.items, columns, &pending);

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
    plan.geometry
        .SetFragmentGeometry(base, block, intrinsic, stacking_size);
    FinishFragmentation(&mut base.container_builder_);
    plan.geometry.FinishPlacement(base, block, &mut positioned);
    let builder = &mut base.container_builder_;
    let snapshot = GridLanesBreakTokenData {
        base: BreakTokenAlgorithmData::new(BreakTokenAlgorithmDataType::kGridLanesData),
        placement: Member::from_ptr(placement),
        next,
        pending,
        positioned,
    };
    builder.SetBreakTokenData(MakeGarbageCollected(snapshot).cast());
    builder.HandleOofsAndSpecialDescendants();
    builder.ToBoxFragment()
}
