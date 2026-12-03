//! The CPU/Skia family marker and resident value types live in
//! compositor_layers; the host's hit-test facet on SurfaceId stays here.
pub use compositor_layers::runtime::types::*;

impl crate::cc::trees::layer_tree_host_impl::services::HostHitTestSurfaceId for SurfaceId {
    type FrameSinkId = FrameSinkId;
    fn frame_sink_id(&self) -> FrameSinkId {
        self.frame_sink_id
    }
}
