//! Blink core/layout/grid_lanes/grid_lanes_gap_accumulator.cc:19-314,
//! grid_lanes_layout_algorithm.cc:382-419,604-642,1596-1645.
//! Chromium 156 grid_lanes_gap_accumulator.cc:53-63,175-230,261-273
//! also records reversed rule order and empty neighbors.
use crate::{algorithm::Base, lane_data::LaneItems, placement::RunningPositions};
use foundation::{LayoutUnit, MakeGarbageCollected};
use grid_tracks::{
    gaps::{BuildGridTrackGapData, GridTrackGapType},
    tracks::GridLayoutTrackCollection,
};
use layout_base::internal::gap::{
    gap_geometry::{
        ContainerType, GapGeometry, GapPlacementReversal, GridLanesMainGapSegmentWalker,
    },
    gap_utils::{GapSegmentState, GapSegmentStateRange},
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use layout_style::style::{grid_area::GridSpan, grid_enums::GridTrackSizingDirection::kForColumns};
use std::ops::Range;

pub(super) struct GridLanesGapAccumulator {
    spans: Vec<Range<u32>>,
    starts: Vec<LayoutUnit>,
}

impl GridLanesGapAccumulator {
    pub fn new(count: usize) -> Self {
        Self {
            spans: Vec::with_capacity(count),
            starts: Vec::with_capacity(count),
        }
    }

    // The placement index identifies a spanner on both sides of every
    // crossed boundary. Record its final span and forward start once.
    pub fn Record(&mut self, span: GridSpan, start: LayoutUnit) {
        self.spans.push(span.StartLine()..span.EndLine());
        self.starts.push(start);
    }

    pub fn Finalize(
        mut self,
        base: &mut Base,
        tracks: &GridLayoutTrackCollection,
        positions: &RunningPositions,
        extent: LayoutUnit,
        translation: Option<LayoutUnit>,
    ) {
        let reverse = base.Style().IsReverseGridLanesFillDirection();
        let mut ranges = Vec::new();
        let dense = base.Style().IsGridLanesPackDense();
        let mut lanes = LaneItems::new(
            &mut self.spans,
            reverse && !dense,
            Some(&mut ranges),
            &mut Default::default(),
        );
        // Fragmentation retains remapped spans for resumption. Gap rules
        // only walk tracks, so release those spans before building geometry.
        drop(self.spans);
        if dense {
            lanes.SortByStart(&self.starts, reverse);
        }

        let mut geometry = GapGeometry::new(ContainerType::kGridLanes);
        let grid = BuildGridTrackGapData(tracks, GridTrackGapType::kMain, &mut geometry);
        geometry.SetMainDirection(tracks.Direction());
        let columns = tracks.Direction() == kForColumns;
        let edges = base.BorderScrollbarPadding();
        let builder = &base.container_builder_;
        let (start, end) = if columns {
            (
                edges.block_start,
                builder.FragmentsTotalBlockSize() - edges.block_end,
            )
        } else {
            (edges.inline_start, builder.InlineSize() - edges.inline_end)
        };
        let reverse_tracks = base.Style().IsReverseGridLanesTrackDirection();
        if reverse_tracks || reverse {
            geometry.SetGapPlacementReversal(GapPlacementReversal::new(reverse_tracks, reverse));
        }
        let size = positions.Size();
        let origin = start + translation.unwrap_or_default();
        // Empty containers keep main gaps across their content box even
        // when content alignment was specified.
        let bounds = if translation.is_some() && !builder.Children().is_empty() {
            let low = if reverse {
                origin + extent - size
            } else {
                origin
            };
            (low, low + size)
        } else {
            (start, end.max(start + size))
        };
        if columns {
            geometry.SetInlineGapSize(tracks.GutterSize());
            geometry.SetContentInlineOffsets(grid.content_start, grid.content_end);
            geometry.SetBlockGapSize(positions.gap);
            geometry.SetContentBlockOffsets(bounds.0, bounds.1);
        } else {
            geometry.SetBlockGapSize(tracks.GutterSize());
            geometry.SetContentBlockOffsets(grid.content_start, grid.content_end);
            geometry.SetInlineGapSize(positions.gap);
            geometry.SetContentInlineOffsets(bounds.0, bounds.1);
        }

        // Expand only while emitting geometry. Empty tracks participate
        // in segment visibility, whereas collapsed tracks have no boundary.
        let mut collapsed = tracks.CollapsedTrackIndexes().iter().copied().peekable();
        let mut previous: &[u32] = &[];
        let mut group = 0;
        let mut index = 0;
        for raw in 0..tracks.EndLineOfImplicitGrid() {
            if collapsed.next_if_eq(&raw).is_some() {
                continue;
            }
            while ranges.get(group).is_some_and(|run| run.end <= raw) {
                group += 1;
            }
            let lane = if ranges.get(group).is_some_and(|run| run.start <= raw) {
                lanes.Items(group)
            } else {
                &[]
            };
            let boundary = geometry.GridAxisOffsetForLaneBoundary(index);
            // The first forward item has no preceding gutter. In reversed
            // order it is the last occupant, after all the reflected centers.
            for &item in lane
                .iter()
                .skip(usize::from(!reverse))
                .take(lane.len().saturating_sub(1))
            {
                let forward = self.starts[item as usize] - positions.gap / 2;
                let center = if reverse {
                    origin + extent - forward
                } else {
                    origin + forward
                };
                let cross = geometry.CrossGapCount();
                geometry.AddCrossGap(if columns {
                    LogicalOffset::new(boundary, center)
                } else {
                    LogicalOffset::new(center, boundary)
                });
                if index < geometry.MainGapCount() {
                    geometry
                        .MainGapAtMut(index)
                        .IncrementRangeOfCrossGapsBefore(cross);
                }
                if index > 0 {
                    geometry
                        .MainGapAtMut(index - 1)
                        .IncrementRangeOfCrossGapsAfter(cross);
                }
            }
            if index > 0 {
                RecordSegmentStates(&mut geometry, index - 1, previous, lane);
            }
            previous = lane;
            index += 1;
        }
        debug_assert_eq!(geometry.MainGapCount(), index.saturating_sub(1));
        if geometry.MainGapCount() != 0 || geometry.CrossGapCount() != 0 {
            base.container_builder_
                .SetGapGeometry(MakeGarbageCollected(geometry));
        }
    }
}

// Use the same merged intersection order as paint, including coincident
// centers. A consecutive run occupied by one spanner blocks the main rule.
fn RecordSegmentStates(geometry: &mut GapGeometry, index: u32, before: &[u32], after: &[u32]) {
    let mut walker = GridLanesMainGapSegmentWalker::new(geometry, index);
    if before.is_empty() || after.is_empty() {
        let mut state = GapSegmentState::new(GapSegmentState::kNone as u32);
        if before.is_empty() {
            state.OrAssignStatus(GapSegmentState::kEmptyBefore);
        }
        if after.is_empty() {
            state.OrAssignStatus(GapSegmentState::kEmptyAfter);
        }
        let end = std::iter::from_fn(|| walker.Next()).count() as u32;
        geometry
            .MainGapAtMut(index)
            .AddGapSegmentStateRange(&GapSegmentStateRange {
                start: 0,
                end,
                state,
            });
        return;
    }
    let mut ranges = Vec::<GapSegmentStateRange>::new();
    let mut cursor = 0;
    while let Some(segment) = walker.Next() {
        if before[segment.before_occupant_index as usize]
            == after[segment.after_occupant_index as usize]
        {
            if let Some(run) = ranges.last_mut().filter(|run| run.end == cursor) {
                run.end += 1;
            } else {
                ranges.push(GapSegmentStateRange {
                    start: cursor,
                    end: cursor + 1,
                    state: GapSegmentState::new(GapSegmentState::kBlocked as u32),
                });
            }
        }
        cursor += 1;
    }
    let gap = geometry.MainGapAtMut(index);
    for range in ranges {
        gap.AddGapSegmentStateRange(&range);
    }
}
