//! Track centers for ordinary Grid and Grid Lanes.
//! Blink core/layout/grid/grid_layout_utils.cc:28-101.
use crate::tracks::{GridLayoutTrackCollection, PropertyId};
use foundation::LayoutUnit;
use layout_base::internal::gap::gap_geometry::GapGeometry;
use layout_geometry::geometry::logical_offset::LogicalOffset;

#[derive(Clone, Copy)]
pub struct GridTrackGap {
    pub line_index: u32,
    pub center_offset: LayoutUnit,
}
#[derive(Default)]
pub struct GridTrackGapData {
    pub gaps: Vec<GridTrackGap>,
    pub content_start: LayoutUnit,
    pub content_end: LayoutUnit,
    pub track_count: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GridTrackGapType {
    kMain,
    kCross,
}

pub fn BuildGridTrackGapData(
    tracks: &GridLayoutTrackCollection,
    kind: GridTrackGapType,
    geometry: &mut GapGeometry,
) -> GridTrackGapData {
    let positions = tracks.ComputeExpandedPositions();
    let mut data = GridTrackGapData {
        track_count: positions.len() as u32 - 1,
        ..Default::default()
    };
    if !tracks.HasNonCollapsedLine() {
        return data;
    }
    data.content_start = positions[0];
    data.content_end = *positions.last().unwrap();
    let hint = data.track_count.saturating_sub(1);
    data.gaps.reserve(hint as usize);
    if kind == GridTrackGapType::kMain {
        geometry.ReserveMainGaps(hint);
    } else {
        geometry.ReserveCrossGaps(hint);
    }
    let first = tracks.FirstNonCollapsedLineIndex();
    let gutter = tracks.GutterSize();
    for range in 0..tracks.RangeCount() {
        if tracks
            .RangeProperties(range)
            .HasProperty(PropertyId::kIsCollapsed)
        {
            continue;
        }
        let start = tracks.RangeStartLine(range);
        let end = start + tracks.RangeTrackCount(range);
        let mut line = start;
        if start == first {
            line += 1;
        }
        while line < end {
            let center = LayoutUnit::from_f32(positions[line as usize] - gutter / 2.0f32);
            data.gaps.push(GridTrackGap {
                line_index: line,
                center_offset: center,
            });
            if kind == GridTrackGapType::kMain {
                geometry.AddMainGap(center);
            } else {
                geometry.AddCrossGap(LogicalOffset::new(center, LayoutUnit::default()));
            }
            line += 1;
        }
    }
    assert_eq!(
        data.gaps.len() as u32,
        if kind == GridTrackGapType::kMain {
            geometry.MainGapCount()
        } else {
            geometry.CrossGapCount()
        }
    );
    data
}
