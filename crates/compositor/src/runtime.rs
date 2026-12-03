//! The engine, ProxyImpl and host lifecycle runtime of the Page façade: the
//! injected execution boundaries, the scheduler client, frame-sink and
//! presentation plumbing and the engine assembly. The owner glue the cc
//! classes run on lives in `compositor_trees::runtime`; it is used here under
//! the same paths.
pub(crate) use compositor_trees::runtime::{
    debug, draw, execution, frame, frame_sink, geometry, host, host_layer, host_metrics,
    host_owners, host_picture, host_resources, host_services, host_types, images, input,
    input_client, layer, layer_context, layer_list, metadata, owner_types, paint, picture_types,
    raster_execution, raster_resources, resources, services, skia, surface, sync,
    tile_execution, types,
};

/// The canvas child raster input (a commit value since S1a-3 B3), at the
/// path the raster worker names.
pub mod canvas_child_record {
    pub use layerize_commit::paint::canvas_child_record::*;
}
pub mod paint_services;

// cc::NodeInfo (cc/paint/display_item_list.h) is commit vocabulary.
pub use layerize_commit::paint::node_info as display_item_list;

pub mod scheduler;

pub mod metrics;

pub(crate) mod animation_host;
pub(crate) mod core_services;
pub(crate) mod host_action;
pub(crate) mod host_core;
pub(crate) mod host_frame_sink;
pub(crate) mod host_lifecycle;
pub(crate) mod host_metadata;
pub(crate) mod host_picture_services;
pub(crate) mod latency_info_swap_promise_monitor;
pub(crate) mod layer_tree_frame_sink_endpoint;
pub(crate) mod scheduler_services;

pub(crate) mod client_resources;

pub(crate) mod pool_services;

pub(crate) mod engine_core;
pub(crate) mod proxy_impl;

pub mod render;

pub(crate) mod engine_factory;

pub(crate) mod engine_queries;

pub(crate) mod engine_assembly;

pub(crate) mod begin_frame;

pub(crate) mod resource_events;
pub(crate) mod resource_services;

pub(crate) mod animation_services;

pub(crate) mod client;

pub(crate) mod worklet;

pub(crate) mod frame_build;
pub mod ui;

pub(crate) mod tree_environment;

pub(crate) mod activation;

pub(crate) mod scrollbar;

pub(crate) mod software_image_decode_cache;

pub(crate) mod report_time_swap_promise;
