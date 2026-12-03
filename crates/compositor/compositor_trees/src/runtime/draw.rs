//! Concrete, call-scoped native draw/damage/occlusion contexts. Each reference
//! borrows the actual owner storage only for the source walk. No context is
//! stored in a layer or surface, and no resident graph/state is copied.
use crate::{
    adapter::{
        damage_context::{DamageContext as DamageTrackerContext, DamageLayer, DamageSurface},
        draw_property::{DrawPropertyTrees, MatchesToken, ViewTransitionToken},
        geometry::{Rect, RectF},
        input_types::ElementId,
        layer_impl::LayerImplOwner,
        layer_tree_impl::{
            draw_host::LayerTreeDrawHost, LayerTreeDrawState, LayerTreeHost, LayerTreeLayerList,
        },
        occlusion::{
            OcclusionContext as OcclusionTrackerContext, OcclusionLayer, OcclusionLayerTree,
            OcclusionRenderSurface, SkBlendMode,
        },
        property_tree::PropertyTreeFeatures,
        property_types::ViewTransitionElementResourceId,
    },
    cc::{
        layers::{
            layer_impl::LayerImpl,
            render_surface_impl::{PropertyTrees, SurfaceQueries, Transform},
        },
        trees::{
            damage_tracker::DamageTracker, layer_tree_impl::LayerTreeImpl,
            property_ids::kInvalidPropertyNodeId, viewport_property_ids::ViewportPropertyIds,
        },
    },
};
use crate::runtime::owner_types as cc_types;
use std::collections::BTreeSet;
fn layer_id(layer: &cc_types::Layer) -> i32 {
    layer.id()
}
pub type LayerIds<'a> = std::iter::Map<
    <cc_types::LayerList as LayerTreeLayerList>::Iter<'a>,
    fn(&cc_types::Layer) -> i32,
>;

/// The live LayerTreeImpl/LayerTreeHostImpl state draw_property_utils reads
/// and writes during CalculateDrawProperties (cc/trees/layer_tree_impl.cc:1488-1559):
/// the resident layer list and viewport/page-scale owners, plus the host's
/// settings and draw services. A Rust borrow split of the source's
/// `layer_tree_impl` and `layer_tree_impl->layer_tree_host_impl()` pointers.
pub struct DrawContext<'a> {
    state: LayerTreeDrawState<'a>,
    host: &'a mut dyn LayerTreeDrawHost,
}
impl<'a> DrawContext<'a> {
    pub fn new(
        state: LayerTreeDrawState<'a>,
        host: &'a mut dyn LayerTreeDrawHost,
    ) -> Self {
        Self { state, host }
    }
}
impl PropertyTreeFeatures for DrawContext<'_> {
    fn SizeOopifEffectSurfacesAtExternalScale(&self) -> bool {
        self.host
            .DrawServices()
            .SizeOopifEffectSurfacesAtExternalScale()
    }
}
// The layer list, settings and services draw_property_utils reaches through
// LayerTreeImpl / LayerTreeHostImpl. Layer ids resolve the resident layers.
impl DrawContext<'_> {
    pub fn layers(&self) -> LayerIds<'_> {
        crate::adapter::layer_tree_impl::LayerTreeLayerList::iter(self.state.layers).map(layer_id)
    }
    /// Indexed access to the same resident layer list lets mutating source
    /// loops end each read borrow before borrowing the selected layer mutably.
    pub fn layer_count(&self) -> usize {
        self.state.layers.len()
    }
    pub fn layer_id_at(&self, index: usize) -> i32 {
        self.state.layers.LayerAt(index).id()
    }
    pub fn layer(&self, id: i32) -> &crate::runtime::layer::CompositorLayer {
        self.state
            .layers
            .LayerById(id)
            .expect("source live layer id")
    }
    pub fn layer_mut(&mut self, id: i32) -> &mut crate::runtime::layer::CompositorLayer {
        self.state
            .layers
            .LayerByIdMut(id)
            .expect("source live layer id")
    }
    // Source: cc/trees/draw_property_utils.cc:57-63 (layer == root_layer()).
    pub fn IsRootLayer(&self, id: i32) -> bool {
        let layer = self
            .state
            .layers
            .LayerById(id)
            .expect("source live layer id");
        self.state
            .layers
            .iter()
            .next()
            .is_some_and(|root| std::ptr::eq(root, layer))
    }
    pub fn enable_backface_visibility_interop(&self) -> bool {
        self.host.settings().enable_backface_visibility_interop
    }
    pub fn viewport_property_ids(&self) -> &ViewportPropertyIds {
        self.state.viewport
    }
    pub fn GetCaptureViewTransitionTokens(&self) -> &BTreeSet<ViewTransitionToken> {
        self.state.capture_tokens
    }
    pub fn MatchesCaptureViewTransitionToken(&self, id: ViewTransitionElementResourceId) -> bool {
        MatchesToken(id, self.GetCaptureViewTransitionTokens())
    }
    pub fn AllowUndamagedNonrootRenderPassToSkip(&self) -> bool {
        self.host
            .DrawServices()
            .AllowUndamagedNonrootRenderPassToSkip()
    }
    pub fn enable_unbounded_element(&self) -> bool {
        self.host.settings().enable_unbounded_element
    }
    pub fn ViewTransitionsNewRoundingChange(&self) -> bool {
        self.host.DrawServices().ViewTransitionsNewRoundingChange()
    }
    // These split the actual property-tree surfaces from the live layers and
    // invoke canonical RenderSurfaceImpl; all bounds/filter/deferred-content
    // decisions stay in that source stem.
    pub fn AccumulateContentRectFromContributingLayer(
        &self,
        trees: &mut DrawPropertyTrees,
        surface: i32,
        layer: i32,
    ) {
        super::surface::AccumulateLayer(trees, surface, layer, self.state.capture_tokens, self);
    }
    pub fn AccumulateContentRectFromContributingRenderSurface(
        &self,
        trees: &mut DrawPropertyTrees,
        surface: i32,
        contributor: i32,
    ) {
        super::surface::AccumulateSurface(
            trees,
            surface,
            contributor,
            self.state.capture_tokens,
            self,
        );
    }
    pub fn CalculateContentRectFromAccumulatedContentRect(
        &self,
        trees: &mut DrawPropertyTrees,
        surface: i32,
        maximum: i32,
    ) {
        super::surface::CalculateContentRect(trees, surface, maximum, self);
    }
    pub fn SetViewTransitionContentRect(&mut self, id: ViewTransitionElementResourceId, rect: RectF) {
        LayerTreeImpl::SetViewTransitionContentRectForRequests(
            self.state.view_transition_requests,
            &id,
            &rect,
            self.host,
        );
    }
    pub fn PageScaleTransformNodeId(&self) -> Option<i32> {
        let id = self.state.viewport.page_scale_transform;
        (id != kInvalidPropertyNodeId).then_some(id)
    }
    pub fn current_page_scale_factor(&self) -> f32 {
        self.state
            .page_scale
            .borrow()
            .Current(self.host.IsActiveTree(self.state.tree_id))
    }
    pub fn GetDeviceViewport(&self) -> Rect {
        LayerTreeImpl::GetDeviceViewportForRects(
            *self.state.device_viewport,
            self.host.external_viewport(),
        )
    }
    pub fn device_scale_factor(&self) -> f32 {
        *self.state.device_scale
    }
    pub fn DrawTransform(&self) -> Transform {
        self.host.DrawTransform().clone()
    }
    pub fn external_page_scale_factor(&self) -> f32 {
        *self.state.external_scale
    }
    pub fn max_texture_size(&self) -> i32 {
        self.host.max_texture_size()
    }
    #[cfg(debug_assertions)]
    pub fn log_on_ui_double_background_blur(&self) -> bool {
        self.host.settings().log_on_ui_double_background_blur
    }
    pub fn LayerByElementId(&self, id: ElementId) -> Option<i32> {
        self.state
            .layers
            .LayerByElementId(id)
            .map(layer_id)
    }
    pub fn LogDoubleBlur(&self, first: &str, second: &str) {
        self.host.DrawServices().LogDoubleBlur(first, second);
    }
    pub fn TraceCategoryEnabled(&self) -> bool {
        self.host.DrawServices().TraceCategoryEnabled()
    }
    pub fn TraceRenderSurfaceReasonCount(&self, name: &str, count: usize) {
        self.host
            .DrawServices()
            .TraceRenderSurfaceReasonCount(name, count);
    }
    pub fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.host.DrawServices().TraceScope(name, count);
    }
}
// The live layer reads RenderSurfaceImpl's content-rect steps make through its
// layer_tree_impl_ backpointer (cc/layers/render_surface_impl.cc:296-394).
impl DrawContext<'_> {
    pub fn LayerDrawsContent(&self, id: i32) -> bool {
        self.state.layers.LayerById(id).expect("source layer").draws_content()
    }
    // Source: cc/layers/layer_impl.cc LayerImpl::render_target_effect_tree_index,
    // read while the target surface itself is borrowed (split effect tree).
    pub fn LayerRenderTarget(&self, id: i32, queries: &SurfaceQueries<'_>) -> i32 {
        let base = self
            .state
            .layers
            .LayerById(id)
            .expect("source layer")
            .impl_base();
        let node = queries.EffectNode(base.effect_tree_index());
        let has_surface = queries.HasRenderSurface(base.effect_tree_index());
        LayerImpl::render_target_effect_tree_index_for_effect_node(node, has_surface)
    }
    pub fn LayerVisibleDrawableContentRect(&self, id: i32) -> Rect {
        self.state
            .layers
            .LayerById(id)
            .expect("source layer")
            .impl_base()
            .visible_drawable_content_rect()
    }
    pub fn LayerViewTransitionResourceId(&self, id: i32) -> ViewTransitionElementResourceId {
        self.state.layers.LayerById(id).expect("source layer").ViewTransitionResourceId()
    }
    pub fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32) {
        self.host
            .DrawServices()
            .LogMaxTextureExceeded(maximum, width, height);
    }
}

/// The live tree DamageTracker::UpdateDamageTracking walks
/// (cc/trees/damage_tracker.cc). C2: the DamageContext trait it implements
/// moves with RenderSurfaceImpl/LayerImpl into compositor_draw.
pub struct DamageContext<'a> {
    tree: &'a LayerTreeImpl,
}
impl<'a> DamageContext<'a> {
    pub fn new(tree: &'a LayerTreeImpl, _host: &'a dyn LayerTreeHost) -> Self {
        Self { tree }
    }
}
impl DamageTrackerContext for DamageContext<'_> {
    type Trees = PropertyTrees;
    type Transform = Transform;
    type Surface = i32;
    type Layer = i32;
    type LayerIterator<'a>
        = LayerIds<'a>
    where
        Self: 'a;
    type SurfaceIterator<'a>
        = std::iter::Copied<std::slice::Iter<'a, i32>>
    where
        Self: 'a;
    fn layers(&self) -> Self::LayerIterator<'_> {
        self.tree.begin().map(layer_id)
    }
    fn property_trees(&self) -> &PropertyTrees {
        self.tree.property_trees()
    }
    fn hud_layer(&self) -> Option<i32> {
        self.tree.hud_layer().map(layer_id)
    }
    fn GetRenderSurfaceList(&self) -> Self::SurfaceIterator<'_> {
        self.tree.GetRenderSurfaceList().iter().copied()
    }
    fn GetRenderSurface(&self, effect: i32) -> Option<i32> {
        self.tree.GetRenderSurface(effect).map(|_| effect)
    }
    fn LowestCommonAncestorWithRenderSurface(&self, first: i32, second: i32) -> i32 {
        self.tree
            .property_trees()
            .effect_tree()
            .LowestCommonAncestorWithRenderSurface(first, second)
    }
    fn EffectTargetId(&self, effect_id: i32) -> i32 {
        self.tree
            .property_trees()
            .effect_tree()
            .Node(effect_id)
            .target_id
    }
    fn EffectTransformId(&self, effect_id: i32) -> i32 {
        self.tree
            .property_trees()
            .effect_tree()
            .Node(effect_id)
            .transform_id
    }
    fn layer(&self, id: i32) -> &dyn DamageLayer<Transform, i32, Trees = PropertyTrees> {
        self.tree.LayerById(id).expect("source live layer id")
    }
    fn surface(&self, id: i32) -> &dyn DamageSurface<Transform, i32, Trees = PropertyTrees> {
        self.tree
            .GetRenderSurface(id)
            .expect("source live surface id")
    }
    fn damage_tracker(&self, id: i32) -> &DamageTracker<i32> {
        self.tree
            .GetRenderSurface(id)
            .expect("source live surface id")
            .damage_tracker()
    }
    fn GetViewTransitionTransform(&self, shared: Rect, output: Rect) -> Transform {
        super::frame::GetViewTransitionTransform(shared, output)
    }
}

/// The live layer list and property trees the occlusion walk reads
/// (cc/trees/occlusion_tracker.cc). C2: the OcclusionContext trait it
/// implements moves with RenderSurfaceImpl/LayerImpl into compositor_draw.
pub struct OcclusionContext<'a> {
    layers: &'a cc_types::LayerList,
    trees: &'a PropertyTrees,
}
impl<'a> OcclusionContext<'a> {
    pub fn new(
        layers: &'a cc_types::LayerList,
        trees: &'a PropertyTrees,
        _surfaces: &'a [i32],
    ) -> Self {
        Self { layers, trees }
    }
}
impl OcclusionTrackerContext for OcclusionContext<'_> {
    type Trees = PropertyTrees;
    type Transform = Transform;
    type Surface = i32;
    type Layer = i32;
    fn property_trees(&self) -> &PropertyTrees {
        self.trees
    }
    fn surface(&self, id: i32) -> &dyn OcclusionRenderSurface<Transform, i32, Trees = PropertyTrees> {
        self.trees
            .effect_tree()
            .GetRenderSurface(id)
            .expect("source live surface id")
    }
    fn layer(&self, id: i32) -> &dyn OcclusionLayer<Transform, i32, Trees = PropertyTrees> {
        self.layers.LayerById(id).expect("source live layer id")
    }
    fn EffectHasRenderSurface(&self, id: i32) -> bool {
        self.trees.effect_tree().Node(id).HasRenderSurface()
    }
    fn EffectBlendMode(&self, id: i32) -> SkBlendMode {
        self.trees.effect_tree().Node(id).blend_mode
    }
}
impl OcclusionLayerTree<i32> for OcclusionContext<'_> {
    fn RootRenderSurface(&self) -> Option<i32> {
        LayerTreeImpl::RootRenderSurfaceForPropertyTrees(self.trees)
            .map(|surface| surface.EffectTreeIndex())
    }
}

// The draw-property walk lends these layer reads to RenderSurfaceImpl's
// content-rect steps (render_surface_impl.cc:296-434).
impl crate::cc::layers::render_surface_impl::SurfaceContentDraw for DrawContext<'_> {
    fn LayerDrawsContent(&self, layer: i32) -> bool {
        DrawContext::LayerDrawsContent(self, layer)
    }
    fn LayerRenderTarget(&self, layer: i32, queries: &SurfaceQueries<'_>) -> i32 {
        DrawContext::LayerRenderTarget(self, layer, queries)
    }
    fn LayerVisibleDrawableContentRect(&self, layer: i32) -> crate::adapter::geometry::Rect {
        DrawContext::LayerVisibleDrawableContentRect(self, layer)
    }
    fn LayerViewTransitionResourceId(
        &self,
        layer: i32,
    ) -> crate::adapter::property_types::ViewTransitionElementResourceId {
        DrawContext::LayerViewTransitionResourceId(self, layer)
    }
    fn enable_unbounded_element(&self) -> bool {
        DrawContext::enable_unbounded_element(self)
    }
    fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32) {
        DrawContext::LogMaxTextureExceeded(self, maximum, width, height)
    }
}
