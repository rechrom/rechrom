//! Thin bindings to public canonical Skia value algorithms.
//! The Skia region/path/rrect value backend lives in
//! layerize_commit::skia_region; only the impl-side calls of the external
//! FilterOperations type with an SkMatrix stay here.
pub use layerize_commit::skia_region::*;

use layerize_commit::geometry::Rect;
use compositor_tile::occlusion::SkMatrix;

// DrawFilters and the FilterOperation matrix binding moved to
// layerize_commit::skia_filters (coherence with the DrawFilters trait).
use layerize_commit::skia_filters::{filter_rect, sk_filter_rect, FilterMapTransform};

// Source consumers: cc/layers/render_surface_impl.cc:87-89 and
// cc/trees/damage_tracker.cc:249-251 (FilterOperations::MapRect with the
// flattened surface-scale SkMatrix). The value representations map at the
// package boundary; FilterOperations owns the algorithm.
pub fn FilterOperationsMapRect(filters: &FilterOperations, rect: Rect, matrix: &SkMatrix) -> Rect {
    let transform = FilterMapTransform::new(matrix.values);
    filter_rect(FilterOperations::MapRect(
        filters,
        sk_filter_rect(rect),
        Some(&transform),
    ))
}
// Source consumer: cc/trees/occlusion_tracker.cc:232-233
// (FilterOperations::MapRectReverse).
pub fn FilterOperationsMapRectReverse(
    filters: &FilterOperations,
    rect: Rect,
    matrix: &SkMatrix,
) -> Rect {
    let transform = FilterMapTransform::new(matrix.values);
    filter_rect(FilterOperations::MapRectReverse(
        filters,
        sk_filter_rect(rect),
        Some(&transform),
    ))
}
// Source consumer: cc/layers/render_surface_impl.cc:241-243
// (FilterOperations::ExpandRect).
pub fn FilterOperationsExpandRect(filters: &FilterOperations, rect: Rect, matrix: &SkMatrix) -> Rect {
    let transform = FilterMapTransform::new(matrix.values);
    filter_rect(FilterOperations::ExpandRect(
        filters,
        sk_filter_rect(rect),
        Some(&transform),
    ))
}
