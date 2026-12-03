//! The cc producer facets of the viz frame values. The pass, quad and frame
//! values are components/viz/common (`viz_common`); the one production frame
//! family is `viz_common::SoftwareFrameValues`. The canonical cc owners
//! (layers, render surfaces, LayerTreeHostImpl) append into them; the facet
//! impls below exist only while those owners still name their per-class
//! facade traits. Throttling and frame-data facets live with their traits in
//! compositor_draw / compositor_frame.
pub use crate::adapter::layer_tree_impl::ResourceId;
pub use crate::adapter::scheduler_host::BeginFrameAck;
use crate::adapter::{
    geometry::{Rect, RectF},
    layer_impl::{LayerImplDrawQuad, LayerImplRenderPass, LayerImplSharedQuadState},
    layer_tree_impl::Color4f,
    occlusion::SkBlendMode,
    property_types::{MaskFilterInfo, ViewTransitionElementResourceId},
    solid_color_layer_impl::SolidColorRenderPass,
    surface_layer_impl::SurfaceRenderPass,
    tile_based_layer_impl::{TileBasedRenderPass, TileBasedSharedQuadState},
};
use crate::CompositorTypes;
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
    state.quad_to_target_transform = transform.clone();
    state.quad_layer_rect = rect;
    state.visible_quad_layer_rect = visible;
    state.mask_filter_info = mask.clone();
    state.clip_rect = clip;
    state.are_contents_opaque = opaque;
    state.opacity = opacity;
    state.blend_mode = blend;
    state.sorting_context_id = sorting;
    state.layer_id = layer;
    state.is_fast_rounded_corner = fast;
}
impl<T: Clone> LayerImplSharedQuadState<T> for SharedQuadState<T> {
    fn opacity(&self) -> f32 {
        self.opacity
    }
    fn MultiplyOpacity(&mut self, value: f32) {
        self.opacity *= value;
    }
    fn SetAll(
        &mut self,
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
        SharedQuadStateSetAll(
            self, transform, rect, visible, mask, clip, opaque, opacity, blend, sorting, layer,
            fast,
        );
    }
}
impl<T: Clone> TileBasedSharedQuadState<T> for SharedQuadState<T> {
    fn quad_to_target_transform(&self) -> &T {
        &self.quad_to_target_transform
    }
    fn quad_to_target_transform_mut(&mut self) -> &mut T {
        &mut self.quad_to_target_transform
    }
    fn quad_layer_rect(&self) -> Rect {
        self.quad_layer_rect
    }
    fn set_quad_layer_rect(&mut self, value: Rect) {
        self.quad_layer_rect = value;
    }
    fn visible_quad_layer_rect(&self) -> Rect {
        self.visible_quad_layer_rect
    }
    fn set_visible_quad_layer_rect(&mut self, value: Rect) {
        self.visible_quad_layer_rect = value;
    }
    fn clip_rect(&self) -> Option<Rect> {
        self.clip_rect
    }
    fn set_clip_rect(&mut self, value: Option<Rect>) {
        self.clip_rect = value;
    }
}
impl<L> LayerImplDrawQuad for DrawQuad<L> {
    fn resource_id(&self) -> ResourceId {
        DrawQuad::resource_id(self)
    }
}
impl LayerImplRenderPass for Pass {
    fn AppendDebugBorderQuad(
        &mut self,
        state: SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        color: Color4f,
        width: f32,
    ) {
        let quad = self.AppendMaterial(QuadMaterial::DebugBorder {
            color,
            width: width as i32,
        });
        self.SetQuad(
            quad,
            state,
            rect,
            visible,
            color.alpha < 1.,
            QuadMaterial::DebugBorder {
                color,
                width: width as i32,
            },
        );
    }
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
        color.alpha = crate::adapter::geometry::cpp_clamp(color.alpha, 0., 1.);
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
impl TileBasedRenderPass for Pass {
    fn DrawQuad(&self, id: DrawQuadHandle) -> &DrawQuad<DisplayList> {
        &self.quad_list[id.Index()]
    }
    fn CreateAndAppendDebugBorderDrawQuad(&mut self) -> DrawQuadHandle {
        self.AppendMaterial(QuadMaterial::DebugBorder {
            color: Color4f::default(),
            width: 0,
        })
    }
    fn DebugBorderDrawQuadSetNew(
        &mut self,
        quad: DrawQuadHandle,
        state: SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        color: Color4f,
        width: f32,
    ) {
        self.SetQuad(
            quad,
            state,
            rect,
            visible,
            color.alpha < 1.,
            QuadMaterial::DebugBorder {
                color,
                width: width as i32,
            },
        );
    }
    fn CreateAndAppendTileDrawQuad(&mut self) -> DrawQuadHandle {
        self.AppendMaterial(QuadMaterial::Tile {
            resource_id: ResourceId::default(),
            tex_coord_rect: RectF::default(),
            nearest_neighbor: false,
            force_anti_aliasing_off: false,
        })
    }
    fn TileDrawQuadSetNew(
        &mut self,
        quad: DrawQuadHandle,
        state: SharedQuadStateHandle,
        rect: Rect,
        visible: Rect,
        needs_blending: bool,
        resource_id: ResourceId,
        tex_coord_rect: RectF,
        nearest_neighbor: bool,
        force_anti_aliasing_off: bool,
    ) {
        assert_ne!(
            resource_id,
            ResourceId::default(),
            "native TileDrawQuad resource must be valid"
        );
        self.SetQuad(
            quad,
            state,
            rect,
            visible,
            needs_blending,
            QuadMaterial::Tile {
                resource_id,
                tex_coord_rect,
                nearest_neighbor,
                force_anti_aliasing_off,
            },
        );
    }
}

impl<V: FrameValueTypes> crate::adapter::layer_tree_host_impl::HostMetadataPass
    for CompositorRenderPass<V>
{
    fn has_transparent_background(&self) -> bool {
        self.has_transparent_background
    }
    fn quad_resource_id(&self, index: usize) -> ResourceId {
        LayerImplDrawQuad::resource_id(&self.quad_list[index])
    }
}
impl crate::adapter::layer_tree_host_impl::HostDrawPass<CompositorTypes> for Pass {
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
    ) -> crate::adapter::layer_tree_host_impl::HostQuadMaterial {
        use crate::adapter::layer_tree_host_impl::HostQuadMaterial::*;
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
        crate::adapter::property_types::FilterOperations::IsEmpty(&self.filters)
    }
    fn backdrop_filters_is_empty(&self) -> bool {
        crate::adapter::property_types::FilterOperations::IsEmpty(&self.backdrop_filters)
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
        color.alpha = crate::adapter::geometry::cpp_clamp(color.alpha, 0., 1.);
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
impl crate::adapter::layer_tree_host_impl::HostCompositorFrame<CompositorTypes>
    for viz_common::CompositorFrame
{
    fn metadata(&self) -> &viz_common::CompositorFrameMetadata {
        &self.metadata
    }
    fn metadata_mut(&mut self) -> &mut viz_common::CompositorFrameMetadata {
        &mut self.metadata
    }
    fn set_metadata(&mut self, value: viz_common::CompositorFrameMetadata) {
        self.metadata = value;
    }
    fn render_passes(&self) -> &[Box<Pass>] {
        &self.render_pass_list
    }
    fn set_render_passes(&mut self, value: Vec<Box<Pass>>) {
        self.render_pass_list = value;
    }
    fn resource_list_mut(&mut self) -> &mut Vec<viz_common::TransferableResource> {
        &mut self.resource_list
    }
}
impl crate::adapter::layer_tree_host_impl::HostMetadataBeginFrameAck for BeginFrameAck {
    fn frame_id(&self) -> crate::adapter::begin_frame::BeginFrameId {
        self.frame_id
    }
    fn IsSequenceValid(&self) -> bool {
        self.frame_id.sequence_number
            >= crate::adapter::begin_frame::BeginFrameArgs::kStartingFrameNumber
    }
}

// Source: components/viz/common/viz_utils.cc:116-135 (GetViewTransitionTransform).
pub fn GetViewTransitionTransform(shared: Rect, output: Rect) -> FrameTransform {
    let mut transform = FrameTransform::default();
    transform
        .transform_mut()
        .Translate(shared.x as f32, shared.y as f32);
    transform.transform_mut().Scale(
        shared.width as f32 / output.width as f32,
        shared.height as f32 / output.height as f32,
    );
    transform.transform_mut().Translate(
        output.x.wrapping_neg() as f32,
        output.y.wrapping_neg() as f32,
    );
    transform
}

impl crate::adapter::picture_layer_impl::PictureRenderPass for Pass {
    fn CreateAndAppendPictureDrawQuad(&mut self) -> DrawQuadHandle {
        // Native default construction before SetNew. No fabricated display content.
        self.AppendMaterial(QuadMaterial::Picture {
            tex_coord_rect: RectF::default(),
            nearest_neighbor: false,
            content_rect: Rect::default(),
            contents_scale: 0.0,
            image_animation_map: Default::default(),
            display_item_list: None,
            raster_inducing_scroll_offsets: Default::default(),
        })
    }
    fn PictureDrawQuadSetNew(
        &mut self,
        quad: DrawQuadHandle,
        shared: SharedQuadStateHandle,
        geometry: Rect,
        visible: Rect,
        needs_blending: bool,
        texture: RectF,
        nearest: bool,
        quad_content: Rect,
        scale: f32,
        image_animation: std::collections::BTreeMap<
            crate::adapter::image_animation::PaintImageId,
            usize,
        >,
        display_list: Option<
            Arc<<crate::runtime::owner_types::RasterSource as crate::adapter::picture_layer_impl::PictureRasterSource>::DisplayItemList>,
        >,
        scroll_offsets: compositor_tile::prioritized_tile_types::ScrollOffsetMap,
    ) {
        self.SetQuad(
            quad,
            shared,
            geometry,
            visible,
            needs_blending,
            QuadMaterial::Picture {
                tex_coord_rect: texture,
                nearest_neighbor: nearest,
                content_rect: quad_content,
                contents_scale: scale,
                image_animation_map: image_animation,
                display_item_list: display_list,
                raster_inducing_scroll_offsets: scroll_offsets,
            },
        );
    }
}
