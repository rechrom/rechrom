//! The cc producer facets of the viz frame values. The pass, quad and frame
//! values are components/viz/common (`viz_common`); the one production frame
//! family is `viz_common::SoftwareFrameValues`. The canonical cc owners
//! (layers, render surfaces, LayerTreeHostImpl) append into them through the
//! inherent viz methods (CreateAndAppend*DrawQuad, *DrawQuadSetNew); the
//! remaining facet impls below belong to their per-class traits.
pub use crate::cc::layers::layer_impl::layer_tree_impl::ResourceId;
pub use compositor_scheduler::scheduler_host::BeginFrameAck;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use compositor_tree::property_types::BlendMode as SkBlendMode;
use layerize_commit::property_types::MaskFilterInfo;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use crate::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass;
use crate::cc::layers::surface_layer_impl::render_pass::SurfaceRenderPass;
use std::sync::Arc;
pub use viz_common::compositor_render_pass::{
    CompositorFrame, CompositorRenderPass, FrameValueTypes, FrameValues,
};
pub use viz_common::draw_quad::{
    DrawQuad, DrawQuadHandle, QuadGeometry, QuadMaterial, RenderPassId, SharedQuadState,
    SharedQuadStateHandle,
};
pub use viz_common::{FrameTransform, SoftwareFrameValues};

/// The one production pass: viz::CompositorRenderPass over the software frame
/// values (gfx::Transform, cc::FilterOperations, SkPath, viz::CopyOutputRequest).
type Pass = CompositorRenderPass<SoftwareFrameValues>;
type DisplayList = <SoftwareFrameValues as FrameValueTypes>::PictureDisplayItemList;

// Source: components/viz/common/quads/shared_quad_state.cc:25-48 (SetAll).
pub fn SharedQuadStateSetAll<T: Clone>(
    state: &mut SharedQuadState<T>,
    transform: &T,
    rect: Rect,
    visible: Rect,
    mask: &MaskFilterInfo,
    clip: Option<Rect>,
    opaque: bool,
    opacity: f32,
    blend: SkBlendMode,
    sorting: i32,
    layer: u32,
    fast: bool,
) {
    state.SetAll(
        transform, rect, visible, mask, clip, opaque, opacity, blend, sorting, layer, fast,
    );
}
impl SolidColorRenderPass for Pass {
    fn CreateAndAppendSharedQuadState(&mut self) -> SharedQuadStateHandle {
        self.AppendSharedQuadState()
    }
    fn SharedQuadState(&self, id: SharedQuadStateHandle) -> &SharedQuadState<FrameTransform> {
        CompositorRenderPass::SharedQuadState(self, id)
    }
    fn SharedQuadStateMutable(
        &mut self,
        id: SharedQuadStateHandle,
    ) -> &mut SharedQuadState<FrameTransform> {
        CompositorRenderPass::SharedQuadStateMutable(self, id)
    }
    fn CreateAndAppendSolidColorDrawQuad(&mut self) -> DrawQuadHandle {
        self.AppendMaterial(QuadMaterial::SolidColor {
            color: Color4f::default(),
            force_anti_aliasing_off: false,
        })
    }
    fn SolidColorDrawQuadSetNew(
        &mut self,
        quad: DrawQuadHandle,
        state: SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        mut color: Color4f,
        force_anti_aliasing_off: bool,
    ) {
        color.alpha = layerize_commit::geometry::cpp_clamp(color.alpha, 0., 1.);
        self.SetQuad(
            quad,
            state,
            rect,
            visible,
            color.alpha != 1.,
            QuadMaterial::SolidColor {
                color,
                force_anti_aliasing_off,
            },
        );
    }
    fn AppendScrollbarTextureQuad(
        &mut self,
        state: SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        resource: ResourceId,
        tex_coord_rect: RectF,
        background: Color4f,
    ) {
        self.AppendTextureQuad(
            state,
            rect,
            visible,
            true,
            resource,
            tex_coord_rect,
            false,
            background,
            false,
            false,
            false,
            false,
        );
    }
}
impl SurfaceRenderPass for Pass {
    fn AppendSurfaceDrawQuad(
        &mut self,
        state: SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        range: &crate::runtime::types::SurfaceRange,
        background_color: Color4f,
        stretch_content_to_fill_bounds: bool,
        is_reflection: bool,
        allow_merge: bool,
    ) {
        self.AppendSurfaceQuad(
            state,
            rect,
            visible,
            true,
            *range,
            background_color,
            stretch_content_to_fill_bounds,
            is_reflection,
            allow_merge,
        );
    }
}

// Source: components/viz/common/viz_utils.cc:116-135 (GetViewTransitionTransform).
pub fn GetViewTransitionTransform(shared: Rect, output: Rect) -> FrameTransform {
    let mut transform = FrameTransform::default();
    transform
        .transform_mut()
        .Translate(shared.x() as f32, shared.y() as f32);
    transform.transform_mut().Scale(
        shared.width() as f32 / output.width() as f32,
        shared.height() as f32 / output.height() as f32,
    );
    transform.transform_mut().Translate(
        output.x().wrapping_neg() as f32,
        output.y().wrapping_neg() as f32,
    );
    transform
}

