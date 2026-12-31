use crate::RenderUpdate;
use gfx::geometry::{QuadF, Rect, Size};
use std::io;
use viz::adapter::{AggregatedFrame, AggregatedRenderPass, VizOutput};

/// The target is returned to its owner after drawing. The renderer may
/// update the aggregate in place but cannot keep it after the draw.
// Kept: Display draw service, impl in renderer.
pub trait IRendererEngine<T> {
    fn Render(&mut self, input: &mut VizOutput, target: T) -> io::Result<(RenderUpdate, T)>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OcclusionCullStats {
    pub quads_before: usize,
    pub quads_after: usize,
    pub fully_culled: usize,
    pub reduced: usize,
    pub split: usize,
    pub opaque_groups: usize,
}

/// Cull only the aggregate lent by the display for this draw.
// Kept: Display's OcclusionCuller service, impl in occlusion.
pub trait IOcclusionEngine {
    fn RemoveOverdrawQuads(&mut self, frame: &mut AggregatedFrame) -> OcclusionCullStats;
}

/// Validate before the display mutates the frame. Draw from that same
/// aggregate after culling, returning the caller's target on success.
// Kept: Display's Renderer service, impl in direct_renderer.
pub trait IDirectRendererEngine<T> {
    fn ValidateTarget(&self, input: &VizOutput, target: &T) -> io::Result<Size>;
    fn DrawFrame(
        &mut self,
        input: &VizOutput,
        viewport: Size,
        target: T,
    ) -> io::Result<(RenderUpdate, T)>;
}

/// Emit one pass-local index in draw order. Only a split polygon has
/// fragments. The sink consumes them before the walk continues.
pub type QuadSink<'a> = dyn FnMut(usize, Option<&[QuadF]>) -> io::Result<()> + 'a;

/// Visit visible quads back to front. Stop drawing at the first sink error.
// Kept: DirectRenderer quad walk and BspWalkAction, impl in quad_order.
pub trait IQuadOrderEngine {
    fn DrawQuads(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        scissor: Rect,
        draw: &mut QuadSink<'_>,
    ) -> io::Result<()>;
}
