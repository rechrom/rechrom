//! Grid-axis track sizing. Blink core/layout/grid_lanes/grid_lanes_node.cc:14-115,
//! grid_lanes_layout_algorithm.cc:43-75,1830-1966,2595-2656,2884-2916,3020-3134.
use crate::{algorithm::Base, groups::Groups, Unsupported};
use foundation::{kIndefiniteSize, HashMap, LayoutUnit, MinimumValueForLength};
use grid_tracks::{
    contributions::NeedsAdditionalLayoutPass,
    items::GridItems,
    lanes::LaneTracks,
    lines::GridLineResolver,
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    track_style::{CalculateAutomaticRepetitions, ComputeAvailableSizes},
    tracks::{GridRangeBuilder, GridSizingTrackCollection},
};
use layout_base::internal::length_utils::{ClampIntrinsicBlockSize, ComputeBlockSizeForFragment};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_enums::GridTrackSizingDirection::{self, kForColumns, kForRows},
    grid_track_size::{GridTrackSize, GridTrackSizeHashTraits},
};

pub(super) fn Axis(size: &LogicalSize, direction: GridTrackSizingDirection) -> LayoutUnit {
    if direction == kForColumns {
        size.inline_size
    } else {
        size.block_size
    }
}

// Blink core/layout/length_utils.cc:1376-1398. Percentages resolve
// against the grid axis. 'normal' resolves to the computed font size.
pub(super) fn Tolerance(style: &ComputedStyle, available: &LogicalSize) -> LayoutUnit {
    let tolerance = style.GetFlowTolerance();
    if tolerance.IsNormal() {
        LayoutUnit::from_signed(style.GetFontDescription().ComputedPixelSize())
    } else if tolerance.IsInfinite() {
        LayoutUnit::Max()
    } else {
        MinimumValueForLength(
            tolerance.GetLength(),
            Axis(available, style.GridLanesTrackSizingDirection()).ClampIndefiniteToZero(),
        )
    }
}

pub(super) struct SizedTracks {
    pub tracks: LaneTracks,
    pub intrinsic_block_size: LayoutUnit,
}

pub(super) fn SizeTracks(
    base: &Base,
    items: &mut GridItems,
    constraint: SizingConstraint,
) -> SizedTracks {
    let style = base.Style();
    let axis = style.GridLanesTrackSizingDirection();
    let list = style.TemplateTracks(axis).GetTrackList();

    let mut available = *base.ChildAvailableSize();
    let mut min = available;
    let mut max = available;
    ComputeAvailableSizes(
        base.BorderScrollbarPadding(),
        base.Node(),
        base.GetConstraintSpace(),
        &base.container_builder_,
        &mut available,
        &mut min,
        &mut max,
    );
    let sizing = TrackSizing {
        base,
        axis,
        constraint,
    };
    // Blink grid_lanes_layout_algorithm.cc:3080-3129. A Grid Lanes
    // container has no inherited span for repeating subgrid line names.
    let repetitions = if list.HasAutoRepeater() && !list.IsSubgriddedAxis() {
        let intrinsic = list
            .HasIntrinsicSizedRepeater()
            .then(|| sizing.IntrinsicRepeatSizes(items, &available, &min));
        let count = CalculateAutomaticRepetitions(
            list,
            GridTrackSizingAlgorithm::CalculateGutterSize(style, &available, axis),
            Axis(&available, axis),
            Axis(&min, axis),
            Axis(&max, axis),
            intrinsic.as_ref(),
        );
        if count == 0 {
            Unsupported("Grid Lanes intrinsic tracks outside an automatic repetition");
        }
        count
    } else {
        0
    };
    let mut pass = sizing.Build(items, repetitions, false);
    sizing.Resolve(&mut pass, &available, &min);
    let tracks = &pass.tracks;

    // Blink grid_lanes_layout_algorithm.cc:2466-2556. Resolve percentage
    // rows, gaps and flexible rows against the first pass's used height.
    // Keep the original intrinsic height and auto-repeat count.
    // Chromium 156 grid_lanes_layout_algorithm.cc:2643-2650. Empty row
    // tracks still define grid lines but contribute no intrinsic height.
    let intrinsic_block_size = if axis == kForRows && !pass.groups.IsEmpty() {
        tracks.base.CalculateSetSpanSize()
    } else {
        LayoutUnit::new()
    };
    if axis == kForRows
        && (available.block_size == kIndefiniteSize
            || (!style.AspectRatio().IsAuto()
                && !style.IsOverflowValueScrollableBlock()
                && style.LogicalMinHeight().HasAuto()))
    {
        let space = base.GetConstraintSpace();
        let inline = base.container_builder_.InlineSize();
        available.block_size = sizing.RowContentSize(intrinsic_block_size);
        min.block_size = available.block_size;
        if NeedsAdditionalLayoutPass(
            style,
            space,
            base.Node(),
            base.BorderPadding(),
            tracks,
            inline,
        ) {
            sizing.Resolve(&mut pass, &available, &min);
        } else {
            Finalize(base, &mut pass.tracks, &available);
        }
    }
    // Translate the owned collection before sharing it with subgrids,
    // fragment continuations, position resolution and gap decoration.
    sizing.ApplyTrackReverseOverflowShift(&mut pass.tracks, intrinsic_block_size);
    // Blink grid_lanes_layout_algorithm.cc:2560-2579,2917-2977.
    // Collect only after the final geometry is known, including in Measure.
    let mut tracks = LaneTracks::new(pass.tracks.base, repetitions, pass.groups.offset);
    pass.groups.CollectBaselines(base, &available, &mut tracks);
    SizedTracks {
        tracks,
        intrinsic_block_size,
    }
}

struct TrackSizing<'a> {
    base: &'a Base,
    axis: GridTrackSizingDirection,
    constraint: SizingConstraint,
}

struct TrackPass<'a> {
    tracks: GridSizingTrackCollection,
    groups: Groups<'a>,
}

impl TrackSizing<'_> {
    fn RowContentSize(&self, intrinsic: LayoutUnit) -> LayoutUnit {
        let base = self.base;
        let edges = base.BorderScrollbarPadding();
        let intrinsic = ClampIntrinsicBlockSize(
            base.GetConstraintSpace(),
            base.Node(),
            base.GetBreakToken(),
            edges,
            intrinsic + edges.BlockSum(),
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
        (block - edges.BlockSum()).ClampNegativeToZero()
    }

    // Blink grid_lanes_layout_algorithm.cc:181-218,263-266.
    // Anchor overflowing reversed tracks to the end of the content box.
    fn ApplyTrackReverseOverflowShift(
        &self,
        tracks: &mut GridSizingTrackCollection,
        intrinsic: LayoutUnit,
    ) {
        let base = self.base;
        if self.constraint != SizingConstraint::kLayout
            || !base.Node().IsScrollContainer()
            || !base.Style().IsReverseGridLanesTrackDirection()
        {
            return;
        }
        let extent = if self.axis == kForColumns {
            base.container_builder_.InlineSize() - base.BorderScrollbarPadding().InlineSum()
        } else {
            self.RowContentSize(intrinsic)
        };
        let overflow = tracks.base.CalculateSetSpanSize() - extent;
        if overflow > LayoutUnit::default() {
            tracks.base.AdjustSetOffsets(0, -overflow);
        }
    }

    // Blink grid_lanes_node.cc:318-342, grid_lanes_layout_algorithm.cc:3020-3134.
    // One repetition estimates line-dependent spans. The trial grid then
    // covers every possible placement, including explicitly placed items.
    fn IntrinsicRepeatSizes(
        &self,
        items: &mut GridItems,
        available: &LogicalSize,
        min: &LogicalSize,
    ) -> HashMap<GridTrackSize, LayoutUnit, GridTrackSizeHashTraits> {
        let style = self.base.Style();
        let list = style.TemplateTracks(self.axis).GetTrackList();
        let resolver = GridLineResolver::for_grid_lanes(style, 1);
        let largest = items
            .DirectItems()
            .map(|item| {
                resolver
                    .ResolveGridPositionsFromStyle(item.node.Style(), self.axis)
                    .SpanSize()
            })
            .max()
            .unwrap_or(0);
        let width = list.AutoRepeatTrackCount();
        let count = 2 + largest.saturating_sub(2) / width;
        let empty = items.IsEmpty();
        let mut pass = self.Build(items, count, true);
        self.Resolve(&mut pass, available, min);

        let mut sizes = HashMap::<GridTrackSize, LayoutUnit, GridTrackSizeHashTraits>::default();
        let start = list.TrackCountBeforeAutoRepeat();
        // Blink excludes the last trial track. With no items only one
        // expansion is needed to register the zero-sized definitions.
        let end = if empty { width } else { count * width - 1 };
        for i in 0..end {
            let size = if empty {
                LayoutUnit::new()
            } else {
                let set = pass.tracks.GetSetAtConst(start + i);
                debug_assert_eq!(set.track_count, 1);
                set.GrowthLimit()
            };
            let definition = list.RepeatTrackSize(list.AutoRepeatTrackIndex(), i % width);
            sizes
                .entry(definition.clone())
                .and_modify(|v| *v = (*v).max(size))
                .or_insert(size);
        }
        sizes
    }

    fn Build<'i>(
        &self,
        items: &'i mut GridItems,
        repetitions: u32,
        intrinsic_repeat: bool,
    ) -> TrackPass<'i> {
        let axis = self.axis;
        let style = self.base.Style();
        let groups = Groups::Collect(items, style, axis, repetitions, intrinsic_repeat);
        let mut ranges = GridRangeBuilder::new(style, axis, repetitions, groups.offset);
        groups.EnsureTrackCoverage(&mut ranges);
        TrackPass {
            tracks: GridSizingTrackCollection::new(
                ranges.FinalizeRanges(intrinsic_repeat),
                axis,
                true,
            ),
            groups,
        }
    }

    fn Resolve(&self, pass: &mut TrackPass<'_>, available: &LogicalSize, min: &LogicalSize) {
        let TrackPass { tracks, groups } = pass;
        let style = self.base.Style();
        tracks.BuildSets(style, available);
        if tracks.base.HasNonDefiniteTrack() {
            let algorithm = GridTrackSizingAlgorithm::new(style, available, min, self.constraint);
            // Definite tracks need only the range boundaries. Percentage
            // rows can resolve twice using the same virtual items.
            let edges = self.base.BorderScrollbarPadding();
            tracks.CacheInitializedSetsGeometry(if self.axis == kForColumns {
                edges.inline_start
            } else {
                edges.block_start
            });
            groups.ComputeUsedTrackSizes(self.base, available, self.constraint, &algorithm, tracks);
        }
        if !groups.intrinsic_repeat {
            Finalize(self.base, tracks, available);
        }
    }
}

fn Finalize(base: &Base, tracks: &mut GridSizingTrackCollection, available: &LogicalSize) {
    let first = GridTrackSizingAlgorithm::ComputeFirstSetGeometry(
        tracks,
        base.Style(),
        available,
        base.BorderScrollbarPadding(),
    );
    tracks.FinalizeSetsGeometry(first.start_offset, first.gutter_size);
}
