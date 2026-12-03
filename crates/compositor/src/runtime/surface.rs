//! Bindings of the canonical resident RenderSurfaceImpl: the package damage and
//! occlusion facets (C2: they move with RenderSurfaceImpl into compositor_draw),
//! the content-rect borrow builders the draw-property walk calls, and the
//! render-pass/quad context. No state, tree, owner or cache is retained;
//! tree-dependent queries borrow the exact current PropertyTrees supplied by
//! their source call site.
use crate::{
    adapter::{
        damage_context::DamageSurface,
        draw_property::ViewTransitionToken,
        geometry::{Rect, RectF, Size, SizeF, Vector2dF},
        input_types::ElementId,
        layer_impl::LayerImplOwner,
        layer_tree_impl::{LayerTreeId, LayerTreeLayer, LayerTreeLayerList, ResourceId},
        occlusion::{OcclusionRenderSurface, SkBlendMode, SkMatrix},
        property_types::ViewTransitionElementResourceId,
        render_surface_impl::RenderSurfaceServices,
    },
    cc::{
        debug::layer_tree_debug_state::LayerTreeDebugState,
        layers::{
            layer_collections::OwnedLayerImplList,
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

/// The impl tree's resident layer list (LayerTreeImpl::layer_list_).
pub type ImplLayerList = OwnedLayerImplList<super::layer::CompositorLayer>;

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

/// Call-scoped borrow builders for the content-rect steps of the draw-property
/// walk (cc/trees/draw_property_utils.cc:1002-1006,1043-1059). The selected
/// real Box remains resident in its slot; the rest of the effect tree is lent
/// read-only beside it. All policy executes in the canonical source.
pub fn CalculateContentRect(
    trees: &mut PropertyTrees,
    id: i32,
    maximum: i32,
    draw: &super::draw::DrawContext<'_>,
) {
    let (surface, queries) = trees
        .effect_tree_mutable()
        .GetRenderSurfaceMutableWithQueries(id)
        .expect("source resident surface");
    assert_eq!(
        surface.EffectTreeIndex(),
        id,
        "reserved identity must name this actual surface"
    );
    let context = SurfaceContentContext {
        queries: SurfaceQueries::Split(&queries),
        draw,
    };
    surface.CalculateContentRectFromAccumulatedContentRect(maximum, &context);
}
pub fn AccumulateLayer(
    trees: &mut PropertyTrees,
    id: i32,
    layer: i32,
    tokens: &BTreeSet<ViewTransitionToken>,
    draw: &super::draw::DrawContext<'_>,
) {
    let (surface, queries) = trees
        .effect_tree_mutable()
        .GetRenderSurfaceMutableWithQueries(id)
        .expect("source resident surface");
    assert_eq!(
        surface.EffectTreeIndex(),
        id,
        "reserved identity must name this actual surface"
    );
    let context = SurfaceContentContext {
        queries: SurfaceQueries::Split(&queries),
        draw,
    };
    surface.AccumulateContentRectFromContributingLayer(layer, tokens, &context);
}
pub fn AccumulateSurface(
    trees: &mut PropertyTrees,
    id: i32,
    contributor_id: i32,
    tokens: &BTreeSet<ViewTransitionToken>,
    draw: &super::draw::DrawContext<'_>,
) {
    let (surface, contributor, queries) = trees
        .effect_tree_mutable()
        .GetRenderSurfaceMutableAndOtherWithQueries(id, contributor_id)
        .expect("source resident target and contributor");
    assert_eq!(
        surface.EffectTreeIndex(),
        id,
        "reserved identity must name actual target"
    );
    assert_eq!(
        contributor.EffectTreeIndex(),
        contributor_id,
        "reserved identity must name actual contributor"
    );
    let context = SurfaceContentContext {
        queries: SurfaceQueries::Split(&queries),
        draw,
    };
    surface.AccumulateContentRectFromContributingRenderSurface(contributor, tokens, &context);
}

// Source: cc/layers/render_surface_impl.h:188,261; cc/trees/layer_tree_impl.cc:1176-1181.
impl crate::adapter::layer_tree_impl::LayerTreeRenderSurface<CompositorTypes> for RenderSurfaceImpl {
    fn SetOcclusionInContentSpace(&mut self, occlusion: crate::cc::trees::occlusion::Occlusion<Transform>) {
        self.set_occlusion_in_content_space(&occlusion);
    }
    fn AncestorPropertyChanged(&self, trees: &PropertyTrees) -> bool {
        self.AncestorPropertyChangedForPropertyTrees(trees)
    }
    fn NoteAncestorPropertyChanged(&mut self) {
        RenderSurfaceImpl::NoteAncestorPropertyChanged(self);
    }
}

/// The source's `layer_tree_impl_` backpointer while a render pass or its quads
/// are built: the live layer list, property trees, settings and debug state of
/// the surface's tree, read-only. Only the independent output/trace service is
/// mutable.
pub struct RenderPassContext<'a, 's> {
    pub tree_id: LayerTreeId,
    pub trees: &'a PropertyTrees,
    pub layers: &'a ImplLayerList,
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

impl crate::adapter::layer_tree_host_impl::HostDrawSurface<CompositorTypes> for RenderSurfaceImpl {
    fn GetDamageRect(&self) -> Rect {
        RenderSurfaceImpl::GetDamageRect(self)
    }
    fn contributes_to_drawn_surface(&self) -> bool {
        RenderSurfaceImpl::contributes_to_drawn_surface(self)
    }
    fn ViewTransitionElementResourceId(&self, trees: &PropertyTrees) -> ViewTransitionElementResourceId {
        *self.ViewTransitionElementResourceIdForPropertyTrees(trees)
    }
    fn CreateViewTransitionCaptureRenderPass(
        &self,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        RenderSurfaceImpl::CreateViewTransitionCaptureRenderPass(self, tokens, c)
    }
    fn CreateRenderPass(
        &self,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        RenderSurfaceImpl::CreateRenderPass(self, tokens, c)
    }
    fn render_pass_id(&self) -> super::frame::RenderPassId {
        RenderSurfaceImpl::render_pass_id(self)
    }
    fn view_transition_capture_render_pass_id(&self) -> super::frame::RenderPassId {
        RenderSurfaceImpl::view_transition_capture_render_pass_id(self)
    }
    fn HasCopyRequest(&self, trees: &PropertyTrees) -> bool {
        self.HasCopyRequestForPropertyTrees(trees)
    }
    fn AppendQuads(
        &self,
        c: &crate::cc::layers::append_quads_context::AppendQuadsContext,
        target: &mut RenderPass,
        data: &mut crate::cc::layers::append_quads_data::AppendQuadsData<super::types::SurfaceId>,
        surface_context: &RenderPassContext<'_, '_>,
    ) {
        RenderSurfaceImpl::AppendQuads(self, c, target, data, surface_context)
    }
    fn draw_transform(&self) -> &Transform {
        RenderSurfaceImpl::draw_transform(self)
    }
}

impl crate::adapter::layer_tree_host_impl::HostScrollRenderSurface<CompositorTypes>
    for RenderSurfaceImpl
{
    fn DrawableContentRect(&self, trees: &PropertyTrees) -> RectF {
        self.DrawableContentRectForPropertyTrees(trees)
    }
}
