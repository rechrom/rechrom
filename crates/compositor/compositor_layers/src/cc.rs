//! Module assembly for source-relative Chromium translations.
//!
//! A same-stem Chromium `.h` and `.cc` pair maps to one Rust `.rs` file
//! under `cc/<directory>/<stem>.rs`.

pub mod paint {
    pub use layerize_commit::paint::display_item_list;
}
pub mod base {
    pub mod invalidation_region;
    pub mod math_util;
    pub mod region;
    pub mod simple_enclosed_region;
}
pub mod debug {
    pub mod debug_colors;
    pub mod layer_tree_debug_state;
}
pub mod input {
    pub mod actively_scrolling_type;
    pub mod hit_test_opaqueness;
    pub mod scroll_utils;
    pub mod scrollbar;
    pub mod touch_action;
}
pub mod layers {
    pub mod append_quads_context;
    pub mod append_quads_data;
    pub mod draw_mode;
    pub mod draw_properties;
    pub mod layer;
    pub mod layer_impl;
    pub mod painted_scrollbar_layer_impl;
    pub mod picture_layer_impl;
    pub mod render_surface_impl;
    pub mod scroll_hit_test_rect;
    pub mod scrollbar_layer_impl_base;
    pub mod solid_color_layer_impl;
    pub mod solid_color_scrollbar_layer_impl;
    pub mod surface_layer_impl;
    pub mod tile_based_layer_impl;
    pub mod tile_size_calculator;
    pub mod touch_action_region;
}
pub mod raster {
    pub mod tile_task;
}
pub mod resources {
    pub mod resource_pool;
}
pub mod tiles {
    pub mod picture_layer_tiling;
    pub mod picture_layer_tiling_set;
    pub mod prioritized_tile;
    pub mod raster_tile_priority_queue;
    pub mod tile;
    pub mod tile_draw_info;
    pub mod tile_index;
    pub mod tile_priority;
    pub mod tiling_internal;
    pub mod tiling_set_coverage_iterator;
}
pub mod trees {
    pub mod animated_paint_worklet_tracker;
    pub mod clip_node;
    pub mod damage_reason;
    pub mod damage_tracker;
    pub mod draw_property_utils;
    pub mod effect_node;
    pub mod image_animation_controller;
    pub mod layer_tree_settings;
    pub mod occlusion;
    pub mod property_ids;
    pub mod property_tree;
    pub mod raster_capabilities;
    pub mod transform_node;
}
