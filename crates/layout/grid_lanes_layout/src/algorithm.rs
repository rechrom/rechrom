//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc.
//! The grid axis uses shared tracks. The other axis stacks items at the
//! current open end of each span.
use crate::{
    alignment,
    baselines::Baselines,
    placement::RunningPositions,
    sizing::{SizeTracks, Tolerance},
    Unsupported,
};
use foundation::{kIndefiniteSize, LayoutUnit, MakeGarbageCollected, To};
use grid_tracks::{
    contributions::HasBlockSizeDependentGridItem,
    items::{
        AlignmentOffset, GridItemData, GridItemDataCalculateAvailableSizeProvider,
        GridItemDataComputeSetIndicesProvider, GridItemDataNewProvider, GridItems,
        GridItemsSortByOrderPropertyProvider,
    },
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    tracks::GridLayoutTrackCollection,
};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        algorithm_entry::LayoutAlgorithmImplementation,
        block_node::BlockNode,
        constraint_space::{ConstraintSpace, LayoutResultCacheSlot},
        constraint_space_builder::ConstraintSpaceBuilder,
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{
            ClampIntrinsicBlockSize, ComputeBlockSizeForFragment, ComputeMarginsFor,
            ComputeMinAndMaxContentContribution,
        },
        min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
    },
    layout_result::LayoutResult,
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{
    box_strut::BoxStrut, logical_offset::LogicalOffset, logical_size::LogicalSize,
    static_position::LogicalStaticPosition,
};
use layout_style::style::grid_enums::GridTrackSizingDirection::{kForColumns, kForRows};
use std::ptr::null;

pub(super) type Base = LayoutAlgorithm<BlockNode, BoxFragmentBuilder, BlockBreakToken>;

pub(super) struct GridLanesLayoutAlgorithm {
    base: Base,
}

impl LayoutAlgorithmImplementation for GridLanesLayoutAlgorithm {
    const LAYOUT_TRACE_NAME: &'static str = "grid_lanes_layout.Layout";
    const MEASURE_TRACE_NAME: &'static str = "grid_lanes_layout.Measure";

    fn new(params: &LayoutAlgorithmParams) -> Self {
        let base = Base::from_params(params);
        Self { base }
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
            let max = SizeTracks(base, &mut items, SizingConstraint::kMaxContent);
            if max.tracks.Direction() == kForColumns {
                sizes.max_size = max.tracks.CalculateSetSpanSize();
                let min = SizeTracks(base, &mut items, SizingConstraint::kMinContent);
                sizes.min_size = min.tracks.CalculateSetSpanSize();
            } else {
                let mut positions = Positions(base, &max.tracks, false);
                for index in 0..items.Size() {
                    let item = items.At(index);
                    let (span, start) = positions.Resolve(*item.Span(kForRows));
                    item.resolved_position.SetSpan(&span, kForRows);
                    let (space, _) =
                        ChildSpace(base, item, &max.tracks, LayoutResultCacheSlot::kMeasure);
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
        if base.GetConstraintSpace().HasBlockFragmentation() {
            Unsupported("Grid Lanes fragmentation");
        }
        let mut positioned = Vec::new();
        let mut items = Collect(base, Some(&mut positioned));
        let sized = SizeTracks(base, &mut items, SizingConstraint::kLayout);
        let tracks = &sized.tracks;
        let columns = tracks.Direction() == kForColumns;
        let mut positions = Positions(base, tracks, items.HasStackingAxisAlignment());
        let mut children = Vec::with_capacity(items.Size() as usize);
        for index in 0..items.Size() {
            let item = items.At(index);
            let (span, start) = positions.Resolve(*item.Span(tracks.Direction()));
            item.resolved_position.SetSpan(&span, tracks.Direction());
            children.push(Child::Layout(
                base,
                item,
                tracks,
                &mut positions,
                index,
                start,
            ));
        }
        let edges = *base.BorderScrollbarPadding();
        let content = if columns {
            positions.Size()
        } else {
            sized.intrinsic_block_size
        };
        let intrinsic = ClampIntrinsicBlockSize(
            base.GetConstraintSpace(),
            base.Node(),
            base.GetBreakToken(),
            &edges,
            content + edges.BlockSum(),
            None,
        );
        let block = ComputeBlockSizeForFragment(
            base.GetConstraintSpace(),
            base.Node(),
            base.BorderPadding(),
            intrinsic,
            base.container_builder_.InlineSize(),
            kIndefiniteSize,
        );
        let block_content = (block - edges.BlockSum()).ClampNegativeToZero();
        let inline_content = base.ChildAvailableSize().inline_size;
        let stack_size = if !columns {
            inline_content
        } else if base.ChildAvailableSize().block_size == kIndefiniteSize {
            content
        } else {
            base.ChildAvailableSize().block_size
        };
        // Lines 181-218. Reversed scroll containers anchor overflowing
        // tracks to the opposite edge without changing their sizes.
        let shift =
            if base.Node().IsScrollContainer() && base.Style().IsReverseGridLanesTrackDirection() {
                let extent = if columns {
                    inline_content
                } else {
                    block_content
                };
                (tracks.CalculateSetSpanSize() - extent).ClampNegativeToZero()
            } else {
                LayoutUnit::new()
            };
        let reverse = base.Style().IsReverseGridLanesFillDirection();
        let mut baselines = Baselines::new(base.Style(), tracks);
        let direction = base.GetConstraintSpace().GetWritingDirection();
        let builder = &mut base.container_builder_;
        builder.SetIntrinsicBlockSize(intrinsic);
        builder.SetFragmentsTotalBlockSize(block);
        for (index, child) in children.into_iter().enumerate() {
            let item = items.AtConst(index as u32);
            let stack = if reverse {
                stack_size - child.start - child.outer_size
            } else {
                child.start
            };
            let grid = child.grid - shift;
            let offset = if columns {
                LogicalOffset::new(grid, edges.block_start + stack + child.margins.block_start)
            } else {
                LogicalOffset::new(
                    edges.inline_start + stack + child.margins.inline_start,
                    grid,
                )
            };
            let result = unsafe { &*child.result };
            let physical = unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment()) };
            baselines.Accumulate(
                item,
                &LogicalBoxFragment::new(direction, physical),
                offset.block_offset,
                child.start,
            );
            builder.AddResult(result, offset, Some(child.margins), None, null());
        }
        baselines.Publish(builder);
        alignment::Apply(base, &positions, &items, tracks, stack_size);
        let builder = &mut base.container_builder_;
        for node in positioned {
            let position = LogicalStaticPosition::from_offset(edges.StartOffset());
            builder.AddOutOfFlowChildCandidateDefault(&node, &position);
        }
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
            let item = GridItemDataNewProvider(node, style, style, columns, !columns);
            if item.IsSubgrid() {
                Unsupported("Grid Lanes nested subgrid");
            }
            if positioned.is_some()
                && !items.HasStackingAxisAlignment()
                && alignment::ItemHasAlignment(item.node.Style(), columns)
            {
                items.SetHasStackingAxisAlignment();
            }
            needs_sort |= item.node.Style().Order() != 0;
            items.AppendItem(MakeGarbageCollected(item));
        }
        child = next;
    }
    if needs_sort {
        GridItemsSortByOrderPropertyProvider(&mut items);
    }
    items
}

fn Positions(base: &Base, tracks: &GridLayoutTrackCollection, alignment: bool) -> RunningPositions {
    let style = base.Style();
    let available = base.ChildAvailableSize();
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

// Lines 3136-3266. The resolved grid area constrains only the grid
// axis. The stacking axis retains the container's percentage basis.
fn ChildSpace(
    base: &Base,
    item: &mut GridItemData,
    tracks: &GridLayoutTrackCollection,
    slot: LayoutResultCacheSlot,
) -> (ConstraintSpace, LayoutUnit) {
    GridItemDataComputeSetIndicesProvider(item, tracks);
    let size = GridItemDataCalculateAvailableSizeProvider(item, tracks, std::ptr::null_mut());
    let mut available = *base.ChildAvailableSize();
    if tracks.Direction() == kForColumns {
        available.inline_size = size;
    } else {
        available.block_size = size;
    }
    (
        Space(
            base,
            item,
            available,
            slot,
            LogicalSize::new(kIndefiniteSize, kIndefiniteSize),
        ),
        size,
    )
}

// Lines 3136-3174, 3357-3377. A fallback fixes the child's inline
// extent without changing its percentage basis in the containing block.
pub(super) fn Space(
    base: &Base,
    item: &GridItemData,
    containing: LogicalSize,
    slot: LayoutResultCacheSlot,
    fixed: LogicalSize,
) -> ConstraintSpace {
    let mut builder = ConstraintSpaceBuilder::new_with_inline_size_adjustment(
        base.GetConstraintSpace(),
        item.node.Style().GetWritingDirection(),
        true,
        false,
    );
    builder.SetCacheSlot(slot);
    builder.SetIsPaintedAtomically(true);
    let mut available = containing;
    if fixed.inline_size != kIndefiniteSize {
        available.inline_size = fixed.inline_size;
        builder.SetIsFixedInlineSize(true);
    }
    if fixed.block_size != kIndefiniteSize {
        available.block_size = fixed.block_size;
        builder.SetIsFixedBlockSize(true);
    }
    builder.SetAvailableSize(available);
    builder.SetPercentageResolutionSize(containing);
    builder.SetInlineAutoBehavior(item.column_auto_behavior);
    builder.SetBlockAutoBehavior(item.row_auto_behavior);
    builder.ToConstraintSpace()
}

struct Child {
    result: *const LayoutResult,
    margins: BoxStrut,
    grid: LayoutUnit,
    start: LayoutUnit,
    outer_size: LayoutUnit,
}

impl Child {
    // Lines 1273-1392,1465-1569. Account for margins once in each axis.
    fn Layout(
        base: &Base,
        item: &mut GridItemData,
        tracks: &GridLayoutTrackCollection,
        positions: &mut RunningPositions,
        index: u32,
        start: LayoutUnit,
    ) -> Self {
        let (space, size) = ChildSpace(base, item, tracks, LayoutResultCacheSlot::kLayout);
        let result = item.node.Layout(&space, null(), null(), null());
        let parent = base.GetConstraintSpace();
        let margins = ComputeMarginsFor(&space, item.node.Style(), parent);
        let physical = unsafe { &*To::<PhysicalBoxFragment>((*result).GetPhysicalFragment()) };
        let fragment = LogicalBoxFragment::new(parent.GetWritingDirection(), physical);
        let axis = tracks.Direction();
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
        let start = positions.Place(index, item, tracks, start, outer_size);
        let grid = tracks.GetSetOffset(item.SetIndices(axis).begin)
            + AlignmentOffset(
                size,
                grid_size,
                before,
                after,
                before,
                item.Alignment(axis),
                item.IsOverflowSafe(axis),
            );
        Self {
            result,
            margins,
            grid,
            start,
            outer_size,
        }
    }
}
