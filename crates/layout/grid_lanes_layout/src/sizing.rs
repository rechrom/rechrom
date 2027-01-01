//! Grid-axis track sizing. Blink core/layout/grid_lanes/grid_lanes_node.cc:14-115,
//! grid_lanes_layout_algorithm.cc:43-75,1830-1966,2595-2656,2884-2916.
use crate::{algorithm::Base, Unsupported};
use foundation::{LayoutUnit, MinimumValueForLength};
use grid_tracks::{
    items::{GridItemData, GridItems},
    lines::GridLineResolver,
    track_sizing::{GridTrackSizingAlgorithm, SizingConstraint},
    track_style::{
        CalculateAutomaticRepetitions, ComputeAvailableSizes, GridRangeBuilderNew,
        GridSizingTrackCollectionBuildSets,
    },
    tracks::GridSizingTrackCollection,
};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_enums::GridTrackSizingDirection::{self, kForColumns},
    grid_track_list::GridTrackRepeatType,
};
use std::collections::BTreeSet;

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

pub(super) fn SizeTracks(
    base: &Base,
    items: &mut [GridItemData],
    constraint: SizingConstraint,
) -> GridSizingTrackCollection {
    let style = base.Style();
    let axis = style.GridLanesTrackSizingDirection();
    let list = style.TemplateTracks(axis).GetTrackList();
    if list.IsSubgriddedAxis() {
        Unsupported("Grid Lanes inherited tracks");
    }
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
    let repetitions = if list.HasAutoRepeater() {
        if (0..list.RepeaterCount()).any(|i| list.RepeatType(i) == GridTrackRepeatType::kAutoFit) {
            Unsupported("Grid Lanes auto-fit");
        }
        let gap = GridTrackSizingAlgorithm::CalculateGutterSize(style, &available, axis);
        let count = CalculateAutomaticRepetitions(
            list,
            gap,
            Axis(&available, axis),
            Axis(&min, axis),
            Axis(&max, axis),
            None,
        );
        if count == 0 {
            Unsupported("Grid Lanes intrinsic repetitions");
        }
        count
    } else {
        0
    };
    let resolver = GridLineResolver::for_grid_lanes(style, repetitions);
    let mut offset = 0;
    for item in items.iter_mut() {
        let span = resolver.ResolveGridPositionsFromStyle(item.node.Style(), axis);
        item.is_auto_placed = span.IsIndefinite();
        if !item.is_auto_placed {
            offset = offset.max((-span.UntranslatedStartLine()).max(0) as u32);
        }
        item.resolved_position.SetSpan(&span, axis);
    }

    // A definite track does not need a contribution from its contents.
    // Only the boundaries of the virtual items are needed. Identical
    // spans share one range, including each possible auto placement.
    let mut count = offset + resolver.ExplicitGridTrackCount(axis);
    let mut spans = BTreeSet::new();
    for item in items {
        let span = item.MaybeTranslateSpan(offset, axis);
        let start = (!span.IsIndefinite()).then(|| span.StartLine());
        count = count.max(start.unwrap_or_default() + span.SpanSize());
        spans.insert((start, span.SpanSize()));
    }
    let mut ranges = GridRangeBuilderNew(style, axis, repetitions, offset);
    for (start, width) in spans {
        for line in start.unwrap_or(0)..=start.unwrap_or(count - width) {
            ranges.EnsureUncachedTrackCoverage(line, width);
        }
    }
    let mut tracks = GridSizingTrackCollection::new(ranges.FinalizeRanges(false), axis, true);
    GridSizingTrackCollectionBuildSets(&mut tracks, style, &available);
    if tracks.base.HasIntrinsicTrack() || tracks.base.HasFlexibleTrack() {
        Unsupported("Grid Lanes content-dependent tracks");
    }
    GridTrackSizingAlgorithm::new(style, &available, &min, constraint).ComputeUsedTrackSizes(
        &mut |_, _| unreachable!("definite tracks need no intrinsic contribution"),
        &mut tracks,
        &mut GridItems::default(),
        false,
    );
    let first = GridTrackSizingAlgorithm::ComputeFirstSetGeometry(
        &tracks,
        style,
        &available,
        base.BorderScrollbarPadding(),
    );
    tracks.FinalizeSetsGeometry(first.start_offset, first.gutter_size);
    tracks
}
