//! Rechrom-owned boundary types used where Chromium core refers to services
//! owned by another package. Nothing in this module counts as translated
//! Chromium source.

pub mod animation_host;
pub mod begin_frame;
pub mod browser_controls;
pub mod commit_types;
pub mod damage_context;
pub mod debug_rect;
pub use layerize_commit::paint::display_item_list_types as display_item_list;
pub use compositor_layers::adapter::draw_property;
pub use compositor_input::elasticity_context;
pub mod frame_data;
pub mod geometry;
pub mod history;
pub use compositor_layers::adapter::image_animation;
pub mod input_handler;
pub mod input_services;
pub mod input_types;
pub use compositor_layers::adapter::layer_impl;
pub mod layer_tree_host_impl;
pub mod layer_tree_impl;
pub mod micro_benchmark;
pub mod occlusion;
pub mod paint_worklet;
pub use compositor_layers::adapter::picture_layer_impl;
pub mod presentation;
pub mod property_tree;
pub mod property_types;
pub mod render_metadata;
pub mod scheduler;
pub mod scheduler_host;
pub mod scroll_elasticity;
pub mod scrollbar;
pub mod scrollbar_animation;
pub use compositor_layers::adapter::scrollbar_layer_impl_base;
pub mod settings;
pub use compositor_layers::adapter::solid_color_layer_impl;
pub use compositor_layers::adapter::surface_layer_impl;
pub mod task_runner;
pub mod throttle;
pub use compositor_layers::adapter::tile_based_layer_impl;
pub mod time;
pub mod trace_sink;
pub mod unbounded;
pub mod viewport;

/// Compatibility export for the platform-neutral structured trace value now
/// owned by the scheduler package.
pub use compositor_scheduler::TraceValue;
pub mod tile_manager;


pub use compositor_layers::adapter::render_surface_impl;

pub mod host_picture;


pub mod client_layer_tree_host_impl;
