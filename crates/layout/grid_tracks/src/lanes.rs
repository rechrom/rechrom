//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:1379-1435,
//! 2836-2875 and grid/grid_layout_utils.cc:856-886. A subgrid inherits
//! the resolved span on the grid axis. Its other axis belongs to Grid.
use crate::{
    items::GridItemData,
    lines::GridLineResolver,
    track_sizing::SizingConstraint,
    tracks::{GridLayoutTrackCollection, GridTrackBaselines},
};
use foundation::{MakeGarbageCollected, Member, Traceable, Visitor};
use layout_style::style::{computed_style::ComputedStyle, grid_area::GridSpan};
use std::ops::Deref;

// Share one finalized collection with the retained layout result and all
// children. The sizing pass can be gone when a cached space is compared.
#[derive(Clone)]
pub struct LaneTracks {
    collection: Member<GridLayoutTrackCollection>,
    baselines: Member<GridTrackBaselines>,
    pub repetitions: u32,
    pub start_offset: u32,
    // A provisional set of tracks still participates in intrinsic sizing.
    // Final placement and baseline alignment both use layout constraints.
    pub sizing_constraint: Option<SizingConstraint>,
}

impl LaneTracks {
    // The sizing algorithm still owns its mutable sets. Only copy the
    // initial geometry once for all subgrids in this measurement pass.
    pub fn ForMeasure(
        tracks: &GridLayoutTrackCollection,
        repetitions: u32,
        start_offset: u32,
        constraint: SizingConstraint,
    ) -> Self {
        let mut result = GridLayoutTrackCollection::new(tracks.Direction());
        result.gutter_size_ = tracks.GutterSize();
        result.ranges_ = tracks.ranges_.clone();
        result.sets_geometry_ = tracks.sets_geometry_.clone();
        result.properties_ = tracks.properties_;
        result.last_indefinite_index_ = tracks.last_indefinite_index_.clone();
        result.collapsed_track_indexes_ = tracks.collapsed_track_indexes_.clone();
        let mut initial = Self::new(result, repetitions, start_offset);
        initial.sizing_constraint = Some(constraint);
        initial
    }

    pub fn new(mut tracks: GridLayoutTrackCollection, repetitions: u32, start_offset: u32) -> Self {
        // A detached base no longer has a GridSizingTrackCollection tail.
        tracks.is_for_sizing_ = false;
        Self {
            collection: Member::from_ptr(MakeGarbageCollected(tracks)),
            baselines: Member::default(),
            repetitions,
            start_offset,
            sizing_constraint: None,
        }
    }

    // Blink grid_lanes_node.cc:283-309. Auto placement starts at the
    // explicit grid for sizing. Keep wide spans within the implicit grid.
    pub fn InitialSubgridSpan(&self, width: u32) -> GridSpan {
        let start = self
            .start_offset
            .min(self.EndLineOfImplicitGrid().saturating_sub(width));
        GridSpan::TranslatedDefiniteGridSpan(start, start + width)
    }

    pub fn SetBaselines(&mut self, baselines: GridTrackBaselines) {
        debug_assert!(self.baselines.Get().is_null());
        self.baselines = Member::from_ptr(MakeGarbageCollected(baselines));
    }

    pub fn Baselines(&self) -> Option<&GridTrackBaselines> {
        unsafe { self.baselines.Get().as_ref() }
    }
}

impl Deref for LaneTracks {
    type Target = GridLayoutTrackCollection;
    fn deref(&self) -> &Self::Target {
        unsafe { &*self.collection.Get() }
    }
}

impl Traceable for LaneTracks {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.collection);
        visitor.Trace(&self.baselines);
    }
}

// Keep a snapshot of the item. Another placement pass can select a new
// span before the previous layout result is removed from the child's cache.
pub struct GridLanesSubgrid {
    pub tracks: LaneTracks,
    pub item: GridItemData,
    style: Member<ComputedStyle>,
}

impl GridLanesSubgrid {
    pub fn new(tracks: &LaneTracks, item: &GridItemData, style: &ComputedStyle) -> Self {
        debug_assert!(item.IsSubgrid());
        Self {
            tracks: tracks.clone(),
            item: item.clone(),
            style: Member::from_ptr(std::ptr::from_ref(style).cast_mut()),
        }
    }
    pub fn Style(&self) -> &ComputedStyle {
        unsafe { &*self.style.Get() }
    }
    pub fn ParentLineResolver(&self) -> GridLineResolver {
        GridLineResolver::for_grid_lanes(self.Style(), self.tracks.repetitions)
    }
}

impl Traceable for GridLanesSubgrid {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.tracks.Trace(visitor);
        self.item.Trace(visitor);
        visitor.Trace(&self.style);
    }
}

impl PartialEq for GridLanesSubgrid {
    fn eq(&self, other: &Self) -> bool {
        self.style.Get() == other.style.Get()
            && self.tracks.repetitions == other.tracks.repetitions
            && self.tracks.start_offset == other.tracks.start_offset
            && self.tracks.sizing_constraint == other.tracks.sizing_constraint
            && self.item.is_auto_placed == other.item.is_auto_placed
            && self.item.resolved_position == other.item.resolved_position
            // A peer can change a baseline without resizing a fixed track.
            && (self.tracks.baselines.Get() == other.tracks.baselines.Get()
                || self.tracks.Baselines() == other.tracks.Baselines())
            && (self.tracks.collection.Get() == other.tracks.collection.Get()
                || *self.tracks == *other.tracks)
    }
}
