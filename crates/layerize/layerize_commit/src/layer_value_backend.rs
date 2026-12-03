//! Value facets that both halves name on the property-tree parameters
//! (the cc::FilterOperations of the property trees): main Layers read them while building property
//! trees and commit state, the impl draw/damage code reads the same values
//! after FinishCommit. Moved from compositor/src/adapter/draw_property.rs,
//! which re-exports it. The main half reads viz::CopyOutputRequest and SkPath
//! through their own concrete methods (`crate::skia_path`).
use super::{
    geometry::{Rect, Vector2dF},
    property_tree_services::PropertyTreeFilters,
};

/// cc::FilterOperations queries (cc/paint/filter_operations.h:70-75) used by
/// cc/trees/draw_property_utils.cc:188,520,990-992,1347 and
/// cc/layers/layer.cc:647 (HasFilterThatMovesPixels).
/// Kept: impl family (compositor plan). The compositor's generic draw,
/// occlusion and damage code bounds its filter value by it; the one impl is
/// cc::FilterOperations (`super::skia_filters`).
pub trait DrawFilters: PropertyTreeFilters {
    fn HasReferenceFilter(&self) -> bool;
    fn HasFilterThatMovesPixels(&self) -> bool;
    fn ExpandRect(&self, rect: Rect, scale: Vector2dF) -> Rect;
    fn HasBlurFilter(&self) -> bool;
}
