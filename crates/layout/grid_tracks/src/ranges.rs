//! Partition explicit and implicit grid tracks at repeater and item boundaries.
use crate::items::GridItemIndices;
use foundation::Vector;
use layout_style::style::grid_track_list::{GridTrackList, GridTrackRepeatType};

// cpp: layoutng/internal/grid_track_collection.h:42-71
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyId {
    kNoPropertyId = 0,
    kHasAutoMinimumTrack = 1 << 0,
    kHasFixedMaximumTrack = 1 << 1,
    kHasFixedMinimumTrack = 1 << 2,
    kHasFlexibleTrack = 1 << 3,
    kHasIntrinsicTrack = 1 << 4,
    kHasNonDefiniteTrack = 1 << 5,
    kIsCollapsed = 1 << 6,
    kIsDependentOnAvailableSize = 1 << 7,
    kIsImplicit = 1 << 8,
    kIsAutoRepeat = 1 << 9,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackSpanProperties {
    bitmask_: u32,
}

impl TrackSpanProperties {
    // cpp: layoutng/internal/grid_track_collection.h:73-82
    pub fn HasProperty(&self, id: PropertyId) -> bool {
        self.bitmask_ & id as u32 != 0
    }

    pub fn ResetType(&mut self) {
        self.bitmask_ &= PropertyId::kIsCollapsed as u32
            | PropertyId::kIsImplicit as u32
            | PropertyId::kIsAutoRepeat as u32;
    }

    pub fn SetProperty(&mut self, id: PropertyId) {
        self.bitmask_ |= id as u32;
    }
}

// cpp: layoutng/internal/grid_track_collection.h:84-87
impl std::ops::BitOrAssign<&TrackSpanProperties> for TrackSpanProperties {
    fn bitor_assign(&mut self, other: &TrackSpanProperties) {
        self.bitmask_ |= other.bitmask_;
    }
}

// cpp: layoutng/internal/grid_track_collection.h:95-112
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridRange {
    pub begin_set_index: u32,
    pub repeater_index: u32,
    pub repeater_offset: u32,
    pub set_count: u32,
    pub start_line: u32,
    pub track_count: u32,
    pub properties: TrackSpanProperties,
}

pub type GridRangeVector = Vector<GridRange>;

// cpp: layoutng_grid/grid_track_collection.cc:14-19
const _: () = assert!(std::mem::size_of::<GridRange>() == 7 * std::mem::size_of::<u32>());

// cpp: layoutng/internal/grid_track_collection.h:94-101
impl GridRange {
    // cpp: layoutng_grid/grid_track_collection.cc:50-52
    pub fn IsCollapsed(&self) -> bool {
        self.properties.HasProperty(PropertyId::kIsCollapsed)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:54-56
    pub fn IsImplicit(&self) -> bool {
        self.properties.HasProperty(PropertyId::kIsImplicit)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:58-60
    pub fn IsAutoRepeat(&self) -> bool {
        self.properties.HasProperty(PropertyId::kIsAutoRepeat)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:62-64
    pub fn SetIsCollapsed(&mut self) {
        self.properties.SetProperty(PropertyId::kIsCollapsed);
    }

    // cpp: layoutng_grid/grid_track_collection.cc:66-68
    pub fn SetIsImplicit(&mut self) {
        self.properties.SetProperty(PropertyId::kIsImplicit);
    }

    // cpp: layoutng_grid/grid_track_collection.cc:70-72
    pub fn SetIsAutoRepeat(&mut self) {
        self.properties.SetProperty(PropertyId::kIsAutoRepeat);
    }
}

// cpp: layoutng/internal/grid_track_collection.h:146-155
struct TrackBoundary<'a> {
    grid_line: u32,
    cache: Option<&'a mut u32>,
}

// cpp: layoutng/internal/grid_track_collection.h:120-179
pub struct GridRangeBuilder<'a> {
    auto_repetitions_: u32,
    start_offset_: u32,
    must_sort_grid_lines_: bool,
    explicit_tracks_: &'a GridTrackList,
    implicit_tracks_: &'a GridTrackList,
    start_lines_: Vec<TrackBoundary<'a>>,
    end_lines_: Vec<TrackBoundary<'a>>,
}

impl<'a> GridRangeBuilder<'a> {
    // cpp: layoutng_grid/grid_track_collection.cc:321-368
    pub fn new_from_tracks(
        explicit: &'a GridTrackList,
        implicit: &'a GridTrackList,
        repetitions: u32,
        offset: u32,
    ) -> Self {
        debug_assert!(implicit.RepeaterCount() <= 1);
        debug_assert_ne!(repetitions, u32::MAX);
        let count = if explicit.IsSubgriddedAxis() {
            0
        } else {
            explicit.RepeaterCount()
        };
        let mut builder = Self {
            auto_repetitions_: repetitions,
            start_offset_: offset,
            must_sort_grid_lines_: false,
            explicit_tracks_: explicit,
            implicit_tracks_: implicit,
            start_lines_: Vec::with_capacity(count as usize + 1),
            end_lines_: Vec::with_capacity(count as usize + 1),
        };
        let mut line = offset;
        for i in 0..count {
            let tracks = explicit
                .RepeatCount(i, repetitions)
                .wrapping_mul(explicit.RepeatSize(i));
            if tracks == 0 {
                debug_assert!(
                    explicit.IsSubgriddedAxis()
                        || explicit.HasIntrinsicSizedRepeater()
                        || implicit.HasIntrinsicSizedRepeater()
                );
                continue;
            }
            builder.start_lines_.push(TrackBoundary {
                grid_line: line,
                cache: None,
            });
            line = line.wrapping_add(tracks);
            builder.end_lines_.push(TrackBoundary {
                grid_line: line,
                cache: None,
            });
        }
        builder
    }
    pub fn new_from_tracks_default_offset(
        explicit: &'a GridTrackList,
        implicit: &'a GridTrackList,
        repetitions: u32,
    ) -> Self {
        Self::new_from_tracks(explicit, implicit, repetitions, 0)
    }

    pub(super) fn EnsureNamedAreaCoverage(&mut self, named_end: u32) {
        let current = self
            .end_lines_
            .last()
            .map_or(self.start_offset_, |line| line.grid_line);
        if current < named_end {
            self.start_lines_.push(TrackBoundary {
                grid_line: current,
                cache: None,
            });
            self.end_lines_.push(TrackBoundary {
                grid_line: named_end,
                cache: None,
            });
        }
    }

    /// Keep both ends of an item's placement borrowed until the ranges are final.
    pub fn EnsureTrackCoverage(&mut self, start: u32, span: u32, indices: &'a mut GridItemIndices) {
        self.AddCoverage(start, span, Some(indices));
    }

    /// Grid Lanes tries every candidate before it knows which lines an item occupies.
    pub fn EnsureUncachedTrackCoverage(&mut self, start: u32, span: u32) {
        self.AddCoverage(start, span, None);
    }

    // cpp: layoutng_grid/grid_track_collection.cc:76-88
    fn AddCoverage(&mut self, start: u32, span: u32, indices: Option<&'a mut GridItemIndices>) {
        debug_assert_ne!(start, u32::MAX);
        debug_assert_ne!(span, u32::MAX);
        let (begin, end) = match indices {
            Some(indices) => (Some(&mut indices.begin), Some(&mut indices.end)),
            None => (None, None),
        };
        self.must_sort_grid_lines_ = true;
        self.start_lines_.push(TrackBoundary {
            grid_line: start,
            cache: begin,
        });
        self.end_lines_.push(TrackBoundary {
            grid_line: start.wrapping_add(span),
            cache: end,
        });
    }

    // cpp: layoutng_grid/grid_track_collection.cc:90-319
    pub fn FinalizeRanges(mut self, needs_intrinsic_track_size: bool) -> GridRangeVector {
        debug_assert_eq!(self.start_lines_.len(), self.end_lines_.len());
        if self.must_sort_grid_lines_ {
            self.start_lines_.sort_unstable_by_key(|a| a.grid_line);
            self.end_lines_.sort_unstable_by_key(|a| a.grid_line);
        }
        let explicit = self.explicit_tracks_;
        let implicit = self.implicit_tracks_;
        let explicit_count = if explicit.IsSubgriddedAxis() {
            0
        } else {
            explicit.RepeaterCount()
        };
        let count = self.start_lines_.len();
        let mut ranges = GridRangeVector::new();
        let mut auto_fit = false;
        let mut explicit_line = self.start_offset_;
        let mut explicit_index = u32::MAX;
        let mut range_start: u32 = 0;
        let mut set_index: u32 = 0;
        let mut open: u32 = 0;
        let mut next_explicit = if explicit_count != 0 {
            self.start_offset_
        } else {
            u32::MAX
        };
        let mut start_index = 0usize;
        let mut end_index = 0usize;
        loop {
            while start_index < count && range_start >= self.start_lines_[start_index].grid_line {
                start_index += 1;
                open = open.wrapping_add(1);
            }
            while end_index < count && range_start >= self.end_lines_[end_index].grid_line {
                end_index += 1;
                open = open.wrapping_sub(1);
            }
            if end_index >= count {
                break;
            }
            let next_start = if start_index < count {
                self.start_lines_[start_index].grid_line
            } else {
                u32::MAX
            };
            let next_end = self.end_lines_[end_index].grid_line;
            debug_assert!(next_start != u32::MAX || next_end < next_start);
            while range_start == next_explicit {
                explicit_line = next_explicit;
                explicit_index = explicit_index.wrapping_add(1);
                if explicit_index == explicit_count {
                    explicit_index = u32::MAX;
                    auto_fit = false;
                    break;
                }
                auto_fit = explicit.RepeatType(explicit_index) == GridTrackRepeatType::kAutoFit;
                next_explicit =
                    next_explicit.wrapping_add(explicit.RepeatSize(explicit_index).wrapping_mul(
                        explicit.RepeatCount(explicit_index, self.auto_repetitions_),
                    ));
            }
            let mut repeater_size = 1;
            let mut range = GridRange {
                begin_set_index: set_index,
                repeater_index: u32::MAX,
                repeater_offset: 0,
                set_count: 0,
                start_line: range_start,
                track_count: next_start.min(next_end).wrapping_sub(range_start),
                properties: TrackSpanProperties::default(),
            };
            debug_assert!(range.track_count > 0);
            if explicit.IsSubgriddedAxis() {
                range.repeater_index = u32::MAX;
                range.repeater_offset = 0;
            } else if explicit_index != u32::MAX {
                repeater_size = explicit.RepeatSize(explicit_index);
                range.repeater_index = explicit_index;
                range.repeater_offset = range_start.wrapping_sub(explicit_line) % repeater_size;
                if matches!(
                    explicit.RepeatType(explicit_index),
                    GridTrackRepeatType::kAutoFit | GridTrackRepeatType::kAutoFill
                ) {
                    range.SetIsAutoRepeat();
                }
            } else {
                range.SetIsImplicit();
                if implicit.RepeaterCount() == 0 {
                    range.repeater_index = u32::MAX;
                    range.repeater_offset = 0;
                } else {
                    repeater_size = implicit.RepeatSize(0);
                    range.repeater_index = 0;
                    range.repeater_offset = range_start
                        .wrapping_add(repeater_size)
                        .wrapping_sub(explicit_line % repeater_size)
                        % repeater_size;
                }
            }
            if start_index != 0 {
                let mut index = start_index - 1;
                while self.start_lines_[index].grid_line == range.start_line {
                    if let Some(out) = self.start_lines_[index].cache.take() {
                        *out = ranges.len() as u32;
                    }
                    if index == 0 {
                        break;
                    }
                    index -= 1;
                }
            }
            let end_line = range.start_line.wrapping_add(range.track_count);
            let mut index = end_index;
            while index < count && self.end_lines_[index].grid_line == end_line {
                if let Some(out) = self.end_lines_[index].cache.take() {
                    *out = ranges.len() as u32;
                }
                index += 1;
            }
            if auto_fit && open == 1 && !needs_intrinsic_track_size {
                range.SetIsCollapsed();
                range.set_count = 0;
            } else {
                range.set_count = repeater_size.min(range.track_count);
                debug_assert!(range.set_count > 0);
            }
            range_start = range_start.wrapping_add(range.track_count);
            set_index = set_index.wrapping_add(range.set_count);
            ranges.push(range);
        }
        debug_assert_eq!(start_index, count);
        debug_assert_eq!(end_index, count);
        debug_assert_eq!(open, 0);
        if explicit_index != u32::MAX {
            debug_assert_eq!(explicit_index, explicit_count - 1);
            debug_assert_eq!(range_start, next_explicit);
        }
        ranges
    }
    pub fn FinalizeRangesDefault(self) -> GridRangeVector {
        self.FinalizeRanges(false)
    }
}
