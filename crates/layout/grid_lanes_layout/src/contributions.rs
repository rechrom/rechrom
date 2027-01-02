//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:1778-1828,
//! 1968-2307,2336-2431. Measure each group before sizing its candidate spans.
use crate::{algorithm::Base, space::ChildSpace};
use foundation::{kIndefiniteSize, LayoutUnit, To};
use grid_tracks::{
    contributions::{
        CalculateIntrinsicMinimumContribution, ClampIntrinsicMinSize, GetLogicalBaseline,
        GetSynthesizedLogicalBaseline, LayoutGridItemForMeasure,
    },
    items::GridItemData,
    lanes::LaneTracks,
    track_sizing::{GridItemContributionType, SizingConstraint},
    tracks::{GridLayoutTrackCollection, GridTrackBaselines},
};
use layout_base::{
    internal::{
        constraint_space::{ConstraintSpace, LayoutResultCacheSlot},
        layout_object_factory_set::GridSubgridItemMetrics,
        length_utils::{
            ComputeBorders, ComputeMarginsFor, ComputeMarginsForDirection,
            ComputeMinAndMaxContentContributionForSelf, ComputePadding,
        },
        min_max_sizes::MinMaxSizes,
    },
    logical_box_fragment::LogicalBoxFragment,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, kForColumns};

#[derive(Clone, Copy)]
pub(super) struct Measurement<'a> {
    base: &'a Base,
    axis: GridTrackSizingDirection,
    containing: LogicalSize,
    projected: Option<GridSubgridItemMetrics>,
    constraint: SizingConstraint,
}

impl<'a> Measurement<'a> {
    pub fn new(
        base: &'a Base,
        available: &LogicalSize,
        constraint: SizingConstraint,
        axis: GridTrackSizingDirection,
    ) -> Self {
        let mut containing = *available;
        if axis == kForColumns {
            containing.inline_size = kIndefiniteSize;
        } else {
            containing.block_size = kIndefiniteSize;
        }
        Self {
            base,
            axis,
            containing,
            projected: None,
            constraint,
        }
    }

    // Blink grid_lanes_layout_algorithm.cc:3267-3344. Each descendant
    // takes its stacking extent from its own grid area. Keep this basis
    // when a max-content fallback supplies a fixed inline size.
    pub fn ForItem(mut self, projected: Option<GridSubgridItemMetrics>) -> Self {
        if let Some(metrics) = projected {
            if self.axis == kForColumns {
                self.containing.block_size = metrics.stacking_size;
            } else {
                self.containing.inline_size = metrics.stacking_size;
            }
        }
        self.projected = projected;
        self
    }

    fn Space(&self, item: &GridItemData, fixed_inline: Option<LayoutUnit>) -> ConstraintSpace {
        ChildSpace::Contribution.Build(
            self.base,
            item,
            self.containing,
            LayoutResultCacheSlot::kMeasure,
            if item.is_parallel_with_root_grid {
                LogicalSize::new(fixed_inline.unwrap_or(kIndefiniteSize), kIndefiniteSize)
            } else {
                LogicalSize::new(kIndefiniteSize, fixed_inline.unwrap_or(kIndefiniteSize))
            },
        )
    }

    // Lines 2336-2431. Row items and orthogonal column items contribute
    // a measured block extent. If necessary, first resolve max-content to
    // obtain a definite inline constraint in the child's writing mode.
    fn Fragment(&self, item: &mut GridItemData, space: &ConstraintSpace) -> LogicalBoxFragment<'_> {
        let fallback;
        let space = if space.AvailableSize().inline_size == kIndefiniteSize {
            let sizes = ComputeMinAndMaxContentContributionForSelf(&item.node, space);
            item.is_sizing_dependent_on_block_size |= sizes.depends_on_block_constraints;
            fallback = self.Space(item, Some(sizes.sizes.max_size));
            &fallback
        } else {
            space
        };
        let result = LayoutGridItemForMeasure(item, space, self.constraint, false);
        let physical = unsafe { &*To::<PhysicalBoxFragment>((*result).GetPhysicalFragment()) };
        LogicalBoxFragment::new(item.BaselineWritingDirection(self.axis), physical)
    }

    fn Block(&self, item: &mut GridItemData, space: &ConstraintSpace) -> (LayoutUnit, LayoutUnit) {
        let fragment = self.Fragment(item, space);
        let baseline = GetLogicalBaseline(
            &fragment,
            item.parent_grid_font_baseline,
            item.IsLastBaselineSpecified(self.axis),
        );
        (fragment.BlockSize(), baseline)
    }

    fn BaselineMargin(&self, item: &GridItemData, space: &ConstraintSpace) -> LayoutUnit {
        let margins = ComputeMarginsForDirection(
            space,
            item.node.Style(),
            item.BaselineWritingDirection(self.axis),
        );
        if let Some(metrics) = self.projected {
            metrics.baseline.Resolve(&margins)
        } else {
            item.BaselineMargin(self.axis, &margins)
        }
    }

    pub fn Baseline(&self, item: &mut GridItemData) -> Option<LayoutUnit> {
        if item.MustConsiderGridItemsForSizing(self.axis) {
            return None;
        }
        let space = self.Space(item, None);
        let (_, baseline) = self.Block(item, &space);
        Some(baseline + self.BaselineMargin(item, &space))
    }

    pub fn Add(&self, item: &mut GridItemData, group: &mut Contributions) {
        // Lines 1994-2004. Only the projected descendants contribute.
        if item.MustConsiderGridItemsForSizing(self.axis) {
            return;
        }
        let space = self.Space(item, None);
        let columns = self.axis == kForColumns;
        let inline = columns == item.is_parallel_with_root_grid;
        let margins = ComputeMarginsFor(&space, item.node.Style(), self.base.GetConstraintSpace());
        let margin = if columns {
            margins.InlineSum()
        } else {
            margins.BlockSum()
        };
        let margin = self
            .projected
            .map_or(margin, |metrics| margin + metrics.contribution);
        let shared = group.group_shared_baseline;
        let mut shim = LayoutUnit::new();
        let sizes = if inline {
            let result = ComputeMinAndMaxContentContributionForSelf(&item.node, &space);
            item.is_sizing_dependent_on_block_size |= result.depends_on_block_constraints;
            let mut sizes = result.sizes;
            if item.IsBaselineAligned(self.axis) {
                let baseline = shared - self.BaselineMargin(item, &space);
                let min = baseline - GetSynthesizedLogicalBaseline(item, sizes.min_size, self.axis);
                let max = baseline - GetSynthesizedLogicalBaseline(item, sizes.max_size, self.axis);
                sizes.min_size += min;
                sizes.max_size += max;
                shim = min.max(max);
            }
            sizes
        } else {
            item.is_sizing_dependent_on_block_size |= columns;
            let (block, baseline) = self.Block(item, &space);
            if item.IsBaselineAligned(self.axis) {
                shim = shared - baseline - self.BaselineMargin(item, &space);
            }
            MinMaxSizes {
                min_size: block + shim,
                max_size: block + shim,
            }
        };

        // Lines 2129-2203. An auto-placed item does not know which tracks
        // it spans yet. Keep both intrinsic minima and the lower clamp
        // bound until the sizing algorithm supplies the actual candidate.
        let outer = |size: LayoutUnit| (size + margin).ClampNegativeToZero();
        let minimum = |special, clamp: &mut bool| {
            outer(CalculateIntrinsicMinimumContribution(
                inline,
                special,
                &|| sizes.min_size,
                &|| sizes.max_size,
                &Default::default,
                &space,
                item,
                clamp,
            ))
        };
        let mut clamp = false;
        let automatic = minimum(true, &mut clamp);
        debug_assert!(!clamp);
        let intrinsic = minimum(false, &mut clamp);
        group.min_max_contribution.Encompass(&MinMaxSizes {
            min_size: outer(sizes.min_size),
            max_size: outer(sizes.max_size),
        });
        group.intrinsic_min_assuming_track_placement =
            group.intrinsic_min_assuming_track_placement.max(automatic);
        if clamp {
            group.intrinsic_min_ignoring_track_placement =
                group.intrinsic_min_ignoring_track_placement.max(intrinsic);
            let edges =
                ComputeBorders(&space, &item.node) + ComputePadding(&space, item.node.Style());
            let sum = if inline {
                edges.InlineSum()
            } else {
                edges.BlockSum()
            };
            group.min_clamp_size = group.min_clamp_size.max(margin + sum + shim);
        } else {
            group.intrinsic_min_ignoring_track_placement_unclamped = group
                .intrinsic_min_ignoring_track_placement_unclamped
                .max(intrinsic);
        }
    }

    // Blink grid_lanes_layout_algorithm.cc:1662-1701 and grid_lanes_node.cc:283-309.
    // Projected descendants contribute to baselines without advancing the stack.
    pub fn StoreBaseline(
        &self,
        item: &mut GridItemData,
        tracks: &LaneTracks,
        baselines: &mut GridTrackBaselines,
    ) {
        let axis = self.axis;
        let span = item.Span(axis);
        if span.IsIndefinite() {
            let span = tracks.InitialSubgridSpan(span.SpanSize());
            item.resolved_position.SetSpan(&span, axis);
        }
        item.ComputeSetIndices(tracks);
        let space = self.Space(item, None);
        let fragment = self.Fragment(item, &space);
        let margin = self.BaselineMargin(item, &space);
        baselines.StoreItemBaseline(item, axis, &fragment, margin);
    }
}

// Blink core/layout/grid/grid_item.h:325-417. Only Grid Lanes creates
// virtual items. One measurement serves all placements of the group.
#[derive(Default)]
pub(super) struct Contributions {
    min_max_contribution: MinMaxSizes,
    intrinsic_min_assuming_track_placement: LayoutUnit,
    intrinsic_min_ignoring_track_placement: LayoutUnit,
    intrinsic_min_ignoring_track_placement_unclamped: LayoutUnit,
    min_clamp_size: LayoutUnit,
    group_shared_baseline: LayoutUnit,
}

impl Contributions {
    pub fn new(group_shared_baseline: LayoutUnit) -> Self {
        Self {
            group_shared_baseline,
            ..Self::default()
        }
    }

    pub fn SharedBaseline(&self) -> LayoutUnit {
        self.group_shared_baseline
    }

    // Blink grid_lanes_layout_algorithm.cc:2233-2307. Track-dependent
    // clamping and baseline shims belong to the current candidate span.
    pub fn Size(
        &self,
        kind: GridItemContributionType,
        item: &GridItemData,
        tracks: &GridLayoutTrackCollection,
        baselines: &GridTrackBaselines,
    ) -> LayoutUnit {
        use GridItemContributionType::*;
        let axis = tracks.Direction();
        let shim = if item.IsBaselineAligned(axis) {
            baselines.GetTrackBaseline(item, axis) - self.group_shared_baseline
        } else {
            LayoutUnit::new()
        };
        let contribution = match kind {
            kForContentBasedMinimums | kForIntrinsicMaximums => self.min_max_contribution.min_size,
            kForMaxContentMinimums | kForMaxContentMaximums => self.min_max_contribution.max_size,
            kForIntrinsicMinimums
                if !item.IsSpanningAutoMinimumTrack(axis)
                    || (item.IsSpanningFlexibleTrack(axis) && item.SpanSize(axis) > 1) =>
            {
                self.intrinsic_min_assuming_track_placement
            }
            kForIntrinsicMinimums => {
                let mut content = self.intrinsic_min_ignoring_track_placement;
                let indices = item.SetIndices(axis);
                let limit = tracks.CalculateSetSpanSizeRange(indices.begin, indices.end);
                if limit != kIndefiniteSize {
                    content = ClampIntrinsicMinSize(content, self.min_clamp_size, limit);
                }
                content.max(self.intrinsic_min_ignoring_track_placement_unclamped)
            }
            kForFreeSpace => unreachable!("free space has no item contribution"),
        };
        contribution + shim
    }
}
