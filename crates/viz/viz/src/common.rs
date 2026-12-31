//! Source names for the shared Surface and render pass values.
pub mod surfaces {
    pub use surface_data::{frame_sink_id, local_surface_id, surface_id, surface_info, surface_range};
}

pub mod quads {
    pub use aggregator::pass as aggregated_render_pass;
    pub use surface_store::frame_deadline;
}
