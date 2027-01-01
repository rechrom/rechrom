//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:1778-1828,
//! 1968-2307,2336-2431. Measure each group before sizing its candidate spans.
use crate::{algorithm::Base, space::ChildSpace};
use foundation::{kIndefiniteSize, LayoutUnit, Member, To};
use grid_tracks::{
    contributions::{
        CalculateIntrinsicMinimumContribution, ClampIntrinsicMinSize, GetLogicalBaseline,
        GetSynthesizedLogicalBaseline, LayoutGridItemForMeasure,
    },
    groups::GridLanesItemGroups,
    items::{
        GridItemData, GridItemDataComputeSetIndicesProvider, GridItemDataVirtualItemContributions,
        GridItems,
    },
    track_sizing::{GridItemContributionType, SizingConstraint},
    tracks::{GridLayoutTrackCollection, GridTrackBaselines},
};
use layout_base::{
    internal::{
        constraint_space::{ConstraintSpace, LayoutResultCacheSlot},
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

struct Measurement<'a> {
    base: &'a Base,
    extra_margins: &'a crate::sizing::SubgridMargins,
    axis: GridTrackSizingDirection,
    containing: LogicalSize,
    constraint: SizingConstraint,
}

impl<'a> Measurement<'a> {
    fn new(
        base: &'a Base,
        available: &LogicalSize,
        constraint: SizingConstraint,
        extra_margins: &'a crate::sizing::SubgridMargins,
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
            extra_margins,
            axis,
            containing,
            constraint,
        }
    }

    // Lines 3267-3300. The stacking axis retains the available extent.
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
        let margin = item.BaselineMargin(self.axis, &margins);
        if item.is_subgridded_to_parent_grid {
            margin + self.extra_margins[&std::ptr::from_ref(item)].baseline
        } else {
            margin
        }
    }

    fn Add(&self, item: &mut GridItemData, group: &mut GridItemDataVirtualItemContributions) {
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
        let margin = if item.is_subgridded_to_parent_grid {
            margin + self.extra_margins[&std::ptr::from_ref(item)].contribution
        } else {
            margin
        };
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
                &mut || sizes.min_size,
                &mut || sizes.max_size,
                &mut Default::default,
                &space,
                item,
                clamp,
            ))
        };
        let mut clamp = false;
        let automatic = minimum(true, &mut clamp);
        debug_assert!(!clamp);
        let intrinsic = minimum(false, &mut clamp);
        group.EncompassContributionSize(MinMaxSizes {
            min_size: outer(sizes.min_size),
            max_size: outer(sizes.max_size),
        });
        group.EncompassIntrinsicMinAssumingTrackPlacement(automatic);
        if clamp {
            group.EncompassIntrinsicMinIgnoringTrackPlacement(intrinsic);
            let edges =
                ComputeBorders(&space, &item.node) + ComputePadding(&space, item.node.Style());
            let sum = if inline {
                edges.InlineSum()
            } else {
                edges.BlockSum()
            };
            group.EncompassMinClampSize(margin + sum + shim);
        } else {
            group.EncompassIntrinsicMinIgnoringTrackPlacementUnclamped(intrinsic);
        }
    }
}

// Blink grid_lanes_layout_algorithm.cc:1662-1701 and grid_lanes_node.cc:283-309.
// Projected items share the track table but never advance running positions.
pub(super) fn StoreSubgriddedItemBaselines(
    base: &Base,
    available: &LogicalSize,
    tracks: &grid_tracks::lanes::LaneTracks,
    items: &[Member<GridItemData>],
    extra_margins: &crate::sizing::SubgridMargins,
    baselines: &mut GridTrackBaselines,
) {
    let axis = tracks.Direction();
    let measure = Measurement::new(
        base,
        available,
        SizingConstraint::kLayout,
        extra_margins,
        axis,
    );
    for member in items {
        let item = unsafe { &mut *member.Get() };
        let span = item.Span(axis);
        if span.IsIndefinite() {
            let span = tracks.InitialSubgridSpan(span.SpanSize());
            item.resolved_position.SetSpan(&span, axis);
        }
        GridItemDataComputeSetIndicesProvider(item, tracks);
        let space = measure.Space(item, None);
        let fragment = measure.Fragment(item, &space);
        let extra = measure.BaselineMargin(item, &space);
        baselines.StoreItemBaseline(item, axis, &fragment, extra);
    }
}

pub(super) fn MeasureGroups(
    base: &Base,
    available: &LogicalSize,
    constraint: SizingConstraint,
    groups: &GridLanesItemGroups,
    extra_margins: &crate::sizing::SubgridMargins,
    items: &GridItems,
    tracks: &GridLayoutTrackCollection,
) -> GridTrackBaselines {
    let axis = tracks.Direction();
    let measure = Measurement::new(base, available, constraint, extra_margins, axis);
    let mut baselines = GridTrackBaselines::default();
    for group in groups {
        let group = unsafe { &*group.Get() };
        let sizes = unsafe { &mut *group.contribution_sizes.Get() };
        *sizes = GridItemDataVirtualItemContributions::default();
        let mut shared = LayoutUnit::Min();
        if group.properties.GetBaselineGroup().is_some() {
            if baselines.major.is_empty() {
                baselines.Reset(tracks.GetSetCount());
            }
            for member in &group.items {
                let item = unsafe { &mut *member.Get() };
                if item.MustConsiderGridItemsForSizing(axis) {
                    continue;
                }
                let space = measure.Space(item, None);
                let (_, baseline) = measure.Block(item, &space);
                shared = shared.max(baseline + measure.BaselineMargin(item, &space));
            }
        }
        sizes.SetSharedBaseline(shared);
        for member in &group.items {
            measure.Add(unsafe { &mut *member.Get() }, sizes);
        }
    }
    // Lines 2207-2230. The track's baseline can be shared by multiple
    // groups. These baselines are only used for sizing, never placement.
    if !baselines.major.is_empty() {
        for index in 0..items.Size() {
            let item = items.AtConst(index);
            if item.IsBaselineAligned(axis) {
                let shared = unsafe { &*item.contribution_sizes.Get() }.group_shared_baseline;
                baselines.SetTrackBaseline(item, axis, shared);
            }
        }
    }
    baselines
}

// Lines 2233-2307. Contributions are shared by all positions of a group.
// Track-dependent clamping and baseline shims belong to the current span.
pub(super) fn ContributionSize(
    kind: GridItemContributionType,
    item: &GridItemData,
    tracks: &GridLayoutTrackCollection,
    baselines: &GridTrackBaselines,
) -> LayoutUnit {
    use GridItemContributionType::*;
    let axis = tracks.Direction();
    let sizes = unsafe { &*item.contribution_sizes.Get() };
    let shim = if item.IsBaselineAligned(axis) {
        baselines.GetTrackBaseline(item, axis) - sizes.group_shared_baseline
    } else {
        LayoutUnit::new()
    };
    let contribution = match kind {
        kForContentBasedMinimums | kForIntrinsicMaximums => sizes.min_max_contribution.min_size,
        kForMaxContentMinimums | kForMaxContentMaximums => sizes.min_max_contribution.max_size,
        kForIntrinsicMinimums
            if !item.IsSpanningAutoMinimumTrack(axis)
                || (item.IsSpanningFlexibleTrack(axis) && item.SpanSize(axis) > 1) =>
        {
            sizes.intrinsic_min_assuming_track_placement
        }
        kForIntrinsicMinimums => {
            let mut content = sizes.intrinsic_min_ignoring_track_placement;
            let indices = item.SetIndices(axis);
            let limit = tracks.CalculateSetSpanSizeRange(indices.begin, indices.end);
            if limit != kIndefiniteSize {
                content = ClampIntrinsicMinSize(content, sizes.min_clamp_size, limit);
            }
            content.max(sizes.intrinsic_min_ignoring_track_placement_unclamped)
        }
        kForFreeSpace => unreachable!("free space has no item contribution"),
    };
    contribution + shim
}
