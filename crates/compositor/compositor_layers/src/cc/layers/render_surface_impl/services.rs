//! The embedder capabilities RenderSurfaceImpl uses while building its render
//! pass: render-pass allocation, the stable-id sequence, tracing and logging.
//! All compositor decisions remain in the translated owner.
use crate::cc::layers::render_surface_impl::RenderPass;

// Kept: embedder service (output allocation, trace and log sinks injected
// through HostImplServices; impls: runtime::render::RenderServices and the
// CpuHostServices forwarder).
pub trait RenderSurfaceServices {
    fn NextStableIdSequenceValue(&self) -> i32;
    fn TraceMaskLayerGpuMemoryUsage(&self, bytes: usize);
    fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32);
    fn CreateRenderPass(&mut self, num_contributors: i32) -> Box<RenderPass>;
}
