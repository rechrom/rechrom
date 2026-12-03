//! The host facets of the viz frame values (LayerTreeHostImpl's pass, frame
//! and metadata reads). The layer quad facets live in compositor_layers.
#![allow(unused_imports)]
pub use compositor_layers::runtime::frame::*;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use compositor_layers::cc::layers::layer_impl::context::LayerImplDrawQuad;
use compositor_layers::cc::layers::layer_impl::context::LayerImplRenderPass;
use compositor_layers::cc::layers::layer_impl::context::LayerImplSharedQuadState;
use crate::cc::trees::layer_tree_impl::services::Color4f;
use compositor_tree::property_types::BlendMode as SkBlendMode;
use layerize_commit::property_types::MaskFilterInfo;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use compositor_layers::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass;
use compositor_layers::cc::layers::surface_layer_impl::render_pass::SurfaceRenderPass;
use compositor_layers::cc::layers::tile_based_layer_impl::render_pass::TileBasedRenderPass;
use compositor_layers::cc::layers::tile_based_layer_impl::render_pass::TileBasedSharedQuadState;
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


impl crate::cc::trees::layer_tree_host_impl::services::HostDrawPass for Pass {
    fn Create() -> Box<Self> {
        Box::new(Self::default())
    }
    fn SetNew(&mut self, id: RenderPassId, output: Rect, damage: Rect, transform: FrameTransform) {
        CompositorRenderPass::SetNew(self, id, output, damage, &transform);
    }
    fn set_damage_rect(&mut self, rect: Rect) {
        self.damage_rect = rect;
    }
    fn set_has_transparent_background(&mut self, value: bool) {
        self.has_transparent_background = value;
    }
    fn copy_requests(&self) -> &Vec<Box<viz_common::copy_output_request::CopyOutputRequest>> {
        &self.copy_requests
    }
    fn copy_requests_mut(
        &mut self,
    ) -> &mut Vec<Box<viz_common::copy_output_request::CopyOutputRequest>> {
        &mut self.copy_requests
    }
    fn quad_count(&self) -> usize {
        self.quad_list.len()
    }
    fn quad_material(
        &self,
        index: usize,
    ) -> crate::cc::trees::layer_tree_host_impl::services::HostQuadMaterial {
        use crate::cc::trees::layer_tree_host_impl::services::HostQuadMaterial::*;
        match self.quad_list[index].material {
            QuadMaterial::SharedElement { .. } => kSharedElement,
            QuadMaterial::CompositorRenderPass { .. } => kCompositorRenderPass,
            _ => Other,
        }
    }
    fn quad_shared_element_resource_id(&self, index: usize) -> ViewTransitionElementResourceId {
        match self.quad_list[index].material {
            QuadMaterial::SharedElement {
                element_resource_id,
            } => element_resource_id,
            _ => panic!("native shared element quad material invariant"),
        }
    }
    fn quad_render_pass_id(&self, index: usize) -> Option<RenderPassId> {
        match self.quad_list[index].material {
            QuadMaterial::CompositorRenderPass { render_pass_id, .. } => Some(render_pass_id),
            _ => None,
        }
    }
    fn EraseQuadAndInvalidateAllPointers(&mut self, index: usize) {
        self.quad_list.remove(index);
    }
    fn quad_has_shared_quad_state(&self, index: usize) -> bool {
        self.quad_list[index].geometry.shared_quad_state.is_some()
    }
    fn subtree_capture_id_is_valid(&self) -> bool {
        self.subtree_capture_id.is_valid()
    }
    fn filters_is_empty(&self) -> bool {
        layerize_commit::property_types::FilterOperations::IsEmpty(&self.filters)
    }
    fn backdrop_filters_is_empty(&self) -> bool {
        layerize_commit::property_types::FilterOperations::IsEmpty(&self.backdrop_filters)
    }
    fn view_transition_element_resource_id(&self) -> ViewTransitionElementResourceId {
        self.view_transition_element_resource_id
    }
    fn CreateAndAppendSharedQuadState(&mut self) -> SharedQuadStateHandle {
        self.AppendSharedQuadState()
    }
    fn SetSharedQuadStateAll(
        &mut self,
        state: SharedQuadStateHandle,
        transform: FrameTransform,
        rect: Rect,
        visible: Rect,
        mask: MaskFilterInfo,
        clip: Option<Rect>,
        opaque: bool,
        opacity: f32,
        blend: SkBlendMode,
        sorting_context: i32,
        layer_id: u32,
        fast: bool,
    ) {
        SharedQuadStateSetAll(
            &mut self.shared_quad_state_list[state.Index()],
            &transform,
            rect,
            visible,
            &mask,
            clip,
            opaque,
            opacity,
            blend,
            sorting_context,
            layer_id,
            fast,
        );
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
}

