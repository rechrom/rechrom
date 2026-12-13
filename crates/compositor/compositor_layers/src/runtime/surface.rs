//! Bindings of the canonical resident RenderSurfaceImpl: the render-pass/quad
//! context. No state, tree, owner or
//! cache is retained; tree-dependent queries borrow the exact current
//! PropertyTrees supplied by their source call site. The draw-property walk's
//! content-rect builders and the host facets stay in compositor_trees.
use crate::cc::trees::draw_property_utils::draw_property::ViewTransitionToken;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use crate::cc::layers::layer_impl::context::LayerImplOwner;
use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeId;
use crate::cc::layers::layer_impl::layer_tree_impl::ResourceId;
use compositor_tree::property_types::BlendMode as SkBlendMode;
use compositor_tile::occlusion::SkMatrix;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use crate::cc::layers::render_surface_impl::services::RenderSurfaceServices;
use crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState;
use crate::cc::layers::render_surface_impl::PropertyTrees;
use crate::cc::layers::render_surface_impl::RenderPass;
use crate::cc::layers::render_surface_impl::RenderSurfaceImpl;
use crate::cc::layers::render_surface_impl::SurfaceContentContext;
use crate::cc::layers::render_surface_impl::SurfaceQueries;
use crate::cc::layers::render_surface_impl::Transform;
use crate::cc::trees::layer_tree_settings::LayerTreeSettings;
use std::collections::BTreeSet;


/// The resident layer list a render surface resolves its contributing and
/// mask layers in (LayerTreeImpl::LayerById / LayerByElementId).
// Kept: RenderSurfaceImpl::layer_tree_impl() upward call (implemented by the
// LayerTreeImpl layer list in compositor_trees).
pub trait RenderPassLayers {
    fn LayerById(&self, id: i32) -> Option<&super::layer::CompositorLayer>;
    fn LayerByElementId(&self, element: ElementId) -> Option<&super::layer::CompositorLayer>;
}

/// The source's `layer_tree_impl_` backpointer while a render pass or its quads
/// are built: the live layer list, property trees, settings and debug state of
/// the surface's tree, read-only. Only the independent output/trace service is
/// mutable.
pub struct RenderPassContext<'a, 's> {
    pub tree_id: LayerTreeId,
    pub trees: &'a PropertyTrees,
    pub layers: &'a dyn RenderPassLayers,
    pub settings: &'a LayerTreeSettings,
    pub debug: &'a LayerTreeDebugState,
    pub scale: f32,
    pub services: &'s mut dyn RenderSurfaceServices,
}
impl RenderPassContext<'_, '_> {
    pub fn tree_id(&self) -> LayerTreeId {
        self.tree_id
    }
    pub fn property_trees(&self) -> &PropertyTrees {
        self.trees
    }
    pub fn settings(&self) -> &LayerTreeSettings {
        self.settings
    }
    pub fn debug_state(&self) -> &LayerTreeDebugState {
        self.debug
    }
    pub fn device_scale_factor(&self) -> f32 {
        self.scale
    }
    pub fn NextStableIdSequenceValue(&self) -> i32 {
        self.services.NextStableIdSequenceValue()
    }
    // Source: cc/trees/layer_tree_impl.cc LayerByElementId, returning the live
    // layer's native id; the following methods resolve the same instance.
    pub fn LayerByElementId(&self, element: ElementId) -> Option<i32> {
        self.layers
            .LayerByElementId(element)
            .map(|layer| layer.id())
    }
    pub fn LayerDrawsContent(&self, layer: i32) -> bool {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .impl_base()
            .draws_content()
    }
    pub fn LayerBounds(&self, layer: i32) -> Size {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .bounds(self.trees)
    }
    pub fn LayerRenderTarget(&self, layer: i32) -> i32 {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .render_target_effect_tree_index(self.trees)
    }
    pub fn LayerVisibleDrawableContentRect(&self, layer: i32) -> Rect {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .impl_base()
            .visible_drawable_content_rect()
    }
    pub fn LayerViewTransitionResourceId(&self, layer: i32) -> ViewTransitionElementResourceId {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .impl_base()
            .ViewTransitionResourceId()
    }
    // Source virtual LayerImpl::GPUMemoryUsageInBytes on the most-derived layer
    // (cc/layers/layer_impl.cc, picture_layer_impl.cc).
    pub fn LayerGpuMemoryUsageInBytes(&self, layer: i32) -> usize {
        use super::layer::CompositorLayer;
        match self.layers.LayerById(layer).expect("source resident layer") {
            CompositorLayer::Picture(layer) => layer.GPUMemoryUsageInBytes(),
            layer => layer.impl_base().GPUMemoryUsageInBytes(),
        }
    }
    // Source virtual LayerImpl::GetContentsResourceId on the most-derived layer:
    // PictureLayerImpl inherits TileBasedLayerImpl's override
    // (cc/layers/tile_based_layer_impl.cc GetContentsResourceId); every other
    // layer kind keeps the NOTREACHED base (cc/layers/layer_impl.cc:382-386).
    pub fn LayerGetContentsResourceId(
        &self,
        layer: i32,
        resource: &mut ResourceId,
        size: &mut Size,
        uv: &mut SizeF,
    ) {
        use super::layer::CompositorLayer;
        match self.layers.LayerById(layer).expect("source resident layer") {
            CompositorLayer::Picture(layer) => {
                layer.GetContentsResourceId(resource, size, uv, self.trees)
            }
            layer => layer.impl_base().GetContentsResourceId(resource, size, uv),
        }
    }
    pub fn LayerOffsetToTransformParent(&self, layer: i32) -> Vector2dF {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .impl_base()
            .offset_to_transform_parent()
    }
    pub fn TraceMaskLayerGpuMemoryUsage(&self, bytes: usize) {
        self.services.TraceMaskLayerGpuMemoryUsage(bytes)
    }
    pub fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32) {
        self.services.LogMaxTextureExceeded(maximum, width, height)
    }
    pub fn CreateRenderPass(&mut self, contributors: i32) -> Box<RenderPass> {
        self.services.CreateRenderPass(contributors)
    }
}

