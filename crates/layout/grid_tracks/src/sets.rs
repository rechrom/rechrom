//! Groups of tracks with the same sizing function inside each range.
use crate::ranges::{GridRange, GridRangeVector, PropertyId};
use crate::tracks::{GridLayoutTrackCollection, SetGeometry};
use foundation::{kIndefiniteSize, LayoutUnit, Length, MinimumValueForLength, Vector};
use layout_style::style::{
    grid_enums::GridTrackSizingDirection::{self, kForColumns},
    grid_track_list::GridTrackList,
    grid_track_size::GridTrackSize,
};

// cpp: layoutng/internal/grid_track_collection.h:389-429
pub struct GridSet {
    pub track_count: u32,
    pub track_size: GridTrackSize,
    pub base_size: LayoutUnit,
    pub growth_limit: LayoutUnit,
    pub planned_increase: LayoutUnit,
    pub fit_content_limit: LayoutUnit,
    pub item_incurred_increase: LayoutUnit,
    pub is_infinitely_growable: bool,
}

impl GridSet {
    // cpp: layoutng/internal/grid_track_collection.h:390-391
    pub fn new(track_count: u32) -> Self {
        let auto = Length::Auto();
        Self {
            track_count,
            track_size: GridTrackSize::new_minmax(&auto, &auto),
            base_size: LayoutUnit::default(),
            growth_limit: LayoutUnit::default(),
            planned_increase: LayoutUnit::default(),
            fit_content_limit: LayoutUnit::default(),
            item_incurred_increase: LayoutUnit::default(),
            is_infinitely_growable: false,
        }
    }

    // cpp: layoutng/internal/grid_track_collection.h:397-413
    // cpp: layoutng_grid/grid_track_collection.cc:370-404
    pub fn new_with_definition(count: u32, definition: &GridTrackSize, indefinite: bool) -> Self {
        let mut size = definition.clone();
        if size.IsFitContent() {
            if indefinite && size.FitContentTrackBreadth().HasPercent() {
                size = GridTrackSize::new_minmax(Length::Auto(), Length::MaxContent());
            }
        } else {
            let min = if (indefinite && size.MinTrackBreadth().HasPercent())
                || size.HasFlexMinTrackBreadth()
            {
                Length::Auto().clone()
            } else {
                size.MinTrackBreadth().clone()
            };
            let max = if indefinite && size.MaxTrackBreadth().HasPercent() {
                Length::Auto().clone()
            } else {
                size.MaxTrackBreadth().clone()
            };
            size = GridTrackSize::new_minmax(&min, &max);
        }
        let mut set = Self::new(count);
        set.track_size = size;
        set.fit_content_limit = kIndefiniteSize;
        set
    }

    // cpp: layoutng_grid/grid_track_collection.cc:406-409
    pub fn FlexFactor(&self) -> f32 {
        debug_assert!(self.track_size.HasFlexMaxTrackBreadth());
        self.track_size.MaxTrackBreadth().FlexValue() * self.track_count as f32
    }

    // cpp: layoutng_grid/grid_track_collection.cc:411-414
    pub fn BaseSize(&self) -> LayoutUnit {
        debug_assert!(!self.IsGrowthLimitLessThanBaseSize());
        self.base_size
    }

    // cpp: layoutng_grid/grid_track_collection.cc:416-419
    pub fn GrowthLimit(&self) -> LayoutUnit {
        debug_assert!(!self.IsGrowthLimitLessThanBaseSize());
        self.growth_limit
    }

    // cpp: layoutng_grid/grid_track_collection.cc:421-425
    pub fn InitBaseSize(&mut self, size: LayoutUnit) {
        debug_assert_ne!(size, kIndefiniteSize);
        self.base_size = size;
        self.EnsureGrowthLimitIsNotLessThanBaseSize();
    }

    // cpp: layoutng_grid/grid_track_collection.cc:427-433
    pub fn IncreaseBaseSize(&mut self, size: LayoutUnit) {
        debug_assert_ne!(size, kIndefiniteSize);
        debug_assert!(self.base_size <= size);
        self.base_size = size;
        self.EnsureGrowthLimitIsNotLessThanBaseSize();
    }

    // cpp: layoutng_grid/grid_track_collection.cc:435-442
    pub fn IncreaseGrowthLimit(&mut self, size: LayoutUnit) {
        debug_assert_ne!(size, kIndefiniteSize);
        debug_assert!(
            !self.IsGrowthLimitLessThanBaseSize()
                && (self.growth_limit == kIndefiniteSize || self.growth_limit <= size)
        );
        self.growth_limit = size;
    }

    // cpp: layoutng_grid/grid_track_collection.cc:444-447
    pub fn EnsureGrowthLimitIsNotLessThanBaseSize(&mut self) {
        if self.IsGrowthLimitLessThanBaseSize() {
            self.growth_limit = self.base_size;
        }
    }

    // cpp: layoutng_grid/grid_track_collection.cc:449-451
    pub fn IsGrowthLimitLessThanBaseSize(&self) -> bool {
        self.growth_limit != kIndefiniteSize && self.growth_limit < self.base_size
    }
}

// cpp: layoutng/internal/grid_track_collection.h:432-544
#[repr(C)]
pub struct GridSizingTrackCollection {
    pub base: GridLayoutTrackCollection,
    pub non_collapsed_track_count_: u32,
    // Set indices follow track order. Sizing sorts its selection, never this vector.
    pub(crate) sets_: Vector<GridSet>,
}

impl GridSizingTrackCollection {
    // cpp: layoutng/internal/grid_track_collection.h:484-487
    // cpp: layoutng_grid/grid_track_collection.cc:918-945
    pub fn new(
        ranges: GridRangeVector,
        direction: GridTrackSizingDirection,
        store_collapsed: bool,
    ) -> Self {
        let mut base = GridLayoutTrackCollection::new(direction);
        base.is_for_sizing_ = true;
        base.ranges_ = ranges;
        let mut count = 0;
        let mut tracks = 0;
        for range in &base.ranges_ {
            if !range.IsCollapsed() {
                tracks += range.track_count;
                count += range.set_count;
            } else if store_collapsed {
                for i in range.start_line..range.start_line + range.track_count {
                    base.collapsed_track_indexes_.push(i);
                }
            }
        }
        base.last_indefinite_index_.reserve(count as usize + 1);
        base.sets_geometry_.reserve(count as usize + 1);
        Self {
            base,
            non_collapsed_track_count_: tracks,
            sets_: Vec::with_capacity(count as usize),
        }
    }

    pub fn new_with_default_direction(ranges: GridRangeVector) -> Self {
        Self::new(ranges, kForColumns, false)
    }

    // cpp: layoutng/internal/grid_track_collection.h:490-490
    pub fn IsForSizing(&self) -> bool {
        true
    }

    // cpp: layoutng/internal/grid_track_collection.h:492-505
    // cpp: layoutng_grid/grid_track_collection.cc:947-950
    pub fn GetSetAt(&mut self, i: u32) -> &mut GridSet {
        &mut self.sets_[i as usize]
    }

    // cpp: layoutng_grid/grid_track_collection.cc:952-955
    pub fn GetSetAtConst(&self, i: u32) -> &GridSet {
        &self.sets_[i as usize]
    }

    // cpp: layoutng/internal/grid_track_collection.h:506-508
    pub fn NonCollapsedTrackCount(&self) -> u32 {
        self.non_collapsed_track_count_
    }

    // cpp: layoutng/internal/grid_track_collection.h:509-539
    // cpp: layoutng_grid/grid_track_collection.cc:973-981
    pub fn TotalTrackSize(&self) -> LayoutUnit {
        if self.sets_.is_empty() {
            return LayoutUnit::default();
        }
        let mut total = LayoutUnit::default();
        for set in &self.sets_ {
            total += set.BaseSize() + self.base.gutter_size_ * set.track_count;
        }
        total - self.base.gutter_size_
    }

    // cpp: layoutng_grid/grid_track_collection.cc:1041-1046
    pub fn SetIndefiniteGrowthLimitsToBaseSize(&mut self) {
        for set in &mut self.sets_ {
            if set.GrowthLimit() == kIndefiniteSize {
                set.growth_limit = set.base_size;
            }
        }
    }

    // cpp: layoutng_grid/grid_track_collection.cc:983-1001
    pub fn CacheDefiniteSetsGeometry(&mut self) {
        debug_assert!(
            self.base.sets_geometry_.is_empty() && self.base.last_indefinite_index_.is_empty()
        );
        let mut offset = LayoutUnit::default();
        self.base.last_indefinite_index_.push(u32::MAX);
        self.base.sets_geometry_.push(SetGeometry::new(offset, 0));
        for set in &self.sets_ {
            if set.track_size.IsDefinite() {
                offset += set.base_size + self.base.gutter_size_ * set.track_count;
                self.base
                    .last_indefinite_index_
                    .push(*self.base.last_indefinite_index_.last().unwrap());
            } else {
                self.base
                    .last_indefinite_index_
                    .push(self.base.last_indefinite_index_.len() as u32 - 1);
            }
            debug_assert!(self.base.sets_geometry_.last().unwrap().offset <= offset);
            self.base
                .sets_geometry_
                .push(SetGeometry::new(offset, set.track_count));
        }
    }

    // cpp: layoutng_grid/grid_track_collection.cc:1003-1022
    pub fn CacheInitializedSetsGeometry(&mut self, mut offset: LayoutUnit) {
        self.base.last_indefinite_index_.clear();
        self.base.sets_geometry_.clear();
        self.base.last_indefinite_index_.push(u32::MAX);
        self.base.sets_geometry_.push(SetGeometry::new(offset, 0));
        for set in &self.sets_ {
            if set.growth_limit == kIndefiniteSize {
                self.base
                    .last_indefinite_index_
                    .push(self.base.last_indefinite_index_.len() as u32 - 1);
            } else {
                offset += set.growth_limit + self.base.gutter_size_ * set.track_count;
                self.base
                    .last_indefinite_index_
                    .push(*self.base.last_indefinite_index_.last().unwrap());
            }
            debug_assert!(self.base.sets_geometry_.last().unwrap().offset <= offset);
            self.base
                .sets_geometry_
                .push(SetGeometry::new(offset, set.track_count));
        }
    }

    // cpp: layoutng_grid/grid_track_collection.cc:1024-1039
    pub fn FinalizeSetsGeometry(&mut self, mut offset: LayoutUnit, gutter: LayoutUnit) {
        self.base.gutter_size_ = gutter;
        self.base.last_indefinite_index_.clear();
        self.base.sets_geometry_.clear();
        self.base.sets_geometry_.push(SetGeometry::new(offset, 0));
        for set in &self.sets_ {
            offset += set.BaseSize() + gutter * set.track_count;
            debug_assert!(self.base.sets_geometry_.last().unwrap().offset <= offset);
            self.base
                .sets_geometry_
                .push(SetGeometry::new(offset, set.track_count));
        }
    }

    // cpp: layoutng/internal/grid_track_collection.h:541-545
    // cpp: layoutng_grid/grid_track_collection.cc:1050-1157
    pub fn BuildSetsFromLists(
        &mut self,
        explicit: &GridTrackList,
        implicit: &GridTrackList,
        _is_grid_lanes: bool,
        indefinite: bool,
    ) {
        self.base.properties_.ResetType();
        self.sets_.clear();
        for range in &mut self.base.ranges_ {
            range.properties.ResetType();
            if range.IsCollapsed() {
                continue;
            }
            if range.repeater_index == u32::MAX {
                debug_assert!(range.IsImplicit() || explicit.IsSubgriddedAxis());
                let set = GridSet::new(range.track_count);
                CacheSetProperties(range, &set);
                self.sets_.push(set);
            } else {
                let specified = if range.IsImplicit() {
                    implicit
                } else {
                    explicit
                };
                let repeater_size = specified.RepeatSize(range.repeater_index);
                debug_assert!(range.repeater_offset < repeater_size);
                let floor = range.track_count / repeater_size;
                let remaining = range.track_count % repeater_size;
                for i in 0..range.set_count {
                    let count = floor + u32::from(i < remaining);
                    let offset = (range.repeater_offset + i) % repeater_size;
                    let size = specified.RepeatTrackSize(range.repeater_index, offset);
                    if size.HasPercentage() {
                        range
                            .properties
                            .SetProperty(PropertyId::kIsDependentOnAvailableSize);
                    }
                    let set = GridSet::new_with_definition(count, size, indefinite);
                    CacheSetProperties(range, &set);
                    self.sets_.push(set);
                }
            }
            self.base.properties_ |= &range.properties;
        }
    }

    pub fn BuildSetsFromListsDefaultAvailableSize(
        &mut self,
        explicit_tracks: &GridTrackList,
        implicit_tracks: &GridTrackList,
        is_grid_lanes: bool,
    ) {
        self.BuildSetsFromLists(explicit_tracks, implicit_tracks, is_grid_lanes, true)
    }

    // cpp: layoutng_grid/grid_track_collection.cc:1160-1205
    pub fn InitializeSets(&mut self, available: LayoutUnit) {
        for set in &mut self.sets_ {
            let size = &set.track_size;
            if size.IsFitContent() {
                debug_assert!(
                    !size.FitContentTrackBreadth().HasPercent() || available != kIndefiniteSize
                );
                set.fit_content_limit =
                    MinimumValueForLength(size.FitContentTrackBreadth(), available)
                        * set.track_count;
            }
            if size.HasFixedMaxTrackBreadth() {
                debug_assert!(!size.MaxTrackBreadth().HasPercent() || available != kIndefiniteSize);
                set.growth_limit =
                    MinimumValueForLength(size.MaxTrackBreadth(), available) * set.track_count;
            } else {
                set.growth_limit = kIndefiniteSize;
            }
            let initial = if size.HasFixedMinTrackBreadth() {
                debug_assert!(!size.MinTrackBreadth().HasPercent() || available != kIndefiniteSize);
                MinimumValueForLength(size.MinTrackBreadth(), available) * set.track_count
            } else {
                debug_assert!(size.HasIntrinsicMinTrackBreadth());
                LayoutUnit::default()
            };
            set.InitBaseSize(initial);
        }
    }

    pub fn InitializeSetsDefault(&mut self) {
        self.InitializeSets(kIndefiniteSize)
    }

    // cpp: layoutng/internal/grid_track_collection.h:547-553
    pub fn AllowFrom(collection: &GridLayoutTrackCollection) -> bool {
        collection.IsForSizing()
    }
}

// cpp: layoutng/internal/grid_track_collection.h:308-308
impl foundation::Traceable for GridSizingTrackCollection {
    fn Trace(&self, visitor: &mut foundation::Visitor<'_>) {
        self.base.Trace(visitor);
    }
}

// cpp: layoutng_grid/grid_track_collection.cc:1067-1102
fn CacheSetProperties(range: &mut GridRange, set: &GridSet) {
    let size = &set.track_size;
    debug_assert!(!size.HasFlexMinTrackBreadth());
    if size.HasAutoMinTrackBreadth() {
        range
            .properties
            .SetProperty(PropertyId::kHasAutoMinimumTrack);
    }
    if size.HasFixedMinTrackBreadth() {
        range
            .properties
            .SetProperty(PropertyId::kHasFixedMinimumTrack);
    }
    if size.HasFixedMaxTrackBreadth() {
        range
            .properties
            .SetProperty(PropertyId::kHasFixedMaximumTrack);
    }
    if size.HasFlexMaxTrackBreadth() {
        range.properties.SetProperty(PropertyId::kHasFlexibleTrack);
        range
            .properties
            .SetProperty(PropertyId::kIsDependentOnAvailableSize);
    }
    if size.HasIntrinsicMinTrackBreadth() || size.HasIntrinsicMaxTrackBreadth() {
        range.properties.SetProperty(PropertyId::kHasIntrinsicTrack);
    }
    if !size.IsDefinite() {
        range
            .properties
            .SetProperty(PropertyId::kHasNonDefiniteTrack);
    }
}
