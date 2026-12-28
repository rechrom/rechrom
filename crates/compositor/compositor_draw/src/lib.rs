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
pub mod damage_reason;
pub mod draw_mode;
pub mod draw_properties;
pub mod draw_property_policy;
pub mod render_surface_policy;
pub mod render_surface_pruning;

// Frame building (formerly the `compositor_frame` package).
pub mod frame_data;
pub mod frame_data_boundary;
pub mod metadata_interval_policy;
pub mod presentation_callback_buffer;
// components/viz/common/quads values (viz_common).
pub use viz_common::draw_quad as quads;
pub mod submit_info;
pub use compositor_values::surface_id;
pub mod swap_promise;
pub mod viz_frame;

// blink::ViewTransitionToken, carried by viz transition directives.
pub use viz_common::ViewTransitionToken;

pub use compositor_values::color4f::Color4f;

// Source: cc/scheduler/draw_result.h:12-21, a scheduler value.
pub use compositor_values::draw_result::DrawResult;

/// The value submitted through LayerTreeFrameSink: Chromium carries the
/// LocalSurfaceId beside each CompositorFrame.
pub struct CompositorFrameSubmission<LocalSurfaceId, Frame, Metadata> {
    /// Browser metadata travels beside the frame and never enters its Viz payload.
    pub render_metadata: Option<std::sync::Arc<Metadata>>,
    pub local_surface_id: LocalSurfaceId,
    pub frame: Frame,
}
