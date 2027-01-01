use crate::track_sizing::GridTrackSizingAlgorithm;
use crate::tracks::{GridRangeBuilder, GridSizingTrackCollection};
use foundation::kIndefiniteSize;
use foundation::{HashMap, LayoutUnit, MinimumValueForLength};
use layout_base::{
    box_fragment_builder::BoxFragmentBuilder,
    internal::{
        block_node::BlockNode,
        constraint_space::ConstraintSpace,
        length_utils::{
            ComputeInitialMinMaxBlockSizes, ComputeMinMaxInlineSizes, FitContentMode,
            TransferredSizesMode,
        },
        min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
    },
};
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_enums::GridTrackSizingDirection::{self, *},
};
use layout_style::style::{
    grid_track_list::{GridTrackList, GridTrackRepeatType},
    grid_track_size::{GridTrackSize, GridTrackSizeHashTraits},
};

impl<'a> GridRangeBuilder<'a> {
    // cpp: layoutng_grid/grid_track_collection_style.cc:10-41
    pub fn new(
        style: &'a ComputedStyle,
        direction: GridTrackSizingDirection,
        repetitions: u32,
        offset: u32,
    ) -> Self {
        let mut builder = Self::new_from_tracks(
            style.TemplateTracks(direction).GetTrackList(),
            style.AutoTracks(direction),
            repetitions,
            offset,
        );
        let mut named_end = offset;
        let areas = style.GridTemplateAreas().Get();
        if !areas.is_null() {
            named_end = named_end.wrapping_add(if direction == kForColumns {
                unsafe { &*areas }.column_count
            } else {
                unsafe { &*areas }.row_count
            });
        }
        builder.EnsureNamedAreaCoverage(named_end);
        builder
    }
}

impl GridSizingTrackCollection {
    // cpp: layoutng_grid/grid_track_collection_style.cc:43-58
    pub fn BuildSets(&mut self, style: &ComputedStyle, available: &LogicalSize) {
        let direction = self.base.Direction();
        self.base.gutter_size_ =
            GridTrackSizingAlgorithm::CalculateGutterSize(style, available, direction);
        let size = if direction == kForColumns {
            available.inline_size
        } else {
            available.block_size
        };
        self.BuildSetsFromLists(
            style.TemplateTracks(direction).GetTrackList(),
            style.AutoTracks(direction),
            style.IsDisplayGridLanes(),
            size == kIndefiniteSize,
        );
        self.InitializeSets(size);
    }
}

// cpp: layoutng_grid/grid_layout_utils.cc:295-341
pub fn ComputeAvailableSizes(
    bsp: &BoxStrut,
    node: &BlockNode,
    space: &ConstraintSpace,
    builder: &BoxFragmentBuilder,
    available: &mut LogicalSize,
    min: &mut LogicalSize,
    max: &mut LogicalSize,
) {
    if available.inline_size == kIndefiniteSize {
        let sum = bsp.InlineSum();
        let sizes = ComputeMinMaxInlineSizes(
            space,
            node,
            builder.BorderPadding(),
            None,
            &|_| {
                MinMaxSizesResult::new(
                    MinMaxSizes {
                        min_size: kIndefiniteSize,
                        max_size: kIndefiniteSize,
                    },
                    false,
                )
            },
            TransferredSizesMode::kNormal,
            FitContentMode::kNormal,
            kIndefiniteSize,
        );
        min.inline_size = (sizes.min_size - sum).ClampNegativeToZero();
        max.inline_size = if sizes.max_size == LayoutUnit::Max() {
            sizes.max_size
        } else {
            (sizes.max_size - sum).ClampNegativeToZero()
        };
    }
    if available.block_size == kIndefiniteSize {
        let sum = bsp.BlockSum();
        let sizes =
            ComputeInitialMinMaxBlockSizes(space, node, builder.BorderPadding(), kIndefiniteSize);
        min.block_size = (sizes.min_size - sum).ClampNegativeToZero();
        max.block_size = if sizes.max_size == LayoutUnit::Max() {
            sizes.max_size
        } else {
            (sizes.max_size - sum).ClampNegativeToZero()
        };
    }
}
// cpp: layoutng_grid/grid_layout_utils.cc:343-460
pub fn CalculateAutomaticRepetitions(
    tracks: &GridTrackList,
    gutter: LayoutUnit,
    mut available: LayoutUnit,
    min: LayoutUnit,
    mut max: LayoutUnit,
    intrinsic: Option<&HashMap<GridTrackSize, LayoutUnit, GridTrackSizeHashTraits>>,
) -> u32 {
    debug_assert!(tracks.HasAutoRepeater());
    if available == kIndefiniteSize {
        available = min;
    } else {
        max = available;
    }
    let mut auto_size = LayoutUnit::default();
    let mut non_auto = LayoutUnit::default();
    for repeat in 0..tracks.RepeaterCount() {
        let auto = matches!(
            tracks.RepeatType(repeat),
            GridTrackRepeatType::kAutoFill | GridTrackRepeatType::kAutoFit
        );
        let mut repeat_size = LayoutUnit::default();
        for i in 0..tracks.RepeatSize(repeat) {
            let size = tracks.RepeatTrackSize(repeat, i);
            let is_intrinsic = size.IsTrackDefinitionIntrinsic();
            let min = size
                .HasFixedMinTrackBreadth()
                .then(|| MinimumValueForLength(size.MinTrackBreadth(), available));
            let max = size
                .HasFixedMaxTrackBreadth()
                .then(|| MinimumValueForLength(size.MaxTrackBreadth(), available));
            let mut contribution = if is_intrinsic {
                // A trial pass only supplies sizes for definitions in the
                // auto-repeat. An unresolved definition still has no count.
                let Some(&size) = intrinsic.and_then(|sizes| sizes.get(size)) else {
                    return 0;
                };
                size
            } else {
                match (min, max) {
                    (Some(a), Some(b)) => a.max(b),
                    (Some(a), None) | (None, Some(a)) => a,
                    _ => LayoutUnit::default(),
                }
            };
            if auto {
                contribution = contribution.max(LayoutUnit::from_signed(1));
            }
            repeat_size += contribution + gutter;
        }
        if !auto {
            non_auto += repeat_size * tracks.RepeatCount(repeat, 0);
        } else {
            debug_assert_eq!(auto_size, LayoutUnit::default());
            auto_size = repeat_size;
        }
    }
    debug_assert!(auto_size > LayoutUnit::default());
    non_auto -= gutter;
    let count = if max != LayoutUnit::Max() {
        ((max - non_auto) / auto_size).Floor()
    } else {
        ((available - non_auto) / auto_size).Ceil()
    };
    if count <= 0 {
        1
    } else {
        count as u32
    }
}
