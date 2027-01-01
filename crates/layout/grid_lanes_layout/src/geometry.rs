//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:341-376,423-428,
//! 1701-1776 and 3381-3426.
use crate::{algorithm::Base, sizing::SizedTracks};
use foundation::{LayoutUnit, MakeGarbageCollected, Member, Traceable, Visitor};
use grid_tracks::{items::GridItemData, lanes::LaneTracks, lines::GridLineResolver};
use layout_base::{
    algorithm_data::{ILayoutAlgorithmData, LayoutAlgorithmData, SimplifiedLayoutReuse},
    internal::{
        block_node::BlockNode, fragmentation_utils::InvolvedInBlockFragmentationForBuilder,
        layout_box::LayoutBox, length_utils::ShrinkLogicalSize,
    },
};
use layout_geometry::geometry::{
    logical_offset::LogicalOffset,
    logical_rect::LogicalRect,
    logical_size::LogicalSize,
    static_position::{BlockEdge, InlineEdge},
};
use layout_style::style::{
    computed_style::ComputedStyle, grid_enums::GridTrackSizingDirection::kForColumns,
};

// The builder and the completed result share one heap edge. Retain the
// final tracks and line translation, never the placement cursor or items.
pub(super) struct GridLanesLayoutData {
    pub(super) tracks: LaneTracks,
}

impl Traceable for GridLanesLayoutData {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.tracks.Trace(visitor);
    }
}

impl ILayoutAlgorithmData for GridLanesLayoutData {
    fn SimplifiedLayoutReuse(&self) -> SimplifiedLayoutReuse {
        SimplifiedLayoutReuse::Retain
    }
}

// The retained result only needs tracks. The placement and the builder
// both publish this same allocation, including on a fragment retry.
pub(super) struct GridLanesGeometry(Member<GridLanesLayoutData>);

impl Traceable for GridLanesGeometry {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.0);
    }
}

impl GridLanesGeometry {
    pub fn new(sized: SizedTracks) -> Self {
        Self(Member::from_ptr(MakeGarbageCollected(
            GridLanesLayoutData {
                tracks: sized.tracks,
            },
        )))
    }

    pub fn Tracks(&self) -> &LaneTracks {
        // The handle is created above and traced by any saved placement.
        unsafe { &(*self.0.Get()).tracks }
    }

    // Lines 341-376. The track area includes unoccupied tracks. The
    // opposite axis ends at the last placed item, before its trailing gap.
    pub fn SetFragmentGeometry(
        &self,
        base: &mut Base,
        block: LayoutUnit,
        intrinsic: LayoutUnit,
        stacking_size: LayoutUnit,
    ) {
        if base.Node().IsScrollContainer() {
            let tracks = self.Tracks();
            let start = tracks.GetSetOffset(0);
            let extent = tracks.CalculateSetSpanSize();
            let edges = base.BorderScrollbarPadding();
            let bounds = if tracks.Direction() == kForColumns {
                LogicalRect::new(
                    LogicalOffset::new(start, edges.block_start),
                    LogicalSize::new(extent, stacking_size),
                )
            } else {
                LogicalRect::new(
                    LogicalOffset::new(edges.inline_start, start),
                    LogicalSize::new(stacking_size, extent),
                )
            };
            base.container_builder_.SetInflowBounds(bounds);
        }
        let builder = &mut base.container_builder_;
        builder.SetFragmentsTotalBlockSize(block);
        builder.SetIntrinsicBlockSize(intrinsic);
        builder.SetMayHaveDescendantAboveBlockStart(false);
    }

    pub fn FinishPlacement(
        &self,
        base: &mut Base,
        block: LayoutUnit,
        children: &mut Vec<BlockNode>,
    ) {
        let data = self.0.Get();
        if !children.is_empty() {
            unsafe { &*data }.PlaceOutOfFlowItems(base, block, children);
        }
        // A simplified layout can add a positioned descendant later.
        base.container_builder_
            .SetAlgorithmData(unsafe { LayoutAlgorithmData::FromHeap(data) });
    }
}

impl GridLanesLayoutData {
    fn ContainingRect(
        &self,
        resolver: &GridLineResolver,
        padding: LogicalRect,
        child: &ComputedStyle,
    ) -> LogicalRect {
        let mut rect = padding;
        self.tracks
            .ApplyOutOfFlowGridLines(resolver, self.tracks.start_offset, child, &mut rect);
        rect
    }

    // Chromium 156.0.8078.79 grid_lanes_layout_algorithm.cc:1840-1937
    // implements the fragmentation TODO at 6c1d401f:1770-1772.
    fn PlaceOutOfFlowItems(
        &self,
        base: &mut Base,
        block: LayoutUnit,
        children: &mut Vec<BlockNode>,
    ) {
        let process_end = !InvolvedInBlockFragmentationForBuilder(&base.container_builder_)
            || !base.container_builder_.ShouldBreak();
        let consumed = unsafe { base.GetBreakToken().as_ref() }
            .map_or(LayoutUnit::default(), |token| token.ConsumedBlockSize());
        let node = base.Node().clone();
        let style = node.Style();
        let resolver = GridLineResolver::for_grid_lanes(style, self.tracks.repetitions);
        let size = LogicalSize::new(base.container_builder_.InlineSize(), block);
        let edges = *base.BorderScrollbarPadding();
        let content = LogicalRect::new(edges.StartOffset(), ShrinkLogicalSize(size, &edges));
        let border = *base.Borders() + *base.Scrollbar();
        let padding = LogicalRect::new(border.StartOffset(), ShrinkLogicalSize(size, &border));

        for child in std::mem::take(children) {
            // Collect passes only live, out-of-flow boxes from this node.
            let fixed = unsafe { &*child.GetLayoutBox() }.IsFixedPositioned();
            let contains = if fixed {
                node.IsFixedContainer()
            } else {
                node.IsAbsoluteContainer()
            };
            let area = if contains {
                self.ContainingRect(&resolver, padding, child.Style())
            } else {
                content
            };
            let item = GridItemData::new(child, style, style, false, false);
            let mut pos = item.OutOfFlowStaticPosition(area);
            // Fill reversal affects only the static edge on the stacking axis.
            if style.IsReverseGridLanesFillDirection() {
                if self.tracks.Direction() == kForColumns {
                    pos.block_edge = BlockEdge::kBlockEnd;
                    pos.offset.block_offset = size.block_size - edges.block_end;
                } else {
                    pos.inline_edge = InlineEdge::kInlineEnd;
                    pos.offset.inline_offset = size.inline_size - edges.inline_end;
                }
            }
            // Resolve alignment and fill reversal in the whole container,
            // then hand the local position to exactly one fragment.
            pos.offset.block_offset -= consumed;
            if process_end || pos.offset.block_offset <= base.FragmentainerCapacityForChildren() {
                base.container_builder_
                    .AddOutOfFlowChildCandidateDefault(&item.node, &pos);
            } else {
                children.push(item.node);
            }
        }
    }
}

// Blink core/layout/anchor_evaluator_impl.cc:658-683. Use the active
// builder's geometry first, then the last result on a retained container.
pub(super) fn AdjustAnchorContainingBlock(
    object: &LayoutBox,
    data: LayoutAlgorithmData,
    padding: &LogicalRect,
    query: &LayoutBox,
) -> LogicalRect {
    let geometry = unsafe { data.Get::<GridLanesLayoutData>() }.or_else(|| {
        let index = object.PhysicalFragmentCount().checked_sub(1)?;
        let result = unsafe { object.GetLayoutResult(index).as_ref()? };
        result.AlgorithmDataAs::<GridLanesLayoutData>()
    });
    let Some(geometry) = geometry else {
        return *padding;
    };
    let resolver = GridLineResolver::for_grid_lanes(object.StyleRef(), geometry.tracks.repetitions);
    geometry.ContainingRect(&resolver, *padding, query.StyleRef())
}
