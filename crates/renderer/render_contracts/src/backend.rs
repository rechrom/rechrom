use crate::{RenderPassAlphaType, RendererSettings};
use gfx::geometry::{PointF, Rect, Size};
use std::{collections::BTreeMap, io};
use viz::adapter::{AggregatedRenderPass, VizOutput};
use viz_common::draw_quad::RenderPassId;

// Source: components/viz/service/display/direct_renderer.h:211-223,276-324.
#[derive(Clone, Debug)]
pub struct RenderPassRequirements {
    pub size: Size,
    pub generate_mipmap: bool,
    pub alpha_type: RenderPassAlphaType,
    pub is_scanout: bool,
}

/// Drawing and backing storage for one direct renderer.
// Kept: DirectRenderer virtual drawing operations, impl in software_renderer.
pub trait RendererBackend {
    /// Embedding adapter: the target's concrete storage belongs to the backend.
    /// Borrowed targets do not escape Render and require no pixel snapshot.
    type Target;
    fn Configure(&mut self, settings: &RendererSettings);
    fn ValidateTarget(&self, input: &VizOutput, target: &Self::Target) -> io::Result<Size>;
    /// Bind the host output as SoftwareRenderer's root framebuffer. Non-root
    /// render passes continue to use backend-owned intermediate backings.
    fn BindFrameTarget(&mut self, input: &VizOutput, target: Self::Target) -> io::Result<()>;
    fn ReleaseFrameTarget(
        &mut self,
        input: &VizOutput,
    ) -> io::Result<(crate::RenderUpdate, Self::Target)>;
    /// Whether this root pass is drawing into the currently bound host output
    /// instead of a render-pass backing.
    fn IsRootFrameTarget(&self, _id: RenderPassId) -> bool {
        false
    }

    /// Source: components/viz/service/display/direct_renderer.h:303-309.
    /// The backend can draw this child directly from each consuming quad.
    /// Keep the answer stable from BeginDrawingFrame through the last pass.
    /// A bypassed pass has no backing to retain, allocate or mark as drawn.
    fn CanPassBeDrawnDirectly(&self, _id: RenderPassId) -> bool {
        false
    }

    fn CanPartialSwap(&self) -> bool;
    fn UpdateRenderPassTextures(
        &mut self,
        input: &VizOutput,
        r: &BTreeMap<RenderPassId, RenderPassRequirements>,
    ) -> io::Result<()>;
    fn AllocateRenderPassResourceIfNeeded(
        &mut self,
        id: RenderPassId,
        r: &RenderPassRequirements,
    ) -> io::Result<()>;
    fn IsRenderPassResourceAllocated(&self, id: RenderPassId) -> bool;
    fn GetRenderPassBackingPixelSize(&self, id: RenderPassId) -> Size;
    fn GetRenderPassBackingDrawnRect(&self, id: RenderPassId) -> Rect;
    fn SetRenderPassBackingDrawnRect(&mut self, id: RenderPassId, rect: Rect);
    fn BeginDrawingFrame(&mut self, input: &VizOutput) -> io::Result<()>;
    fn BeginDrawingRenderPass(
        &mut self,
        pass: &AggregatedRenderPass,
        needs_clear: bool,
        update: Rect,
        viewport: Size,
    ) -> io::Result<()>;
    fn SetScissorTestRect(&mut self, rect: Rect);
    fn EnsureScissorTestDisabled(&mut self);
    fn DoDrawQuad(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        index: usize,
        clip: Option<&[PointF; 4]>,
    ) -> io::Result<()>;
    fn FinishDrawingRenderPass(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
    ) -> io::Result<()>;
    fn FinishDrawingFrame(&mut self) -> io::Result<()>;
    // Rust failure cleanup: invalidate partially drawn backings; C++ has no
    // fallible draw return path corresponding to this backend error boundary.
    fn AbortDrawingFrame(&mut self);
    fn GetCurrentFramebufferDamage(&self, _id: RenderPassId) -> Rect {
        Rect::default()
    }
    fn DidChangeVisibility(&mut self, _visible: bool) {}
}
