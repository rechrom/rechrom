//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc.
//! The grid axis uses shared tracks. The other axis stacks items at the
//! current open end of each span.
use crate::{
    alignment,
    baselines::Baselines,
    fragmentation,
    gaps::GridLanesGapAccumulator,
    placement::RunningPositions,
    positioned::{FinishPlacement, GridLanesLayoutData},
    sizing::{SizeTracks, Tolerance},
};
use foundation::{kIndefiniteSize, LayoutUnit, MakeGarbageCollected, To};
use grid_tracks::{
    baselines::ComputeBaselineOffset,
    contributions::HasBlockSizeDependentGridItem,
    items::{
        AlignmentOffset, GridItemData, GridItemDataCalculateAvailableSizeProvider,
        GridItemDataComputeSetIndicesProvider, GridItemDataNewProvider, GridItems,
        GridItemsSortByOrderPropertyProvider,
    },
    lanes::{GridLanesSubgrid, LaneTracks},
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    tracks::{GridLayoutTrackCollection, GridTrackBaselines},
};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        algorithm_entry::LayoutAlgorithmImplementation,
        block_node::BlockNode,
        constraint_space::{ConstraintSpace, LayoutResultCacheSlot},
        constraint_space_builder::ConstraintSpaceBuilder,
        fragmentation_utils::{
            InvolvedInBlockFragmentation, IsBreakInside,
            SetupSpaceBuilderForFragmentationFromBuilder,
        },
        layout_algorithm::{LayoutAlgorithm, LayoutAlgorithmParams},
        layout_input_node::MinMaxSizesFloatInput,
        length_utils::{
            ClampIntrinsicBlockSize, ComputeBlockSizeForFragment, ComputeMarginsFor,
            ComputeMarginsForDirection, ComputeMinAndMaxContentContribution,
            ComputeMinAndMaxContentContributionForSelf,
        },
        min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
    },
    layout_result::LayoutResult,
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{
    box_strut::BoxStrut, logical_offset::LogicalOffset, logical_size::LogicalSize,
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
        // Blink grid_lanes_layout_algorithm.cc:225-256,310-339. A continuation
        // reuses the original track geometry and resolved placement order.
        let fragmented =
            InvolvedInBlockFragmentation(base.GetConstraintSpace(), base.GetBreakToken());
        if IsBreakInside(base.GetBreakToken()) {
            return fragmentation::Resume(base);
        }
        let mut positioned = Vec::new();
        let mut items = Collect(base, Some(&mut positioned));
        let sized = SizeTracks(base, &mut items, SizingConstraint::kLayout);
        let tracks = &sized.tracks;
        let columns = tracks.Direction() == kForColumns;
        let mut children = Vec::with_capacity(items.Size() as usize);
        let positions = PlaceItems(
            base,
            &mut items,
            tracks,
            PlacementPhase::Layout {
                baselines: sized.baselines.as_ref(),
                children: &mut children,
            },
        );
        let edges = *base.BorderScrollbarPadding();
        let mut content = if columns {
            positions.Size()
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
        let child_offset = |child: &Child| {
            let stack = if reverse {
                stack_size - child.start - child.outer_size
            } else {
                child.start
            };
            let grid = child.grid - shift;
            if columns {
                LogicalOffset::new(grid, edges.block_start + stack + child.margins.block_start)
            } else {
                LogicalOffset::new(
                    edges.inline_start + stack + child.margins.inline_start,
                    grid,
                )
            }
        };
        // Lines 1595-1649. Only per-fragment child layouts belong on the
        // builder. Save the unfragmented positions for the break token.
        if fragmented {
            let mut collection =
                fragmentation::Collection::new(children.len(), tracks.EndLineOfImplicitGrid());
            for (index, child) in children.iter().enumerate() {
                collection.Record(
                    items.AtConst(index as u32),
                    columns,
                    child.nested,
                    child_offset(child),
                );
            }
            alignment::Apply(
                base,
                &positions,
                &items,
                tracks,
                stack_size,
                Some(&mut collection.offsets),
            );
            return fragmentation::Start(base, sized, items, collection, intrinsic, positioned);
        }

        let mut gaps = base
            .Style()
            .HasGapRule()
            .then(|| GridLanesGapAccumulator::new(tracks));
        let mut baselines = Baselines::new(base.Style(), tracks);
        let direction = base.GetConstraintSpace().GetWritingDirection();
        let builder = &mut base.container_builder_;
        builder.SetIntrinsicBlockSize(intrinsic);
        builder.SetFragmentsTotalBlockSize(block);
        for (index, child) in children.into_iter().enumerate() {
            let item = items.AtConst(index as u32);
            if let Some(gaps) = &mut gaps {
                gaps.Record(index as u32, *item.Span(tracks.Direction()), child.start);
            }
            let offset = child_offset(&child);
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
        let translation = alignment::Apply(base, &positions, &items, tracks, stack_size, None);
        if let Some(gaps) = gaps {
            gaps.Finalize(base, tracks, &positions, stack_size, translation);
        }
        FinishPlacement(base, GridLanesLayoutData::new(sized), block, positioned);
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
            let item = GridItemDataNewProvider(node, style, style, columns, !columns);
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
    tracks: &LaneTracks,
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
    // Lines 1321-1339,3217-3242. Keep the same max-content constraint
    // used in track sizing if the child's inline axis is the indefinite
    // stacking axis. Its percentage basis stays indefinite.
    let mut fixed = LogicalSize::new(kIndefiniteSize, kIndefiniteSize);
    let parallel = item.is_parallel_with_root_grid;
    let inline = if parallel {
        available.inline_size
    } else {
        available.block_size
    };
    if matches!(slot, LayoutResultCacheSlot::kLayout)
        && parallel == (tracks.Direction() == kForRows)
        && inline == kIndefiniteSize
    {
        let measure = BuildSpace(
            base,
            item,
            fixed,
            LayoutResultCacheSlot::kMeasure,
            fixed,
            Some(tracks),
            None,
        );
        let sizes = ComputeMinAndMaxContentContributionForSelf(&item.node, &measure);
        item.is_sizing_dependent_on_block_size |= sizes.depends_on_block_constraints;
        if parallel {
            fixed.inline_size = sizes.sizes.max_size;
        } else {
            fixed.block_size = sizes.sizes.max_size;
        }
    }
    (
        BuildSpace(base, item, available, slot, fixed, Some(tracks), None),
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
    BuildSpace(base, item, containing, slot, fixed, None, None)
}

pub(super) fn BuildSpace(
    base: &Base,
    item: &GridItemData,
    containing: LogicalSize,
    slot: LayoutResultCacheSlot,
    fixed: LogicalSize,
    tracks: Option<&LaneTracks>,
    fragment_offset: Option<LayoutUnit>,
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
    // Lines 3175-3181. Placement and intrinsic sizing use unfragmented
    // spaces even inside a multicol or a page.
    if let Some(offset) = fragment_offset {
        if base.GetConstraintSpace().HasBlockFragmentation() {
            SetupSpaceBuilderForFragmentationFromBuilder(
                &base.container_builder_,
                &item.node,
                offset,
                &mut builder,
            );
        }
    }
    // Blink grid_lanes_layout_algorithm.cc:2836-2875. Supply the actual
    // span after auto-placement, including on a resumed fragment.
    if let Some(tracks) = tracks.filter(|_| item.IsSubgrid()) {
        let data = MakeGarbageCollected(GridLanesSubgrid::new(tracks, item, base.Style()));
        unsafe { builder.SetAlgorithmConstraint(data) };
    }
    builder.ToConstraintSpace()
}

struct Child {
    nested: bool,
    result: *const LayoutResult,
    margins: BoxStrut,
    grid: LayoutUnit,
    start: LayoutUnit,
    outer_size: LayoutUnit,
}

enum PlacementPhase<'a> {
    CollectBaselines(&'a mut GridTrackBaselines),
    Layout {
        baselines: Option<&'a GridTrackBaselines>,
        children: &'a mut Vec<Child>,
    },
}

// Lines 2917-2977. The pass retains the assigned spans, never its running
// positions or child results. A non-aligned item can change later spans.
pub(super) fn CollectTrackBaselines(
    base: &Base,
    items: &mut GridItems,
    tracks: &LaneTracks,
) -> GridTrackBaselines {
    let mut baselines = GridTrackBaselines::default();
    baselines.Reset(tracks.GetSetCount());
    PlaceItems(
        base,
        items,
        tracks,
        PlacementPhase::CollectBaselines(&mut baselines),
    );
    baselines
}

// Lines 1209-1392,1465-1594. Both phases place every in-flow item,
// including dense packing, before using its final track indices.
fn PlaceItems(
    base: &Base,
    items: &mut GridItems,
    tracks: &LaneTracks,
    mut phase: PlacementPhase<'_>,
) -> RunningPositions {
    let axis = tracks.Direction();
    let alignment =
        matches!(phase, PlacementPhase::Layout { .. }) && items.HasStackingAxisAlignment();
    let mut positions = Positions(base, tracks, alignment);
    for index in 0..items.Size() {
        let item = items.At(index);
        // Lines 1265-1276. Subgrid placement belongs to the final pass.
        if item.IsSubgrid() && matches!(phase, PlacementPhase::CollectBaselines(_)) {
            continue;
        }
        let (span, start) = positions.Resolve(*item.Span(axis));
        item.resolved_position.SetSpan(&span, axis);
        let (space, size) = ChildSpace(base, item, tracks, LayoutResultCacheSlot::kLayout);
        let result = item.node.Layout(&space, null(), null(), null());
        let parent = base.GetConstraintSpace();
        let margins = ComputeMarginsFor(&space, item.node.Style(), parent);
        let physical = unsafe { &*To::<PhysicalBoxFragment>((*result).GetPhysicalFragment()) };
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
        let (start, nested) = positions.Place(index, item, tracks, start, outer_size);
        let (baselines, children) = match &mut phase {
            PlacementPhase::CollectBaselines(data) => {
                if item.IsBaselineAligned(axis) {
                    let direction = item.BaselineWritingDirection(axis);
                    let margins = ComputeMarginsForDirection(&space, item.node.Style(), direction);
                    let extra = item.GetExtraMarginForBaseline(axis, &margins, tracks);
                    data.StoreItemBaseline(
                        item,
                        axis,
                        &LogicalBoxFragment::new(direction, physical),
                        extra,
                    );
                }
                continue;
            }
            PlacementPhase::Layout {
                baselines,
                children,
            } => (*baselines, children),
        };
        let grid = tracks.GetSetOffset(item.SetIndices(axis).begin)
            + AlignmentOffset(
                size,
                grid_size,
                before,
                after,
                ComputeBaselineOffset(item, baselines, &fragment, axis, size),
                item.Alignment(axis),
                item.IsOverflowSafe(axis),
            );
        children.push(Child {
            nested,
            result,
            margins,
            grid,
            start,
            outer_size,
        });
    }
    positions
}
