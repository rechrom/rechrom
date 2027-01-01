//! Final track geometry and the corresponding subgrid slices.
pub use crate::ranges::{
    GridRange, GridRangeBuilder, GridRangeVector, PropertyId, TrackSpanProperties,
};
pub use crate::sets::{GridSet, GridSizingTrackCollection};
use foundation::{kIndefiniteSize, LayoutUnit, Vector, Visitor};
use layout_base::internal::layout_object_factory_set::GridTrackMetrics;
use layout_style::style::grid_enums::GridTrackSizingDirection;

pub use crate::baselines::GridTrackBaselines;
pub use crate::subgrid::SubgridAxis;

// cpp: layoutng/internal/grid_track_collection.h:185-190
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetGeometry {
    pub offset: LayoutUnit,
    pub track_count: u32,
}

impl SetGeometry {
    pub fn new(offset: LayoutUnit, track_count: u32) -> Self {
        Self {
            offset,
            track_count,
        }
    }
}

// The C++ virtual IsForSizing() is retained as an explicit discriminant in
// the base-first Rust record, so calls through a base pointer dispatch to the
// sizing override without inventing an aliased trait-object reference.
// cpp: layoutng/internal/grid_track_collection.h:182-342
#[repr(C)]
pub struct GridLayoutTrackCollection {
    pub is_for_sizing_: bool,
    pub gutter_size_: LayoutUnit,
    pub ranges_: GridRangeVector,
    pub properties_: TrackSpanProperties,
    pub sets_geometry_: Vector<SetGeometry>,
    pub track_direction_: GridTrackSizingDirection,
    pub last_indefinite_index_: Vector<u32>,
    pub accumulated_gutter_size_delta_: LayoutUnit,
    pub accumulated_start_extra_margin_: LayoutUnit,
    pub accumulated_end_extra_margin_: LayoutUnit,
    pub collapsed_track_indexes_: Vector<u32>,
}

impl GridLayoutTrackCollection {
    // cpp: layoutng/internal/grid_track_collection.h:193-194
    pub fn new(track_direction: GridTrackSizingDirection) -> Self {
        Self {
            is_for_sizing_: false,
            gutter_size_: LayoutUnit::default(),
            ranges_: Vector::default(),
            properties_: TrackSpanProperties::default(),
            sets_geometry_: Vector::default(),
            track_direction_: track_direction,
            last_indefinite_index_: Vector::default(),
            accumulated_gutter_size_delta_: LayoutUnit::default(),
            accumulated_start_extra_margin_: LayoutUnit::default(),
            accumulated_end_extra_margin_: LayoutUnit::default(),
            collapsed_track_indexes_: Vector::default(),
        }
    }

    // cpp: layoutng/internal/grid_track_collection.h:199-199
    pub fn IsForSizing(&self) -> bool {
        self.is_for_sizing_
    }

    // cpp: layoutng/internal/grid_track_collection.h:217-217
    pub fn RangeCount(&self) -> u32 {
        self.ranges_.len() as u32
    }

    // cpp: layoutng/internal/grid_track_collection.h:218-249
    // cpp: layoutng_grid/grid_track_collection.cc:453-457
    pub fn RangeStartLine(&self, i: u32) -> u32 {
        self.ranges_[i as usize].start_line
    }

    // cpp: layoutng_grid/grid_track_collection.cc:459-463
    pub fn RangeTrackCount(&self, i: u32) -> u32 {
        self.ranges_[i as usize].track_count
    }

    // cpp: layoutng_grid/grid_track_collection.cc:21-23
    pub fn RangeEndLine(&self, index: u32) -> u32 {
        self.RangeStartLine(index)
            .wrapping_add(self.RangeTrackCount(index))
    }

    // cpp: layoutng_grid/grid_track_collection.cc:25-48
    pub fn RangeIndexFromGridLine(&self, line: u32) -> u32 {
        let mut upper = self.RangeCount();
        debug_assert!(upper > 0);
        debug_assert!(
            line < self
                .RangeStartLine(upper - 1)
                .wrapping_add(self.RangeTrackCount(upper - 1))
        );
        let mut lower = 0;
        while lower < upper {
            let center = lower.wrapping_add(upper) >> 1;
            let start = self.RangeStartLine(center);
            if line < start {
                upper = center;
            } else if line < start.wrapping_add(self.RangeTrackCount(center)) {
                return center;
            } else {
                lower = center + 1;
            }
        }
        lower
    }

    // cpp: layoutng_grid/grid_track_collection.cc:465-469
    pub fn RangeSetCount(&self, i: u32) -> u32 {
        self.ranges_[i as usize].set_count
    }

    // cpp: layoutng_grid/grid_track_collection.cc:471-475
    pub fn RangeBeginSetIndex(&self, i: u32) -> u32 {
        self.ranges_[i as usize].begin_set_index
    }

    // cpp: layoutng_grid/grid_track_collection.cc:477-481
    pub fn RangeProperties(&self, i: u32) -> TrackSpanProperties {
        self.ranges_[i as usize].properties
    }

    // cpp: layoutng_grid/grid_track_collection.cc:483-488
    pub fn EndLineOfImplicitGrid(&self) -> u32 {
        self.ranges_
            .last()
            .map_or(0, |r| r.start_line.wrapping_add(r.track_count))
    }

    // cpp: layoutng_grid/grid_track_collection.cc:490-494
    pub fn IsGridLineWithinImplicitGrid(&self, line: u32) -> bool {
        debug_assert_ne!(line, u32::MAX);
        line <= self.EndLineOfImplicitGrid()
    }

    // cpp: layoutng_grid/grid_track_collection.cc:496-501
    pub fn GetSetCount(&self) -> u32 {
        self.ranges_
            .last()
            .map_or(0, |r| r.begin_set_index.wrapping_add(r.set_count))
    }

    // cpp: layoutng_grid/grid_track_collection.cc:503-506
    pub fn GetSetOffset(&self, i: u32) -> LayoutUnit {
        self.sets_geometry_[i as usize].offset
    }

    // cpp: layoutng_grid/grid_track_collection.cc:508-512
    pub fn GetSetTrackCount(&self, i: u32) -> u32 {
        self.sets_geometry_[i as usize + 1].track_count
    }

    // cpp: layoutng_grid/grid_track_collection.cc:514-518
    pub fn StartExtraMargin(&self, i: u32) -> LayoutUnit {
        if i != 0 {
            self.accumulated_gutter_size_delta_ / 2
        } else {
            self.accumulated_start_extra_margin_
        }
    }

    pub fn StartExtraMarginDefault(&self) -> LayoutUnit {
        self.StartExtraMargin(0)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:520-525
    pub fn EndExtraMargin(&self, i: u32) -> LayoutUnit {
        if (i as usize) < self.sets_geometry_.len() - 1 {
            self.accumulated_gutter_size_delta_ / 2
        } else {
            self.accumulated_end_extra_margin_
        }
    }

    pub fn EndExtraMarginDefault(&self) -> LayoutUnit {
        self.EndExtraMargin(u32::MAX)
    }

    // cpp: layoutng/internal/grid_track_collection.h:252-254
    pub fn AccumulatedGutterSizeDelta(&self) -> LayoutUnit {
        self.accumulated_gutter_size_delta_
    }

    // cpp: layoutng/internal/grid_track_collection.h:258-288
    // cpp: layoutng_grid/grid_track_collection.cc:527-531
    pub fn AdjustSingleSetOffset(&mut self, i: u32, delta: LayoutUnit) {
        self.sets_geometry_[i as usize].offset += delta;
    }

    // cpp: layoutng_grid/grid_track_collection.cc:533-539
    pub fn AdjustSetOffsets(&mut self, i: u32, delta: LayoutUnit) {
        debug_assert!((i as usize) < self.sets_geometry_.len());
        for index in i as usize..self.sets_geometry_.len() {
            self.AdjustSingleSetOffset(index as u32, delta);
        }
    }

    // cpp: layoutng_grid/grid_track_collection.cc:541-543
    pub fn CalculateSetSpanSize(&self) -> LayoutUnit {
        self.CalculateSetSpanSizeRange(0, self.GetSetCount())
    }

    // cpp: layoutng_grid/grid_track_collection.cc:545-563
    pub fn CalculateSetSpanSizeRange(&self, begin: u32, end: u32) -> LayoutUnit {
        debug_assert!(begin <= end);
        debug_assert!((end as usize) < self.sets_geometry_.len());
        if begin == end {
            return LayoutUnit::default();
        }
        if self.IsSpanningIndefiniteSet(begin, end) {
            return kIndefiniteSize;
        }
        (self.GetSetOffset(end) - self.gutter_size_ - self.GetSetOffset(begin))
            .ClampNegativeToZero()
    }

    // cpp: layoutng/internal/grid_track_collection.h:290-291
    pub fn Direction(&self) -> GridTrackSizingDirection {
        self.track_direction_
    }

    pub fn GutterSize(&self) -> LayoutUnit {
        self.gutter_size_
    }

    // cpp: layoutng/internal/grid_track_collection.h:293-298
    // cpp: layoutng_grid/grid_track_collection.cc:884-886
    pub fn HasFlexibleTrack(&self) -> bool {
        self.properties_.HasProperty(PropertyId::kHasFlexibleTrack)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:888-890
    pub fn HasIntrinsicTrack(&self) -> bool {
        self.properties_.HasProperty(PropertyId::kHasIntrinsicTrack)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:892-894
    pub fn HasNonDefiniteTrack(&self) -> bool {
        self.properties_
            .HasProperty(PropertyId::kHasNonDefiniteTrack)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:896-899
    pub fn IsDependentOnAvailableSize(&self) -> bool {
        self.properties_
            .HasProperty(PropertyId::kIsDependentOnAvailableSize)
    }

    // cpp: layoutng/internal/grid_track_collection.h:300-302
    pub fn HasNonCollapsedLine(&self) -> bool {
        self.FirstNonCollapsedLineIndex() != u32::MAX
    }

    // cpp: layoutng/internal/grid_track_collection.h:299
    // cpp: layoutng_grid/grid_track_collection.cc:901-911
    pub fn FirstNonCollapsedLineIndex(&self) -> u32 {
        self.ranges_.first().map_or(u32::MAX, |r| {
            if r.IsCollapsed() {
                r.start_line + r.track_count
            } else {
                r.start_line
            }
        })
    }

    // cpp: layoutng/internal/grid_track_collection.h:294-294
    // cpp: layoutng_grid/grid_track_collection.cc:913-916
    pub fn HasIndefiniteSet(&self) -> bool {
        self.last_indefinite_index_
            .last()
            .is_some_and(|&i| i != u32::MAX)
    }

    // cpp: layoutng/internal/grid_track_collection.h:304-306
    pub fn CollapsedTrackIndexes(&self) -> &Vector<u32> {
        &self.collapsed_track_indexes_
    }

    // cpp: layoutng/internal/grid_track_collection.h:308
    pub fn Trace(&self, _visitor: &mut Visitor) {}

    // cpp: layoutng/internal/grid_track_collection.h:316-317
    // cpp: layoutng_grid/grid_track_collection.cc:565-579
    pub fn IsSpanningIndefiniteSet(&self, begin: u32, end: u32) -> bool {
        if self.last_indefinite_index_.is_empty() {
            return false;
        }
        debug_assert!(begin < end);
        let last = self.last_indefinite_index_[end as usize];
        last != u32::MAX && begin <= last
    }
}

// cpp: layoutng/internal/grid_track_collection.h:203-214
impl PartialEq for GridLayoutTrackCollection {
    fn eq(&self, other: &Self) -> bool {
        self.gutter_size_ == other.gutter_size_
            && self.track_direction_ == other.track_direction_
            && self.accumulated_gutter_size_delta_ == other.accumulated_gutter_size_delta_
            && self.accumulated_start_extra_margin_ == other.accumulated_start_extra_margin_
            && self.accumulated_end_extra_margin_ == other.accumulated_end_extra_margin_
            && self.last_indefinite_index_ == other.last_indefinite_index_
            && self.ranges_ == other.ranges_
            && self.sets_geometry_ == other.sets_geometry_
    }
}

impl GridLayoutTrackCollection {
    // Blink layout_grid.cc:288-365. CSSOM asks for the count and then
    // individual sizes. Find just the requested entry in the repeated
    // sequence instead of allocating and expanding all tracks per read.
    pub fn TrackMetricsForComputedStyle(
        &self,
        index: Option<usize>,
    ) -> GridTrackMetrics {
        use layout_style::style::grid_area::K_GRID_MAX_TRACKS;
        let count = (self.EndLineOfImplicitGrid() as usize).min(K_GRID_MAX_TRACKS as usize);
        let size = index.filter(|&i| i < count).map(|i| {
            let line = i as u32;
            let range = self.RangeIndexFromGridLine(line);
            let sets = self.RangeSetCount(range);
            if sets == 0 {
                return LayoutUnit::default();
            }
            let offset = (line - self.RangeStartLine(range)) % sets;
            self.TrackSizeForSet(self.RangeBeginSetIndex(range) + offset)
        });
        GridTrackMetrics { count, size }
    }

    fn TrackSizeForSet(&self, index: u32) -> LayoutUnit {
        let size = self.GetSetOffset(index + 1) - self.GetSetOffset(index);
        let count = self.GetSetTrackCount(index);
        debug_assert!(size >= LayoutUnit::default());
        debug_assert!(count > 0);
        (size - self.GutterSize() * count).ClampNegativeToZero() / count
    }

    // cpp: layoutng_grid/layout_grid.cc:331-365
    pub fn ComputeTrackSizeRepeaterForRange(&self, index: u32) -> Vec<LayoutUnit> {
        let count = self.RangeSetCount(index);
        if count == 0 {
            return vec![LayoutUnit::default()];
        }
        let begin = self.RangeBeginSetIndex(index);
        (begin..begin + count).map(|i| self.TrackSizeForSet(i)).collect()
    }
    // cpp: layoutng_grid/layout_grid.cc:368-409
    pub fn ComputeExpandedPositions(&self) -> Vec<LayoutUnit> {
        let mut positions = Vec::with_capacity(
            self.EndLineOfImplicitGrid().wrapping_add(1).min(10_000_001) as usize,
        );
        let mut offset = self.GetSetOffset(0);
        positions.push(offset);
        let mut last_gutter = LayoutUnit::default();
        'build: for i in 0..self.RangeCount() {
            let sizes = self.ComputeTrackSizeRepeaterForRange(i);
            last_gutter = if self.RangeSetCount(i) != 0 {
                self.GutterSize()
            } else {
                LayoutUnit::default()
            };
            for j in 0..self.RangeTrackCount(i) {
                offset += sizes[j as usize % sizes.len()] + last_gutter;
                positions.push(offset);
                debug_assert!(positions.len() <= 10_000_001);
                if positions.len() == 10_000_001 {
                    break 'build;
                }
            }
        }
        *positions.last_mut().unwrap() -= last_gutter;
        positions
    }
}

impl foundation::Traceable for GridLayoutTrackCollection {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        Self::Trace(self, visitor);
    }
}
