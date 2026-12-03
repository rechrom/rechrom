//! Draw-property calculation, damage, occlusion, render surfaces, quads and
//! the compositor-frame output built from them (cc/trees frame data, render
//! frame metadata, swap promises and the viz frame passed to Viz).
//!
//! This package builds compositor draw decisions and the move-only frame
//! values but owns no Viz surface, renderer target, compositor tree, tile,
//! scheduler or raster-job owner. Trace category `compositor.draw` (the
//! former `compositor_frame` spans keep their names).

#![allow(non_camel_case_types, non_upper_case_globals, non_snake_case)]

pub mod append_quads_context;
pub mod append_quads_data;
pub mod damage_context;
pub mod damage_reason;
pub mod damage_tracker;
pub mod draw_mode;
pub mod draw_properties;
pub mod draw_property_pipeline;
pub mod draw_property_policy;
pub mod draw_property_walk;
pub mod frame_damage;
pub mod initial_render_surface_list;
pub mod metadata_geometry;
pub mod occlusion_context;
pub mod occlusion_tracker;
pub mod occlusion_walk;
pub mod prepare_to_draw;
pub mod render_pass_build;
pub mod render_pass_pipeline;
pub mod render_pass_pruning;
pub mod render_pass_quad_walk;
pub mod render_surface_content;
pub mod render_surface_policy;
pub mod render_surface_pruning;
pub mod subnormal_float;
pub mod throttle;
pub mod throttle_decider;
pub mod tree_draw_update;

// Frame building (formerly the `compositor_frame` package).
pub mod draw_submission;
pub mod frame_data;
pub mod frame_data_boundary;
pub mod frame_generation;
pub mod metadata_build;
pub mod metadata_interval_policy;
pub mod presentation_callback_buffer;
// components/viz/common/quads values (viz_common).
pub use viz_common::draw_quad as quads;
pub mod render_frame_metadata;
pub mod render_metadata;
pub mod submit_info;
pub use compositor_values::surface_id;
pub mod swap_promise;
pub mod unbounded;
pub mod unbounded_frame_sink_handler;
pub mod view_transition_metadata;
pub mod view_transition_requests;
pub mod viz_frame;

// blink::ViewTransitionToken, carried by viz transition directives.
pub use viz_common::ViewTransitionToken;

pub use compositor_values::color4f::Color4f;

// Source: cc/scheduler/draw_result.h:12-21, a scheduler value.
pub use compositor_values::draw_result::DrawResult;

/// The value submitted through LayerTreeFrameSink: Chromium carries the
/// LocalSurfaceId beside each CompositorFrame.
pub struct CompositorFrameSubmission<LocalSurfaceId, Frame> {
    pub local_surface_id: LocalSurfaceId,
    pub frame: Frame,
}
