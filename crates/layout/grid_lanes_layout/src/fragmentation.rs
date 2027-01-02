//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:225-256,
//! 310-377,423-436,832-1006 and grid_lanes_break_token_data.h:11-42.
use crate::{
    algorithm::GridLanesLayoutAlgorithm,
    geometry::GridLanesGeometry,
    iteration::LaneOrder,
    lane_data::{LaneEntry, NestedLanes},
    sizing::SizedTracks,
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
        length_utils::ClampIntrinsicBlockSize,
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

// grid_lanes_item_iterator.cc:60-116. Columns may advance independently.
// Rows start as a unit, so a single index identifies the unstarted suffix.
enum LaneProgress {
    Columns(Vec<u32>),
    Rows(u32),
}

// A retry copies only progress and shares the immutable placement.
#[repr(C)]
pub(super) struct GridLanesBreakTokenData {
    base: BreakTokenAlgorithmData,
    placement: Member<Placement>,
    next: LaneProgress,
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
    pub nested: NestedLanes,
    axis: GridTrackSizingDirection,
}

impl FragmentPlacement {
    pub fn new(size: usize, axis: GridTrackSizingDirection) -> Self {
        Self {
            offsets: Vec::with_capacity(size),
            spans: Vec::with_capacity(size),
            nested: NestedLanes::default(),
            axis,
        }
    }

    pub fn Record(&mut self, item: &GridItemData, entry: LaneEntry, offset: LogicalOffset) {
        self.offsets.push(offset);
        let span = item.Span(self.axis);
        self.spans.push(match entry {
            // Keep the placement index for alignment without a direct start.
            LaneEntry::Nested => 0..0,
            LaneEntry::Direct if self.axis == kForColumns => span.StartLine()..span.EndLine(),
            LaneEntry::Direct => span.StartLine()..span.StartLine() + 1,
        });
    }

    pub fn Layout(
        self,
        algorithm: &mut GridLanesLayoutAlgorithm,
        sized: SizedTracks,
        items: GridItems,
        intrinsic: LayoutUnit,
        stacking_size: LayoutUnit,
        positioned: Vec<BlockNode>,
    ) -> *const LayoutResult {
        debug_assert_eq!(self.axis, sized.tracks.Direction());
        debug_assert_eq!(self.spans.len(), items.DirectItems().len());
        let reverse =
            self.axis == kForColumns && algorithm.base.Style().IsReverseGridLanesFillDirection();
        let lanes = LaneOrder::new(self.spans, reverse, self.nested);
        let next = if self.axis == kForColumns {
            LaneProgress::Columns(Vec::new())
        } else {
            LaneProgress::Rows(0)
        };
        let placement = MakeGarbageCollected(Placement {
            geometry: GridLanesGeometry::new(sized),
            items,
            offsets: self.offsets,
            lanes,
            intrinsic,
        });
        LayoutFragment(algorithm, placement, stacking_size, &next, &[], positioned)
    }
}

impl GridLanesBreakTokenData {
    pub fn FromToken(token: &BlockBreakToken) -> &Self {
        unsafe { &*To::<Self>(token.TokenData()) }
    }

    pub fn Resume(&self, algorithm: &mut GridLanesLayoutAlgorithm) -> *const LayoutResult {
        LayoutFragment(
            algorithm,
            self.placement.Get(),
            // Lines 245-256,714-725. Only initial placement measures
            // the stacking axis. A resumed pass starts with zero extent.
            LayoutUnit::default(),
            &self.next,
            &self.pending,
            self.positioned.clone(),
        )
    }
}

fn LayoutFragment(
    algorithm: &mut GridLanesLayoutAlgorithm,
    placement: *mut Placement,
    stacking_size: LayoutUnit,
    next: &LaneProgress,
    previous: &[u32],
    mut positioned: Vec<BlockNode>,
) -> *const LayoutResult {
    let base = &mut algorithm.base;
    let sizes = &algorithm.sizes;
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
        let space =
            crate::space::ForFragment(base, sizes.available, item, tracks, offset.block_offset);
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

    let mut interrupted = previous.iter();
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
            assert!(plan.items.AtConst(index).node == node);
            place(index, child).then_some(index)
        });
    let next = match next {
        LaneProgress::Columns(next) => {
            let mut cursor = plan.lanes.WalkColumns(next);
            continuing.for_each(|index| cursor.Block(index));
            cursor.PlaceColumns(|index| place(index, null()));
            LaneProgress::Columns(cursor.Finish(&pending))
        }
        LaneProgress::Rows(next) => {
            let mut cursor = plan.lanes.WalkRows(*next);
            continuing.for_each(|index| cursor.Block(index));
            let next = cursor.PlaceRows(&plan.items, tracks, adjustment, space_left, |index| {
                place(index, null())
            });
            intrinsic = intrinsic.max(plan.intrinsic - edges.block_end - adjustment);
            if space_left != kIndefiniteSize {
                intrinsic = intrinsic.min(space_left);
            }
            LaneProgress::Rows(next)
        }
    };
    debug_assert!(interrupted.next().is_none());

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
    let block = sizes.BlockSize(base, plan.intrinsic);
    base.container_builder_.SetFragmentsTotalBlockSize(block);
    plan.geometry
        .SetFragmentGeometry(base, intrinsic, stacking_size);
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
