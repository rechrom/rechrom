//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc.
//! The grid axis uses shared tracks. The other axis stacks items at the
//! current open end of each span.
use crate::{
    alignment::{self, StackingAxis},
    baselines::Baselines,
    fragmentation::{FragmentPlacement, GridLanesBreakTokenData},
    gaps::GridLanesGapAccumulator,
    geometry::GridLanesGeometry,
    placement::RunningPositions,
    sizing::{LaneSizes, Tolerance},
};
use foundation::{kIndefiniteSize, LayoutUnit, To};
use grid_tracks::{
    contributions::HasBlockSizeDependentGridItem,
    items::{AlignmentOffset, GridItemData, GridItems},
    lanes::LaneTracks,
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    tracks::{GridLayoutTrackCollection, GridTrackBaselines},
};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        algorithm_entry::LayoutAlgorithmImplementation,
        block_node::BlockNode,
        constraint_space::LayoutResultCacheSlot,
        fragmentation_utils::{InvolvedInBlockFragmentation, IsBreakInside},
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{
            ClampIntrinsicBlockSize, ComputeMarginsFor, ComputeMarginsForDirection,
            ComputeMinAndMaxContentContribution,
        },
        min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
    },
    layout_result::LayoutResult,
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};

use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::grid_enums::GridTrackSizingDirection::{kForColumns, kForRows};
use std::ptr::null;

pub(super) type Base = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

pub(super) struct GridLanesLayoutAlgorithm {
    pub(super) base: Base,
    pub(super) sizes: LaneSizes,
}

impl LayoutAlgorithmImplementation for GridLanesLayoutAlgorithm {
    const LAYOUT_TRACE_NAME: &'static str = "grid_lanes_layout.Layout";
    const MEASURE_TRACE_NAME: &'static str = "grid_lanes_layout.Measure";

    fn new(params: &LayoutAlgorithmParams) -> Self {
        let base = Base::from_params(params);
        let sizes = LaneSizes::new(&base);
        Self { base, sizes }
    }

    // Lines 91-179. Column tracks determine both intrinsic widths.
    // In rows the stacking axis is inline and min-content equals max-content.
    fn compute_min_max_sizes(&mut self, _: &MinMaxSizesFloatInput) -> MinMaxSizesResult {
        let base = &self.base;
        let mut sizes = MinMaxSizes::default();
        let mut depends = false;
        let size = base.Node().OverrideIntrinsicContentInlineSize();
        if size != kIndefiniteSize {
            sizes += size;
        } else {
            let mut items = Collect(base, None);
            let max = self
                .sizes
                .SizeTracks(base, &mut items, SizingConstraint::kMaxContent);
            if max.tracks.Direction() == kForColumns {
                sizes.max_size = max.tracks.CalculateSetSpanSize();
                let min = self
                    .sizes
                    .SizeTracks(base, &mut items, SizingConstraint::kMinContent);
                sizes.min_size = min.tracks.CalculateSetSpanSize();
            } else {
                let mut positions = Positions(base, &self.sizes.available, &max.tracks, false);
                for index in 0..items.Size() {
                    let item = items.At(index);
                    let (span, start) = positions.Resolve(*item.Span(kForRows));
                    item.resolved_position.SetSpan(&span, kForRows);
                    let (space, _) = crate::space::ForPlacement(
                        base,
                        self.sizes.available,
                        item,
                        &max.tracks,
                        LayoutResultCacheSlot::kMeasure,
                    );
                    let contribution = ComputeMinAndMaxContentContribution(
                        base.Style(),
                        &item.node,
                        &space,
                        MinMaxSizesFloatInput::default(),
                    );
                    let margins =
                        ComputeMarginsFor(&space, item.node.Style(), base.GetConstraintSpace());
                    depends |= contribution.depends_on_block_constraints;
                    positions.Place(
                        index,
                        item,
                        &max.tracks,
                        start,
                        contribution.sizes.max_size + margins.InlineSum(),
                        None,
                    );
                }
                sizes += positions.Size();
            }
            depends |= HasBlockSizeDependentGridItem(&items);
        }
        sizes += base.BorderScrollbarPadding().InlineSum();
        MinMaxSizesResult::new(sizes, depends)
    }

    // Lines 220-347,644-749. Resolve the block size before mirroring
    // fill-reverse children in a container with an indefinite block size.
    fn layout(&mut self) -> *const LayoutResult {
        let base = &mut self.base;
        // Blink grid_lanes_layout_algorithm.cc:225-256,310-339. A continuation
        // reuses the original track geometry and resolved placement order.
        let fragmented =
            InvolvedInBlockFragmentation(base.GetConstraintSpace(), base.GetBreakToken());
        if IsBreakInside(base.GetBreakToken()) {
            let token = unsafe { &*base.GetBreakToken() };
            return GridLanesBreakTokenData::FromToken(token).Resume(self);
        }
        let mut positioned = Vec::new();
        let mut items = Collect(base, Some(&mut positioned));
        let sized = self
            .sizes
            .SizeTracks(base, &mut items, SizingConstraint::kLayout);
        let tracks = &sized.tracks;
        let columns = tracks.Direction() == kForColumns;
        let stack = StackingAxis::new(base, tracks);
        let count = items.DirectItems().len();
        let mut fragments = fragmented.then(|| FragmentPlacement::new(count, tracks.Direction()));
        let mut gaps = None;
        let positions = if let Some(placement) = &mut fragments {
            PlacementPhase::Fragment(base, placement).Place(
                &mut items,
                tracks,
                &stack,
                &self.sizes.available,
            )
        } else {
            gaps = base
                .Style()
                .HasGapRule()
                .then(|| GridLanesGapAccumulator::new(count));
            let mut baselines = Baselines::new(base.Style(), tracks);
            let positions = PlacementPhase::Layout {
                base,
                baselines: &mut baselines,
                gaps: gaps.as_mut(),
            }
            .Place(&mut items, tracks, &stack, &self.sizes.available);
            baselines.Publish(&mut base.container_builder_);
            positions
        };
        let edges = *base.BorderScrollbarPadding();
        let stacking_size = positions.Size();
        let mut content = if columns {
            stacking_size
        } else {
            sized.intrinsic_block_size
        };
        // Lines 296-302. An empty editable container still contributes a line.
        if items.Size() == 0 && base.Node().HasLineIfEmpty() {
            content = content.max(base.Node().EmptyLineBlockSize(base.GetBreakToken()));
        }
        let intrinsic = ClampIntrinsicBlockSize(
            base.GetConstraintSpace(),
            base.Node(),
            base.GetBreakToken(),
            &edges,
            content + edges.BlockSum(),
            None,
        );
        let stack_space = stack.Extent(content);
        if let Some(mut placement) = fragments {
            stack.Align(
                base,
                &positions,
                &items,
                tracks,
                stack_space,
                Some(&mut placement.offsets),
            );
            return placement.Layout(self, sized, items, intrinsic, stacking_size, positioned);
        }

        let block = self.sizes.BlockSize(base, intrinsic);
        // Alignment can move a stack by its baseline even with auto height.
        // Give the builder its resolved size before moving any children.
        base.container_builder_.SetFragmentsTotalBlockSize(block);
        let translation = stack.Align(base, &positions, &items, tracks, stack_space, None);
        let geometry = GridLanesGeometry::new(sized);
        geometry.SetFragmentGeometry(base, intrinsic, stacking_size);
        if let Some(gaps) = gaps {
            gaps.Finalize(
                base,
                geometry.Tracks(),
                &positions,
                stack_space,
                translation,
            );
        }
        geometry.FinishPlacement(base, block, &mut positioned);
        let builder = &mut base.container_builder_;
        builder.HandleOofsAndSpecialDescendants();
        builder.ToBoxFragment()
    }
}

// grid_lanes_node.cc:162-244. Only in-flow children participate in the
// stable order sort. Out-of-flow descendants go to the parent's builder.
fn Collect(base: &Base, mut positioned: Option<&mut Vec<BlockNode>>) -> GridItems {
    let mut items = GridItems::default();
    let mut needs_sort = false;
    if positioned.is_none() && base.Node().ShouldApplyInlineSizeContainment() {
        return items;
    }
    let style = base.Style();
    let columns = style.GridLanesTrackSizingDirection() == kForColumns;
    if positioned.is_some() && alignment::ContainerHasAlignment(style, columns) {
        items.SetHasStackingAxisAlignment();
    }
    let mut child = base.Node().FirstChild();
    while !child.IsNull() {
        let next = child.NextSibling();
        let node = BlockNode::from(child);
        if node.IsOutOfFlowPositioned() {
            if let Some(out) = &mut positioned {
                out.push(node);
            }
        } else {
            let item = GridItemData::new(node, style, style, columns, !columns);
            if positioned.is_some()
                && !items.HasStackingAxisAlignment()
                && alignment::ItemHasAlignment(item.node.Style(), columns)
            {
                items.SetHasStackingAxisAlignment();
            }
            needs_sort |= item.node.Style().Order() != 0;
            items.AppendItem(item);
        }
        child = next;
    }
    if needs_sort {
        items.SortByOrderProperty();
    }
    items
}

fn Positions(
    base: &Base,
    available: &LogicalSize,
    tracks: &GridLayoutTrackCollection,
    alignment: bool,
) -> RunningPositions {
    let style = base.Style();
    let stack_axis = if tracks.Direction() == kForColumns {
        kForRows
    } else {
        kForColumns
    };
    let mut positions = RunningPositions::new(
        tracks.EndLineOfImplicitGrid(),
        style.IsReverseGridLanesTrackDirection(),
        Tolerance(style, available),
        GridTrackSizingAlgorithm::CalculateGutterSize(style, available, stack_axis),
    );
    positions.Collapse(tracks.CollapsedTrackIndexes());
    if style.IsGridLanesPackDense() || alignment {
        positions.TrackOpenings(tracks, style.IsGridLanesPackDense());
    }
    positions
}

// Only final, unfragmented placement may append child results. Fragment
// collection retains offsets and spans, never pointers to measured results.
enum PlacementPhase<'a> {
    CollectBaselines(&'a Base, &'a mut GridTrackBaselines),
    Fragment(&'a Base, &'a mut FragmentPlacement),
    Layout {
        base: &'a mut Base,
        baselines: &'a mut Baselines,
        gaps: Option<&'a mut GridLanesGapAccumulator>,
    },
}

// Lines 2917-2977. The pass retains the assigned spans, never its running
// positions or child results. A non-aligned item can change later spans.
pub(super) fn CollectTrackBaselines(
    base: &Base,
    available: &LogicalSize,
    items: &mut GridItems,
    tracks: &LaneTracks,
) -> GridTrackBaselines {
    let mut baselines = GridTrackBaselines::default();
    baselines.Reset(tracks.GetSetCount());
    PlacementPhase::CollectBaselines(base, &mut baselines).Place(
        items,
        tracks,
        &StackingAxis::new(base, tracks),
        available,
    );
    baselines
}

impl PlacementPhase<'_> {
    fn Base(&self) -> &Base {
        match self {
            Self::CollectBaselines(base, _) | Self::Fragment(base, _) => base,
            Self::Layout { base, .. } => base,
        }
    }

    // Lines 1209-1392,1465-1662. All phases resolve dense placement
    // before using the final track indices.
    fn Place(
        mut self,
        items: &mut GridItems,
        tracks: &LaneTracks,
        stack: &StackingAxis,
        available: &LogicalSize,
    ) -> RunningPositions {
        let axis = tracks.Direction();
        let collect = matches!(self, Self::CollectBaselines(..));
        let mut positions = Positions(
            self.Base(),
            available,
            tracks,
            !collect && items.HasStackingAxisAlignment(),
        );
        for index in 0..items.Size() {
            let item = items.At(index);
            // Lines 1265-1276. Subgrid placement belongs to the final pass.
            if item.IsSubgrid() && collect {
                continue;
            }
            let base = self.Base();
            let (span, start) = positions.Resolve(*item.Span(axis));
            item.resolved_position.SetSpan(&span, axis);
            let (space, size) = crate::space::ForPlacement(
                base,
                *available,
                item,
                tracks,
                LayoutResultCacheSlot::kLayout,
            );
            let result = unsafe { &*item.node.Layout(&space, null(), null(), null()) };
            let parent = base.GetConstraintSpace();
            let margins = ComputeMarginsFor(&space, item.node.Style(), parent);
            let physical = unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment()) };
            let fragment = LogicalBoxFragment::new(parent.GetWritingDirection(), physical);
            let (grid_size, before, after, outer_size) = if axis == kForColumns {
                (
                    fragment.InlineSize(),
                    margins.inline_start,
                    margins.inline_end,
                    fragment.BlockSize() + margins.BlockSum(),
                )
            } else {
                (
                    fragment.BlockSize(),
                    margins.block_start,
                    margins.block_end,
                    fragment.InlineSize() + margins.InlineSum(),
                )
            };
            let nested = match &mut self {
                Self::Fragment(_, placement) if axis == kForColumns => Some(&mut placement.nested),
                _ => None,
            };
            let (start, entry) = positions.Place(index, item, tracks, start, outer_size, nested);
            let offset = || {
                let grid = tracks.GetSetOffset(item.SetIndices(axis).begin)
                    + AlignmentOffset(
                        size,
                        grid_size,
                        before,
                        after,
                        item.ComputeBaselineOffset(tracks.Baselines(), &fragment, axis, size),
                        item.Alignment(axis),
                        item.IsOverflowSafe(axis),
                    );
                stack.Offset(grid, start, outer_size, &margins)
            };
            match &mut self {
                Self::CollectBaselines(_, data) => {
                    if item.IsBaselineAligned(axis) {
                        let direction = item.BaselineWritingDirection(axis);
                        let margins =
                            ComputeMarginsForDirection(&space, item.node.Style(), direction);
                        let extra = item.GetExtraMarginForBaseline(axis, &margins, tracks);
                        data.StoreItemBaseline(
                            item,
                            axis,
                            &LogicalBoxFragment::new(direction, physical),
                            extra,
                        );
                    }
                }
                Self::Fragment(_, placement) => {
                    // Lines 1599-1624. Save the item-specific part now. The
                    // common extent is added once, before the first fragment.
                    let mut offset = offset();
                    if stack.DefersReversal() {
                        stack.Reverse(
                            &mut offset,
                            fragment.BlockSize(),
                            &margins,
                            LayoutUnit::default(),
                        );
                    }
                    placement.Record(item, entry, offset);
                }
                Self::Layout {
                    base,
                    baselines,
                    gaps,
                } => {
                    if let Some(gaps) = gaps {
                        gaps.Record(*item.Span(axis), start);
                    }
                    let offset = offset();
                    base.container_builder_
                        .AddResult(result, offset, Some(margins), None, null());
                    baselines.Accumulate(item, &fragment, offset.block_offset, start);
                }
            }
        }
        positions
    }
}
