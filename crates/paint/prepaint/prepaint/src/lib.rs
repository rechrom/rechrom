#![feature(allocator_api, btreemap_alloc)]
#![allow(non_snake_case)]

//! PrePaint traversal, document state and publication of fragment visits.
pub use culling as cull_rect_updater;
pub use invalidation as paint_invalidator;
pub use paint_artifact::{paint_property_tree, property_node_geometry};
pub use paint_properties::{
    background as background_geometry, border as contoured_border_geometry,
    grid as nine_piece_image_grid, nine_piece as nine_piece_geometry, order as paint_order,
    reasons as compositing_reason_finder, shader as paint_shader_resolver,
};
pub use prepaint_data::{fragment as fragment_data, slots as object_paint_properties};

pub mod client_rects;
pub mod clients;
mod pagination;
mod properties;
pub use properties::ScrollTranslationInputs;
mod stats;
#[cfg(test)]
mod tests;
mod visit;
pub mod walk;
pub use clients as committed_paint_clients;
pub use stats::*;
pub use walk as pre_paint_tree_walk;
pub mod compare;
pub use compare as pre_paint_state_compare;
pub mod clip_path;
pub use clip_path as clip_path_clipper;
pub mod layer_clip;
pub use layer_clip as resident_layer_clipper;
pub mod special;
pub use special as special_paint;
pub mod shift;
pub use shift as layout_shift_tracker;
pub mod hit_test;
pub use hit_test as resident_hit_test;

pub use compositing_reason_finder::CompositingReasonFinder;
pub use cull_rect_updater::CullRectUpdater;
pub use invalidation::{
    BoxPaintInvalidator, ObjectPaintInvalidator, PaintInvalidator, PaintInvalidatorContext,
    TableCellPaintInvalidator,
};
pub use walk::{
    CompositedAnimationProperty, CompositedAnimationPropertyBinding,
    DirectCompositedAnimationPropertyUpdate, PaintFragmentSource, PaintTreeNode, PrePaintTreeWalk,
};
