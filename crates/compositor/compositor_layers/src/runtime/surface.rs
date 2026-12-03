//! Bindings of the canonical resident RenderSurfaceImpl: the package damage and
//! occlusion facets and the render-pass/quad context. No state, tree, owner or
//! cache is retained; tree-dependent queries borrow the exact current
//! PropertyTrees supplied by their source call site. The draw-property walk's
//! content-rect builders and the host facets stay in compositor_trees.
use crate::{
    adapter::{
        damage_context::DamageSurface,
        draw_property::ViewTransitionToken,
        geometry::{Rect, RectF, Size, SizeF, Vector2dF},
        input_types::ElementId,
        layer_impl::LayerImplOwner,
        layer_tree_impl::{LayerTreeId, ResourceId},
        occlusion::{OcclusionRenderSurface, SkBlendMode, SkMatrix},
        property_types::ViewTransitionElementResourceId,
        render_surface_impl::RenderSurfaceServices,
    },
    cc::{
        debug::layer_tree_debug_state::LayerTreeDebugState,
        layers::{
            render_surface_impl::{
                PropertyTrees, RenderPass, RenderSurfaceImpl, SurfaceContentContext,
                SurfaceQueries, Transform,
            },
        },
        trees::layer_tree_settings::LayerTreeSettings,
    },
    CompositorTypes,
};
use std::collections::BTreeSet;


// Source: cc/trees/damage_tracker.cc reads these RenderSurfaceImpl members.
impl DamageSurface<Transform, i32> for RenderSurfaceImpl {
    type Trees = PropertyTrees;
    fn id(&self) -> ElementId {
        self.id()
    }
    fn render_target(&self, trees: &PropertyTrees) -> i32 {
        self.render_targetForPropertyTrees(trees)
            .expect("source target surface")
    }
    fn EffectTreeIndex(&self) -> i32 {
        self.EffectTreeIndex()
    }
    fn ViewTransitionElementResourceId(&self, trees: &PropertyTrees) -> ViewTransitionElementResourceId {
        self.OwningEffectNodeForPropertyTrees(trees)
            .expect("source owning effect")
            .view_transition_element_resource_id
    }
    fn BackdropFiltersMovePixels(&self, trees: &PropertyTrees) -> bool {
        self.BackdropFiltersForPropertyTrees(trees)
            .HasFilterThatMovesPixels()
    }
    fn MapFiltersRect(&self, rect: Rect, transform: &SkMatrix, trees: &PropertyTrees) -> Rect {
        super::skia::FilterOperationsMapRect(self.FiltersForPropertyTrees(trees), rect, transform)
    }
    fn intersects_damage_under(&self) -> bool {
        self.intersects_damage_under()
    }
    fn set_intersects_damage_under(&self, value: bool) {
        self.set_intersects_damage_under(value);
    }
    fn SurfacePropertyChanged(&self) -> bool {
        self.SurfacePropertyChanged()
    }
    fn AncestorPropertyChanged(&self, trees: &PropertyTrees) -> bool {
        self.AncestorPropertyChangedForPropertyTrees(trees)
    }
    fn SurfaceScale(&self, trees: &PropertyTrees) -> Transform {
        self.SurfaceScaleForPropertyTrees(trees)
    }
    fn content_rect(&self) -> Rect {
        self.content_rect()
    }
    fn DrawableContentRect(&self, trees: &PropertyTrees) -> RectF {
        self.DrawableContentRectForPropertyTrees(trees)
    }
    fn draw_transform(&self) -> &Transform {
        self.draw_transform()
    }
}
// Source: cc/trees/occlusion_tracker.cc reads these RenderSurfaceImpl members.
impl OcclusionRenderSurface<Transform, i32> for RenderSurfaceImpl {
    type Trees = PropertyTrees;
    fn screen_space_transform(&self) -> &Transform {
        self.screen_space_transform()
    }
    fn content_rect(&self) -> Rect {
        self.content_rect()
    }
    fn nearest_occlusion_immune_ancestor(&self) -> Option<i32> {
        self.nearest_occlusion_immune_ancestor()
    }
    fn render_target(&self, trees: &PropertyTrees) -> i32 {
        self.render_targetForPropertyTrees(trees)
            .expect("source target surface")
    }
    fn screen_space_opacity(&self, trees: &PropertyTrees) -> f32 {
        self.OwningEffectNodeForPropertyTrees(trees)
            .expect("source owning effect")
            .screen_space_opacity
    }
    fn view_transition_element_resource_id_is_valid(&self, trees: &PropertyTrees) -> bool {
        self.OwningEffectNodeForPropertyTrees(trees)
            .expect("source owning effect")
            .view_transition_element_resource_id
            .IsValid()
    }
    fn CopyOfOutputRequired(&self, trees: &PropertyTrees) -> bool {
        self.CopyOfOutputRequiredForPropertyTrees(trees)
    }
    fn HasMaskingContributingSurface(&self, trees: &PropertyTrees) -> bool {
        self.HasMaskingContributingSurfaceForPropertyTrees(trees)
    }
    fn draw_opacity(&self) -> f32 {
        self.draw_opacity()
    }
    fn BlendMode(&self, trees: &PropertyTrees) -> SkBlendMode {
        self.BlendModeForPropertyTrees(trees)
    }
    fn FiltersAffectOpacity(&self, trees: &PropertyTrees) -> bool {
        self.FiltersForPropertyTrees(trees)
            .HasFilterThatAffectsOpacity()
    }
    fn BackdropFiltersMovePixels(&self, trees: &PropertyTrees) -> bool {
        self.BackdropFiltersForPropertyTrees(trees)
            .HasFilterThatMovesPixels()
    }
    fn MapBackdropFilterRectReverse(
        &self,
        rect: Rect,
        transform: &SkMatrix,
        trees: &PropertyTrees,
    ) -> Rect {
        super::skia::FilterOperationsMapRectReverse(
            self.BackdropFiltersForPropertyTrees(trees),
            rect,
            transform,
        )
    }
    fn is_clipped(&self) -> bool {
        self.is_clipped()
    }
    fn clip_rect(&self) -> Rect {
        self.clip_rect()
    }
    fn draw_transform(&self) -> &Transform {
        self.draw_transform()
    }
}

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
    // Source virtual LayerImpl::GetContentsResourceId. The CPU subtypes inherit
    // the source base NOTREACHED method; none pretends to have a mask resource.
    pub fn LayerGetContentsResourceId(
        &self,
        layer: i32,
        resource: &mut ResourceId,
        size: &mut Size,
        uv: &mut SizeF,
    ) {
        self.layers
            .LayerById(layer)
            .expect("source resident layer")
            .impl_base()
            .GetContentsResourceId(resource, size, uv)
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

