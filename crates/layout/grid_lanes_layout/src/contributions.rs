//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:1778-1828,
//! 1968-2307,2336-2431. Measure each group before sizing its candidate spans.
use crate::algorithm::{Base, Space};
use foundation::{kIndefiniteSize, LayoutUnit, To};
use grid_tracks::{
    contributions::{
        CalculateIntrinsicMinimumContribution, ClampIntrinsicMinSize, GetLogicalBaseline,
        GetSynthesizedLogicalBaseline, LayoutGridItemForMeasure,
    },
    groups::GridLanesItemGroups,
    items::{GridItemData, GridItemDataVirtualItemContributions, GridItems},
    track_sizing::{GridItemContributionType, SizingConstraint},
    tracks::{GridLayoutTrackCollection, GridTrackBaselines},
};
use layout_base::{
    internal::{
        baseline_utils::BaselineGroup,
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
    axis: GridTrackSizingDirection,
    containing: LogicalSize,
    constraint: SizingConstraint,
}

impl Measurement<'_> {
    // Lines 3267-3300. The stacking axis retains the available extent.
    fn Space(&self, item: &GridItemData, fixed_inline: Option<LayoutUnit>) -> ConstraintSpace {
        Space(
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
    fn Block(&self, item: &mut GridItemData, space: &ConstraintSpace) -> (LayoutUnit, LayoutUnit) {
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
        let fragment = LogicalBoxFragment::new(item.BaselineWritingDirection(self.axis), physical);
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
        if item.IsLastBaselineSpecified(self.axis) {
            margins.block_end
        } else {
            margins.block_start
        }
    }

    fn Add(&self, item: &mut GridItemData, group: &mut GridItemDataVirtualItemContributions) {
        let space = self.Space(item, None);
        let columns = self.axis == kForColumns;
        let inline = columns == item.is_parallel_with_root_grid;
        let margins = ComputeMarginsFor(&space, item.node.Style(), self.base.GetConstraintSpace());
        let margin = if columns {
            margins.InlineSum()
        } else {
            margins.BlockSum()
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
                &mut || unreachable!("subgrids are rejected during item collection"),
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

fn BaselineIndex(item: &GridItemData, axis: GridTrackSizingDirection) -> (bool, usize) {
    let indices = item.SetIndices(axis);
    let major = item.BaselineGroup(axis) == BaselineGroup::kMajor;
    (
        major,
        if major {
            indices.begin
        } else {
            indices.end - 1
        } as usize,
    )
}

pub(super) fn MeasureGroups(
    base: &Base,
    available: &LogicalSize,
    constraint: SizingConstraint,
    groups: &GridLanesItemGroups,
    items: &GridItems,
    tracks: &GridLayoutTrackCollection,
) -> GridTrackBaselines {
    let axis = tracks.Direction();
    let mut containing = *available;
    if axis == kForColumns {
        containing.inline_size = kIndefiniteSize;
    } else {
        containing.block_size = kIndefiniteSize;
    }
    let measure = Measurement {
        base,
        axis,
        containing,
        constraint,
    };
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
                let (major, index) = BaselineIndex(item, axis);
                let values = if major {
                    &mut baselines.major
                } else {
                    &mut baselines.minor
                };
                let shared = unsafe { &*item.contribution_sizes.Get() }.group_shared_baseline;
                values[index] = values[index].max(shared);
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
        let (major, index) = BaselineIndex(item, axis);
        let values = if major {
            &baselines.major
        } else {
            &baselines.minor
        };
        values[index] - sizes.group_shared_baseline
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
