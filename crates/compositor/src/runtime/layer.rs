//! The actual most-derived resident LayerImpl owner for the default CPU family.
//! Variants compose canonical classes; this enum stores no tree/context, keeps
//! no parallel layer state and performs only the source virtual projections.
use crate::runtime::owner_types as cc_types;
#[allow(unused_imports)]
use crate::runtime::owner_types::traits::*;
use crate::{
    adapter::layer_impl::LayerImplOwner,
    cc::layers::{
        layer_impl::LayerImpl,
        painted_scrollbar_layer_impl::PaintedScrollbarLayerImpl,
        picture_layer_impl::PictureLayerImpl,
        scrollbar_layer_impl_base::{ScrollbarLayerImplBase, ScrollbarLayerImplOwner},
        solid_color_layer_impl::SolidColorLayerImpl,
        solid_color_scrollbar_layer_impl::SolidColorScrollbarLayerImpl,
        surface_layer_impl::SurfaceLayerImpl,
    },
};

/// Only real canonical owners appear here. Unselected external Painted and
/// NinePatch constructors are capabilities rather than fabricated variants.
pub enum CompositorLayer {
    Base(LayerImpl),
    SolidColor(SolidColorLayerImpl),
    Surface(SurfaceLayerImpl),
    Picture(PictureLayerImpl),
    SolidColorScrollbar(SolidColorScrollbarLayerImpl),
    PaintedScrollbar(PaintedScrollbarLayerImpl),
}
impl LayerImplOwner
    for CompositorLayer
{
    fn impl_base(&self) -> &LayerImpl {
        match self {
            Self::Base(layer) => layer,
            Self::SolidColor(layer) => layer.base(),
            Self::Surface(layer) => layer.base(),
            Self::Picture(layer) => layer.base(),
            Self::SolidColorScrollbar(layer) => layer.base(),
            Self::PaintedScrollbar(layer) => layer.base(),
        }
    }
    fn impl_base_mut(&mut self) -> &mut LayerImpl {
        match self {
            Self::Base(layer) => layer,
            Self::SolidColor(layer) => layer.base_mut(),
            Self::Surface(layer) => layer.base_mut(),
            Self::Picture(layer) => layer.base_mut(),
            Self::SolidColorScrollbar(layer) => layer.base_mut(),
            Self::PaintedScrollbar(layer) => layer.base_mut(),
        }
    }
}
// Native static_cast<PictureLayerImpl*> of the most-derived owner.
impl CompositorLayer {
    pub fn picture_impl(&self) -> Option<&PictureLayerImpl> {
        if let Self::Picture(layer) = self {
            Some(layer)
        } else {
            None
        }
    }
    pub fn picture_impl_mut(&mut self) -> Option<&mut PictureLayerImpl> {
        if let Self::Picture(layer) = self {
            Some(layer)
        } else {
            None
        }
    }
}
impl ScrollbarLayerImplOwner
    for CompositorLayer
{
    fn AsScrollbarBase(&self) -> Option<&ScrollbarLayerImplBase> {
        match self {
            Self::SolidColorScrollbar(layer) => Some(layer.scrollbar_base()),
            Self::PaintedScrollbar(layer) => Some(layer.scrollbar_base()),
            _ => None,
        }
    }
    fn AsScrollbarBaseMutable(&mut self) -> Option<&mut ScrollbarLayerImplBase> {
        match self {
            Self::SolidColorScrollbar(layer) => Some(layer.scrollbar_base_mut()),
            Self::PaintedScrollbar(layer) => Some(layer.scrollbar_base_mut()),
            _ => None,
        }
    }
}

impl layerize_commit::push_properties::MainLayerImpl<cc_types::Main> for CompositorLayer {
    type ImplContext<'a>
        = crate::adapter::layer_impl::LayerImplContext<'a>
    where
        Self: 'a;
    fn SetTransformTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetTransformTreeIndex(index, impl_tree);
    }
    fn SetHasTransformNode(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetHasTransformNode(value, impl_tree);
    }
    fn SetEffectTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetEffectTreeIndex(index, impl_tree);
    }
    fn SetClipTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetClipTreeIndex(index, impl_tree);
    }
    fn SetScrollTreeIndex(&mut self, index: i32, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetScrollTreeIndex(index, impl_tree);
    }
    fn SetElementId(&mut self, element: ElementId, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetElementId(element, impl_tree);
    }
    fn SetBackgroundColor(
        &mut self,
        color: crate::adapter::layer_tree_impl::Color4f,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut().SetBackgroundColor(color, impl_tree);
    }
    fn SetSafeOpaqueBackgroundColor(
        &mut self,
        color: crate::adapter::layer_tree_impl::Color4f,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetSafeOpaqueBackgroundColor(color, impl_tree);
    }
    fn SetBounds(
        &mut self,
        bounds: &crate::adapter::geometry::Size,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut().SetBounds(*bounds, impl_tree);
    }
    fn SetOffsetToTransformParent(
        &mut self,
        offset: Vector2dF,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetOffsetToTransformParent(offset, impl_tree);
    }
    fn SetDrawsContent(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetDrawsContent(value, impl_tree);
    }
    fn SetHitTestOpaqueness(
        &mut self,
        value: crate::cc::input::hit_test_opaqueness::HitTestOpaqueness,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut().SetHitTestOpaqueness(value, impl_tree);
    }
    fn NoteLayerPropertyChanged(&mut self, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().NoteLayerPropertyChanged(impl_tree);
    }
    fn SetTouchActionRegion(
        &mut self,
        value: &crate::cc::layers::touch_action_region::TouchActionRegion<
            cc_types::RegionBackend,
        >,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetTouchActionRegion(value.clone(), impl_tree);
    }
    fn SetContentsOpaque(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetContentsOpaque(value, impl_tree);
    }
    fn SetContentsOpaqueForText(&mut self, value: bool, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut()
            .SetContentsOpaqueForText(value, impl_tree);
    }
    fn SetShouldCheckBackfaceVisibility(
        &mut self,
        value: bool,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetShouldCheckBackfaceVisibility(value, impl_tree);
    }
    fn LifecycleAllowsPropertyTreeAccess(&self, impl_tree: &mut Self::ImplContext<'_>) -> bool {
        impl_tree.tree.LifecycleAllowsPropertyTreeAccess()
    }
    fn UnionUpdateRect(&mut self, rect: &Rect, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().UnionUpdateRect(*rect, impl_tree);
    }
    fn UpdateDebugInfo(
        &mut self,
        info: Option<&mut crate::cc::layers::layer::LayerDebugInfo<cc_types::NodeId>>,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut().UpdateDebugInfo(info, impl_tree);
    }
    fn SetFilterQuality(&mut self, value: cc_types::FilterQuality, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetFilterQuality(value, impl_tree);
    }
    fn SetDynamicRangeLimit(
        &mut self,
        value: cc_types::DynamicRangeLimit,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut().SetDynamicRangeLimit(value, impl_tree);
    }
    fn SetMainThreadScrollHitTestRegion(
        &mut self,
        value: &crate::cc::base::region::Region<
            cc_types::RegionBackend,
        >,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetMainThreadScrollHitTestRegion(value, impl_tree);
    }
    fn SetNonCompositedScrollHitTestRects(
        &mut self,
        value: &[crate::cc::layers::scroll_hit_test_rect::ScrollHitTestRect],
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetNonCompositedScrollHitTestRects(value, impl_tree);
    }
    fn SetCaptureBounds(
        &mut self,
        value: &cc_types::RegionCaptureBounds,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetCaptureBounds(value.clone(), impl_tree);
    }
    fn SetTrackedElementRects(
        &mut self,
        value: &cc_types::TrackedElementRects,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetTrackedElementRects(value.clone(), impl_tree);
    }
    fn SetWheelEventHandlerRegion(
        &mut self,
        value: &crate::cc::base::region::Region<
            cc_types::RegionBackend,
        >,
        impl_tree: &mut Self::ImplContext<'_>,
    ) {
        self.impl_base_mut()
            .SetWheelEventHandlerRegion(value, impl_tree);
    }
    fn SetCanvasChildId(&mut self, value: ElementId, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().SetCanvasChildId(value, impl_tree);
    }
    fn ResetRareProperties(&mut self, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut().ResetRareProperties(impl_tree);
    }
    fn SetNeedsPushProperties(&mut self, value: u8, impl_tree: &mut Self::ImplContext<'_>) {
        self.impl_base_mut()
            .SetNeedsPushProperties(value, impl_tree);
    }
}
use crate::adapter::{
    geometry::{Rect, Vector2dF},
    input_types::ElementId,
};

use crate::adapter::{
    damage_context::DamageLayer,
    draw_property::{DrawLayer, DrawLayerMut, DrawTransform},
    geometry::Size,
    layer_impl::LayerType,
    layer_tree_impl::PropertyTreesFor,
    occlusion::OcclusionLayer,
    property_types::{MaskFilterInfo, ViewTransitionElementResourceId},
};
impl CompositorLayer {
    pub fn layer_type(&self) -> LayerType {
        match self {
            Self::Base(layer) => layer.GetLayerType(),
            Self::SolidColor(layer) => layer.GetLayerType(),
            Self::Surface(layer) => layer.GetLayerType(),
            Self::Picture(layer) => layer.GetLayerType(),
            Self::SolidColorScrollbar(layer) => layer.GetLayerType(),
            Self::PaintedScrollbar(layer) => layer.GetLayerType(),
        }
    }
    fn damage_rect(&self) -> Rect {
        match self {
            Self::Picture(layer) => layer.GetDamageRectForDispatch(),
            _ => self.impl_base().GetDamageRect(),
        }
    }
}
impl DrawLayer<cc_types::Transform> for CompositorLayer {
    type Types = crate::CompositorTypes;
    fn transform_tree_index(&self) -> i32 {
        self.impl_base().transform_tree_index()
    }
    fn effect_tree_index(&self) -> i32 {
        self.impl_base().effect_tree_index()
    }
    fn clip_tree_index(&self) -> i32 {
        self.impl_base().clip_tree_index()
    }
    fn offset_to_transform_parent(&self) -> Vector2dF {
        self.impl_base().offset_to_transform_parent()
    }
    fn draws_content(&self) -> bool {
        self.impl_base().draws_content()
    }
    fn should_check_backface_visibility(&self) -> bool {
        self.impl_base().should_check_backface_visibility()
    }
    fn is_clipped(&self) -> bool {
        self.impl_base().is_clipped()
    }
    fn clip_rect(&self) -> Rect {
        self.impl_base().clip_rect()
    }
    fn visible_layer_rect(&self) -> Rect {
        self.impl_base().visible_layer_rect()
    }
    fn contributes_to_drawn_render_surface(&self) -> bool {
        self.impl_base().contributes_to_drawn_render_surface()
    }
    fn ViewTransitionResourceId(&self) -> ViewTransitionElementResourceId {
        self.impl_base().ViewTransitionResourceId()
    }
    fn DebugName(&self) -> String {
        self.impl_base().DebugName()
    }
    fn render_target_effect_tree_index(&self, trees: &PropertyTreesFor) -> i32 {
        self.impl_base()
            .render_target_effect_tree_index_for_property_trees(trees)
    }
    fn render_target(&self, trees: &PropertyTreesFor) -> Option<i32> {
        let id = self
            .impl_base()
            .render_target_effect_tree_index_for_property_trees(trees);
        trees.effect_tree().GetRenderSurface(id).map(|_| id)
    }
    fn bounds(&self, trees: &PropertyTreesFor) -> Size {
        self.impl_base().bounds_for_property_trees(trees)
    }
    fn EnsureValidPropertyTreeIndices(&self, _trees: &PropertyTreesFor) {
        self.impl_base().EnsureValidPropertyTreeIndices()
    }
    fn target_space_transform(&self, _trees: &PropertyTreesFor) -> cc_types::Transform {
        self.impl_base()
            .draw_properties()
            .target_space_transform
            .clone()
    }
    fn IsViewTransitionContentLayer(&self) -> bool {
        self.layer_type() == LayerType::kViewTransitionContent
    }
}
impl DrawLayerMut<cc_types::Transform> for CompositorLayer {
    fn SetScreenSpaceTransform(&mut self, value: cc_types::Transform) {
        self.impl_base_mut()
            .draw_properties_mut()
            .screen_space_transform = value;
    }
    fn SetTargetSpaceTransform(&mut self, value: cc_types::Transform) {
        self.impl_base_mut()
            .draw_properties_mut()
            .target_space_transform = value;
    }
    fn SetScreenSpaceTransformIsAnimating(&mut self, value: bool) {
        self.impl_base_mut()
            .draw_properties_mut()
            .screen_space_transform_is_animating = value;
    }
    fn SetDrawOpacity(&mut self, value: f32) {
        self.impl_base_mut().draw_properties_mut().opacity = value;
    }
    fn SetIsClipped(&mut self, value: bool) {
        self.impl_base_mut().draw_properties_mut().is_clipped = value;
    }
    fn SetClipRect(&mut self, value: Rect) {
        self.impl_base_mut().draw_properties_mut().clip_rect = value;
    }
    fn SetVisibleLayerRect(&mut self, value: Rect) {
        self.impl_base_mut()
            .draw_properties_mut()
            .visible_layer_rect = value;
    }
    fn SetVisibleDrawableContentRect(&mut self, value: Rect) {
        self.impl_base_mut()
            .draw_properties_mut()
            .visible_drawable_content_rect = value;
    }
    fn SetMaskFilterInfo(&mut self, info: MaskFilterInfo, is_fast_rounded_corner: bool) {
        let draw = self.impl_base_mut().draw_properties_mut();
        draw.mask_filter_info = info;
        draw.is_fast_rounded_corner = is_fast_rounded_corner;
    }
    fn ApplyMaskFilterInfoTransform(&mut self, transform: &cc_types::Transform) {
        DrawTransform::ApplyMaskFilterInfo(
            transform,
            &mut self.impl_base_mut().draw_properties_mut().mask_filter_info,
        );
    }
    fn set_contributes_to_drawn_render_surface(&mut self, value: bool) {
        self.impl_base_mut()
            .set_contributes_to_drawn_render_surface(value)
    }
    fn set_raster_even_if_not_drawn(&mut self, value: bool) {
        self.impl_base_mut().set_raster_even_if_not_drawn(value)
    }
    // No represented variant is the specialized ViewTransitionContent owner;
    // the optional source subtype projection therefore remains None.
}
impl DamageLayer<cc_types::Transform, i32> for CompositorLayer {
    type Trees = PropertyTreesFor;
    fn id(&self) -> i32 {
        self.impl_base().id()
    }
    fn contributes_to_drawn_render_surface(&self) -> bool {
        self.impl_base().contributes_to_drawn_render_surface()
    }
    fn ViewTransitionResourceId(&self) -> ViewTransitionElementResourceId {
        self.impl_base().ViewTransitionResourceId()
    }
    fn update_rect(&self) -> Rect {
        *self.impl_base().update_rect()
    }
    fn visible_layer_rect(&self) -> Rect {
        self.impl_base().visible_layer_rect()
    }
    fn effect_tree_index(&self) -> i32 {
        self.impl_base().effect_tree_index()
    }
    fn transform_tree_index(&self) -> i32 {
        self.impl_base().transform_tree_index()
    }
    fn LayerPropertyChangedNotFromPropertyTrees(&self) -> bool {
        self.impl_base().LayerPropertyChangedNotFromPropertyTrees()
    }
    fn render_target_effect_tree_index(&self, trees: &PropertyTreesFor) -> i32 {
        self.impl_base()
            .render_target_effect_tree_index_for_property_trees(trees)
    }
    fn render_target(&self, trees: &PropertyTreesFor) -> i32 {
        self.impl_base()
            .render_target_effect_tree_index_for_property_trees(trees)
    }
    fn LayerPropertyChanged(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().LayerPropertyChangedForPropertyTrees(trees)
            || match self {
                // ScrollbarLayerImplBase tracks compositor-only opacity and
                // geometry mutations outside LayerImpl's generic flags. The
                // native virtual damage path treats those as a changed layer
                // so DamageTracker includes the thumb's visible rectangle.
                Self::SolidColorScrollbar(layer) => {
                    !layer.scrollbar_base().GetDamageReasons().empty()
                }
                Self::PaintedScrollbar(layer) => !layer.scrollbar_base().GetDamageReasons().empty(),
                _ => false,
            }
    }
    fn bounds(&self, trees: &PropertyTreesFor) -> Size {
        self.impl_base().bounds_for_property_trees(trees)
    }
    fn DrawTransform(&self, trees: &PropertyTreesFor) -> cc_types::Transform {
        self.impl_base().DrawTransformForPropertyTrees(trees)
    }
    fn LayerPropertyChangedFromPropertyTrees(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base()
            .LayerPropertyChangedFromPropertyTreesForPropertyTrees(trees)
    }
    fn GetDamageRect(&self) -> Rect {
        self.damage_rect()
    }
    fn GetDamageReasons(
        &self,
        trees: &PropertyTreesFor,
    ) -> crate::cc::trees::damage_reason::DamageReasonSet {
        match self {
            // ScrollbarLayerImplBase overrides LayerImpl::GetDamageReasons so
            // opacity-only fade frames damage the thumb even though the base
            // layer has no update rect. Preserve that most-derived dispatch.
            Self::SolidColorScrollbar(layer) => layer.scrollbar_base().GetDamageReasons(),
            Self::PaintedScrollbar(layer) => layer.scrollbar_base().GetDamageReasons(),
            _ => self
                .impl_base()
                .GetDamageReasonsForPropertyTrees(trees, || self.damage_rect()),
        }
    }
    fn GetEnclosingVisibleRectInTargetSpace(&self, trees: &PropertyTreesFor) -> Rect {
        match self {
            Self::Picture(layer) => layer.GetEnclosingVisibleRectForPropertyTrees(trees),
            _ => self
                .impl_base()
                .GetScaledEnclosingVisibleRectInTargetSpaceForPropertyTrees(1., trees),
        }
    }
}
impl OcclusionLayer<cc_types::Transform, i32> for CompositorLayer {
    type Trees = PropertyTreesFor;
    fn render_target(&self, trees: &PropertyTreesFor) -> i32 {
        self.impl_base()
            .render_target_effect_tree_index_for_property_trees(trees)
    }
    fn Is3dSorted(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().Is3dSortedForPropertyTrees(trees)
    }
    fn DrawTransform(&self, trees: &PropertyTreesFor) -> cc_types::Transform {
        self.impl_base().DrawTransformForPropertyTrees(trees)
    }
    fn effect_tree_index(&self) -> i32 {
        self.impl_base().effect_tree_index()
    }
    fn visible_layer_rect(&self) -> Rect {
        self.impl_base().visible_layer_rect()
    }
    fn is_clipped(&self) -> bool {
        self.impl_base().is_clipped()
    }
    fn clip_rect(&self) -> Rect {
        self.impl_base().clip_rect()
    }
    fn draw_opacity(&self) -> f32 {
        self.impl_base().draw_properties().opacity
    }
    fn MaskFilterInfoIsEmpty(&self) -> bool {
        self.impl_base()
            .draw_properties()
            .mask_filter_info
            .IsEmpty()
    }
    fn VisibleOpaqueRegion(&self) -> crate::cc::base::simple_enclosed_region::SimpleEnclosedRegion {
        self.impl_base().VisibleOpaqueRegion()
    }
}

use crate::adapter::layer_tree_impl::{
    LayerTreeLayerContext, LayerTreePictureContext, LayerTreePictureLayer,
};
use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
// Read-only native vtable projection used by base tracing. The source derived
// LayerType is queried on the actual owner; no tag/owner state is duplicated.
struct LayerReadVirtual<'a>(
    &'a CompositorLayer,
);
impl LayerImplVirtual
    for LayerReadVirtual<'_>
{
    fn GetLayerType(&self, _base: &LayerImpl) -> LayerType {
        self.0.layer_type()
    }
}
// Source: cc/layers/layer_impl.h virtuals LayerTreeImpl calls on its layers;
// the closed set of most-derived owners dispatches here.
impl CompositorLayer {
    pub fn AsHeadsUpDisplayLayer(&self) -> Option<&dyn crate::adapter::layer_tree_impl::LayerTreeHUD> {
        None
    }
    pub fn clip_tree_index(&self) -> i32 {
        self.impl_base().clip_tree_index()
    }
    pub fn effect_tree_index(&self) -> i32 {
        self.impl_base().effect_tree_index()
    }
    pub fn transform_tree_index(&self) -> i32 {
        self.impl_base().transform_tree_index()
    }
    pub fn has_touch_action_regions(&self) -> bool {
        self.impl_base().has_touch_action_regions()
    }
    pub fn visible_layer_rect(&self) -> Rect {
        self.impl_base().visible_layer_rect()
    }
    pub fn draws_content(&self) -> bool {
        self.impl_base().draws_content()
    }
    pub fn should_check_backface_visibility(&self) -> bool {
        self.impl_base().should_check_backface_visibility()
    }
    pub fn id(&self) -> i32 {
        self.impl_base().id()
    }
    pub fn element_id(&self) -> ElementId {
        self.impl_base().element_id()
    }
    pub fn contributes_to_drawn_render_surface(&self) -> bool {
        self.impl_base().contributes_to_drawn_render_surface()
    }
    pub fn bounds(&self, trees: &PropertyTreesFor) -> Size {
        self.impl_base().bounds_for_property_trees(trees)
    }
    pub fn ScreenSpaceTransform(&self, trees: &PropertyTreesFor) -> cc_types::Transform {
        self.impl_base().ScreenSpaceTransformForPropertyTrees(trees)
    }
    pub fn render_target_effect_tree_index(&self, trees: &PropertyTreesFor) -> i32 {
        self.impl_base()
            .render_target_effect_tree_index_for_property_trees(trees)
    }
    pub fn HitTestable(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().HitTestableForPropertyTrees(trees)
    }
    pub fn Is3dSorted(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().Is3dSortedForPropertyTrees(trees)
    }
    pub fn GetSortingContextId(&self, trees: &PropertyTreesFor) -> i32 {
        self.impl_base().GetSortingContextIdForPropertyTrees(trees)
    }
    pub fn OpaqueToHitTest(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().OpaqueToHitTestForPropertyTrees(trees)
    }
    pub fn DrawTransform(&self, trees: &PropertyTreesFor) -> cc_types::Transform {
        self.impl_base().DrawTransformForPropertyTrees(trees)
    }
    pub fn LayerPropertyChanged(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().LayerPropertyChangedForPropertyTrees(trees)
    }
    pub fn LayerPropertyChangedFromPropertyTrees(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base()
            .LayerPropertyChangedFromPropertyTreesForPropertyTrees(trees)
    }
    pub fn GetAllowedTouchAction(&self, rect: Rect) -> crate::cc::input::touch_action::TouchAction {
        self.impl_base()
            .touch_action_region()
            .GetAllowedTouchAction(&rect)
    }
    pub fn IsScrollerOrScrollbar(&self, trees: &PropertyTreesFor) -> bool {
        self.impl_base().IsScrollerOrScrollbarForPropertyTrees(
            matches!(self, Self::SolidColorScrollbar(_)),
            trees,
        )
    }
    pub fn GetAllTouchActionRegions(
        &self,
    ) -> &crate::cc::base::region::Region<cc_types::RegionBackend> {
        self.impl_base().GetAllTouchActionRegions()
    }
    pub fn wheel_event_handler_region(
        &self,
    ) -> &crate::cc::base::region::Region<cc_types::RegionBackend> {
        self.impl_base().wheel_event_handler_region()
    }
    pub fn main_thread_scroll_hit_test_region(
        &self,
    ) -> &crate::cc::base::region::Region<cc_types::RegionBackend> {
        self.impl_base().main_thread_scroll_hit_test_region()
    }
    pub fn non_composited_scroll_hit_test_rects(
        &self,
    ) -> Option<&[crate::cc::layers::scroll_hit_test_rect::ScrollHitTestRect]> {
        self.impl_base()
            .non_composited_scroll_hit_test_rects()
            .map(Vec::as_slice)
    }
    pub fn ResetChangeTracking(&mut self) {
        match self {
            Self::Picture(layer) => layer.ResetChangeTracking(),
            Self::SolidColorScrollbar(layer) => layer.scrollbar_base_mut().ResetChangeTracking(),
            Self::PaintedScrollbar(layer) => layer.scrollbar_base_mut().ResetChangeTracking(),
            _ => self.impl_base_mut().ResetChangeTracking(),
        }
    }
    pub fn SetOcclusionInContentSpace(
        &mut self,
        occlusion: crate::cc::trees::occlusion::Occlusion<cc_types::Transform>,
    ) {
        self.impl_base_mut()
            .draw_properties_mut()
            .occlusion_in_content_space = occlusion;
    }
    pub fn SetElementId(&mut self, id: ElementId, context: &mut cc_types::LayerContext<'_>) {
        context.WithBase(|c| self.impl_base_mut().SetElementId(id, c))
    }
    pub fn ReleaseResources(&mut self, context: &mut cc_types::LayerContext<'_>) {
        match self {
            Self::Picture(layer) => context.WithPicture(|c| layer.ReleaseResources(c)),
            _ => context.WithBase(|c| self.impl_base_mut().ReleaseResources(c)),
        }
    }
    pub fn ReleaseTileResources(&mut self, context: &mut cc_types::LayerContext<'_>) {
        match self {
            Self::Picture(layer) => context.WithPicture(|c| layer.ReleaseTileResources(c)),
            _ => context.WithBase(|c| self.impl_base_mut().ReleaseTileResources(c)),
        }
    }
    pub fn RecreateTileResources(&mut self, context: &mut cc_types::LayerContext<'_>) {
        match self {
            Self::Picture(layer) => context.WithPicture(|c| layer.RecreateTileResources(c)),
            _ => context.WithBase(|c| self.impl_base_mut().RecreateTileResources(c)),
        }
    }
    // Inherited source LayerImpl::OnPurgeMemory calls the actual virtual
    // ReleaseResources; it must retain Picture's derived dispatch.
    pub fn OnPurgeMemory(&mut self, context: &mut cc_types::LayerContext<'_>) {
        self.ReleaseResources(context)
    }
    pub fn SetInInvisibleLayerTree(&mut self) {
        LayerImplVirtual::SetInInvisibleLayerTree(&mut LayerImplBaseVirtual, self.impl_base_mut())
    }
    pub fn DidBecomeActive(&mut self, context: &mut cc_types::LayerContext<'_>) {
        context.WithBase(|c| {
            LayerImplVirtual::DidBecomeActive(&mut LayerImplBaseVirtual, self.impl_base_mut(), c)
        })
    }
    pub fn GetAllPrioritizedTilesForTracing(
        &mut self,
        out: &mut Vec<cc_types::PrioritizedTile>,
        context: &mut cc_types::LayerContext<'_>,
    ) {
        match self {
            Self::Picture(layer) => {
                context.WithPicture(|c| layer.GetAllPrioritizedTilesForTracing(out, c))
            }
            _ => self.impl_base().GetAllPrioritizedTilesForTracing(out),
        }
    }
    pub fn AsValueInto(&self, value: &mut cc_types::LayerTraceValue, context: &mut cc_types::LayerContext<'_>) {
        match self {
            Self::Picture(layer) => context.WithPicture(|c| layer.AsValueInto(value, c)),
            _ => context.WithBase(|c| {
                self.impl_base()
                    .AsValueInto(&LayerReadVirtual(self), value, c)
            }),
        }
    }
    pub fn NoteLayerPropertyChangedFromPropertyTrees(&mut self, context: &mut cc_types::LayerContext<'_>) {
        context.WithBase(|c| {
            self.impl_base_mut()
                .NoteLayerPropertyChangedFromPropertyTrees(c)
        })
    }
    pub fn set_is_inner_viewport_scroll_layer(&mut self) {
        self.impl_base_mut().set_is_inner_viewport_scroll_layer()
    }
    pub fn AsScrollbarLayer(&self) -> Option<&cc_types::ScrollbarLayer> {
        self.AsScrollbarBase()
    }
    pub fn AsScrollbarLayerMut(&mut self) -> Option<&mut cc_types::ScrollbarLayer> {
        self.AsScrollbarBaseMutable()
    }
    pub fn AsPictureLayer(&self) -> Option<&cc_types::PictureLayer> {
        self.picture_impl()
    }
    pub fn AsPictureLayerMut(&mut self) -> Option<&mut cc_types::PictureLayer> {
        self.picture_impl_mut()
    }
    pub fn Destroy(&mut self, context: &mut cc_types::LayerContext<'_>) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => {
                context.WithPicture(|c| layer.DestroyAfterTwinDetached(c.tiling))
            }
            Self::SolidColorScrollbar(layer) => {
                context.WithScrollbar(|c| layer.scrollbar_base_mut().Shutdown(c))
            }
            Self::PaintedScrollbar(layer) => {
                context.WithScrollbar(|c| layer.scrollbar_base_mut().Shutdown(c))
            }
            Self::Base(_) | Self::SolidColor(_) | Self::Surface(_) => {}
        }
    }
}
impl LayerTreePictureLayer for PictureLayerImpl {
    fn IdentityForDestruction(&self) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId {
        self.identity()
    }
    fn TwinForDestruction(
        &self,
    ) -> Option<crate::cc::layers::picture_layer_impl::PictureLayerImplId> {
        PictureLayerImpl::TwinForDestruction(self)
    }
    fn ClearTwinForDestruction(
        &mut self,
    ) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId {
        PictureLayerImpl::ClearTwinForDestruction(self)
    }
    fn HasValidTilePriorities(
        &self,
        context: &dyn crate::adapter::picture_layer_impl::PictureLayerReadContext,
    ) -> bool {
        self.HasValidTilePrioritiesWithReadContext(context)
    }
    fn AnnotateAnimatedImages(
        &self,
        map: &mut cc_types::AnimatedImageDriverMap,
        context: &dyn crate::adapter::picture_layer_impl::PictureLayerReadContext,
    ) {
        self.AnnotateAnimatedImagesWithReadContext(map, context)
    }
    fn ResetRasterScale(&mut self) {
        PictureLayerImpl::ResetRasterScale(self)
    }
    fn UpdateTiles(&mut self, context: &mut cc_types::PictureLayerContext<'_>) -> bool {
        context.WithPicture(|c| PictureLayerImpl::UpdateTiles(self, c))
    }
    fn ReleaseResources(&mut self, context: &mut cc_types::PictureLayerContext<'_>) {
        context.WithPicture(|c| PictureLayerImpl::ReleaseResources(self, c))
    }
    fn CommitPendingRasterSource(
        &mut self,
        updates: &mut Vec<i32>,
        context: &mut cc_types::PictureLayerContext<'_>,
    ) {
        context.WithPicture(|c| PictureLayerImpl::CommitPendingRasterSource(self, updates, c))
    }
    fn RegenerateDiscardableImageMap(&mut self, context: &mut cc_types::PictureLayerContext<'_>) {
        context.WithPicture(|c| PictureLayerImpl::RegenerateDiscardableImageMap(self, c))
    }
    fn InvalidateRegionForImages(
        &mut self,
        images: &std::collections::BTreeSet<cc_types::PaintImageId>,
        context: &mut cc_types::PictureLayerContext<'_>,
    ) -> crate::adapter::layer_tree_impl::ImageInvalidationResult {
        context.WithPicture(|c| PictureLayerImpl::InvalidateRegionForImages(self, images, c))
    }
    fn InvalidateRasterInducingScrolls(
        &mut self,
        scrolls: &std::collections::BTreeSet<ElementId>,
        context: &mut cc_types::PictureLayerContext<'_>,
    ) {
        context.WithPicture(|c| PictureLayerImpl::InvalidateRasterInducingScrolls(self, scrolls, c))
    }
}

// Native TreeSynchronizer virtual dispatch: only the actual most-derived
// owner is selected here; property-copy algorithms stay in canonical classes.
impl crate::adapter::tree_sync::SyncImplLayer for CompositorLayer {
    fn scroll_tree_index(&self) -> i32 {
        self.impl_base().scroll_tree_index()
    }
    fn CreateLayerImpl(
        &self,
        tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        c: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
    ) -> Box<Self> {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        if let Self::Picture(picture) = self {
            cc_types::WithPictureLayersContext(tree, c.host, |_, ctx| {
                ctx.WithPicture(|pc| picture.CreateLayerImpl(pc))
            })
        } else {
            cc_types::WithLayerImplContext(tree, c, |id, ctx| match self {
                Self::Base(layer) => layer.CreateLayerImpl(id, ctx),
                Self::SolidColor(layer) => layer.CreateLayerImpl(id, ctx),
                Self::Surface(layer) => layer.CreateLayerImpl(id, ctx),
                Self::SolidColorScrollbar(layer) => layer.CreateLayerImpl(id, ctx),
                Self::PaintedScrollbar(layer) => layer.CreateLayerImpl(id, ctx),
                Self::Picture(_) => unreachable!("picture handled by native constructor above"),
            })
        }
    }
    fn MovePropertiesToActiveLayer(
        &mut self,
        target: &mut Self,
        source: &cc_types::LayerSourceContext<'_>,
        c: &mut cc_types::LayerContext<'_>,
    ) {
        use crate::adapter::layer_tree_impl::{
            LayerTreeLayerContext, LayerTreePictureContext, LayerTreeSourceContext,
        };
        match self {
            Self::Picture(layer) => {
                let Self::Picture(target) = target else {
                    panic!("native PictureLayerImpl target subtype")
                };
                source.WithPictureSource(|sc| {
                    c.WithPicture(|tc| layer.MovePropertiesToActiveLayer(target, sc, tc))
                });
            }
            Self::SolidColorScrollbar(layer) => {
                let Self::SolidColorScrollbar(target) = target else {
                    panic!("native SolidColorScrollbarLayerImpl target subtype")
                };
                source.WithBaseSource(|sc| {
                    c.WithScrollbar(|tc| layer.CopyPropertiesTo(target, sc, tc))
                });
            }
            Self::PaintedScrollbar(layer) => {
                let Self::PaintedScrollbar(target) = target else {
                    panic!("native PaintedScrollbarLayerImpl target subtype")
                };
                source.WithBaseSource(|sc| {
                    c.WithScrollbar(|tc| layer.CopyPropertiesTo(target, sc, tc))
                });
            }
            Self::Surface(layer) => {
                let Self::Surface(target) = target else {
                    panic!("native SurfaceLayerImpl target subtype")
                };
                source.WithBaseSource(|sc| c.WithBase(|tc| layer.CopyPropertiesTo(target, sc, tc)));
            }
            _ => source.WithBaseSource(|sc| {
                c.WithBase(|tc| {
                    self.impl_base()
                        .CopyPropertiesTo(target.impl_base_mut(), sc, tc)
                })
            }),
        }
    }
}
impl
    crate::adapter::tree_sync::SyncPictureLayer for PictureLayerImpl
{
    fn id(&self) -> i32 {
        self.base().id()
    }
}

// The CPU family's only represented scrollbar subtype is SolidColorScrollbar,
// whose source GetScrollbarAnimator inherits the canonical base style query.
// Painted/NinePatch owners have no fabricated projection into this family.
impl
    crate::adapter::layer_tree_impl::LayerTreeScrollbarGeometry for ScrollbarLayerImplBase
{
    fn is_overlay_scrollbar(&self) -> bool {
        self.is_overlay_scrollbar()
    }
    fn thumb_thickness_scale_factor(&self) -> f32 {
        self.thumb_thickness_scale_factor()
    }
    fn SetThumbThicknessScaleFactor(
        &mut self,
        value: f32,
        c: &mut dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    ) {
        let (base, mut fields) = self.SplitGeometryFields();
        fields.SetThumbThicknessScaleFactor(base, value, c);
    }

    fn orientation(&self) -> crate::cc::input::scrollbar::ScrollbarOrientation {
        self.orientation()
    }
    fn SetCurrentPos(
        &mut self,
        value: f32,
        c: &mut dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    ) {
        let (base, mut fields) = self.SplitGeometryFields();
        fields.SetCurrentPos(base, value, c);
    }
    fn SetClipLayerLength(
        &mut self,
        value: f32,
        c: &mut dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    ) {
        let (base, mut fields) = self.SplitGeometryFields();
        fields.SetClipLayerLength(base, value, c, |c| c.ScrollbarAnimator());
    }
    fn SetScrollLayerLength(
        &mut self,
        value: f32,
        c: &mut dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    ) {
        let (base, mut fields) = self.SplitGeometryFields();
        fields.SetScrollLayerLength(base, value, c, |c| c.ScrollbarAnimator());
    }
    fn SetVerticalAdjust(
        &mut self,
        value: f32,
        c: &mut dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryContext,
    ) {
        let (base, mut fields) = self.SplitGeometryFields();
        fields.SetVerticalAdjust(base, value, c);
    }
}
impl
    crate::adapter::layer_tree_impl::LayerTreeScrollbar for ScrollbarLayerImplBase
{
    fn id(&self) -> i32 {
        self.base().id()
    }

    fn scroll_element_id(&self) -> crate::adapter::input_types::ElementId {
        self.scroll_element_id()
    }
    fn GetScrollbarAnimator(
        &self,
        c: &dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryStyle,
    ) -> crate::cc::trees::layer_tree_settings::ScrollbarAnimator {
        self.GetScrollbarAnimatorWithStyle(c)
    }
    fn IsFluentOverlayScrollbarEnabled(
        &self,
        c: &dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarGeometryStyle,
    ) -> bool {
        self.IsFluentOverlayScrollbarEnabledWithStyle(c)
    }
    fn SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        opacity: f32,
        fade_out: bool,
        c: &mut dyn crate::adapter::scrollbar_layer_impl_base::ScrollbarOpacityContext,
    ) {
        self.SetOverlayScrollbarLayerOpacityAnimatedWithContext(opacity, fade_out, c);
    }
    fn Opacity(&self, p: &crate::adapter::layer_tree_impl::PropertyTreesFor) -> f32 {
        self.base().OpacityForPropertyTrees(p)
    }
    fn has_find_in_page_tickmarks(&self) -> bool {
        self.has_find_in_page_tickmarks()
    }
}

impl CompositorLayer {
    pub fn ScrollBy(
        &mut self,
        scroll: crate::adapter::geometry::Vector2dF,
        c: &mut crate::adapter::layer_impl::LayerImplScrollContext<'_>,
    ) -> crate::adapter::geometry::Vector2dF {
        if let Self::SolidColorScrollbar(layer) = self {
            let (base, mut geometry) = layer.scrollbar_base_mut().SplitGeometryFields();
            base.ScrollByWithGeometry(scroll, Some(&mut geometry), c)
        } else if let Self::PaintedScrollbar(layer) = self {
            let (base, mut geometry) = layer.scrollbar_base_mut().SplitGeometryFields();
            base.ScrollByWithGeometry(scroll, Some(&mut geometry), c)
        } else {
            self.impl_base_mut().ScrollBy(scroll, c)
        }
    }
    pub fn SetCurrentScrollOffset(
        &mut self,
        offset: crate::adapter::geometry::PointF,
        c: &mut crate::adapter::layer_impl::LayerImplScrollContext<'_>,
    ) {
        if let Self::SolidColorScrollbar(layer) = self {
            let (base, mut geometry) = layer.scrollbar_base_mut().SplitGeometryFields();
            base.SetCurrentScrollOffsetWithGeometry(offset, Some(&mut geometry), c)
        } else if let Self::PaintedScrollbar(layer) = self {
            let (base, mut geometry) = layer.scrollbar_base_mut().SplitGeometryFields();
            base.SetCurrentScrollOffsetWithGeometry(offset, Some(&mut geometry), c)
        } else {
            self.impl_base_mut().SetCurrentScrollOffset(offset, c)
        }
    }
}

impl crate::adapter::layer_tree_host_impl::HostTilePictureLayer
    for crate::cc::layers::picture_layer_impl::PictureLayerImpl
{
    fn ResidentDisplayTiling(
        &self,
        id: compositor_tile::tile_types::PictureLayerTilingId,
    ) -> Option<&dyn crate::adapter::layer_tree_host_impl::HostDisplayTileTiling> {
        self.picture_layer_tiling_set()
            .TilingByIdIfPresent(id)
            .map(|tiling| {
                &**tiling as &dyn crate::adapter::layer_tree_host_impl::HostDisplayTileTiling
            })
    }
    fn should_batch_updated_tiles(&self) -> bool {
        self.should_batch_updated_tiles()
    }
    fn ResidentTilingTree(
        &self,
        id: compositor_tile::tile_types::PictureLayerTilingId,
    ) -> Option<crate::cc::tiles::tile_priority::WhichTree> {
        self.picture_layer_tiling_set()
            .TilingByIdIfPresent(id)
            .map(|tiling| tiling.tree())
    }
}
impl crate::adapter::layer_tree_host_impl::HostTileLayer for CompositorLayer {
    fn NotifyTileStateChanged(
        &mut self,
        tile: &cc_types::Tile,
        damage: bool,
        c: &mut cc_types::PictureLayerContext<'_>,
    ) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => c.WithPicture(|context| {
                layer.NotifyTileStateChanged(tile, damage, &mut context.BaseContext())
            }),
            // Source cc/layers/layer_impl.h:169 base virtual is empty.
            _ => {}
        }
    }
}

use super::metadata::{
    RegionCaptureBounds, TrackedElementFeature, TrackedElementRect, TrackedElementRects,
};
use crate::adapter::layer_tree_host_impl::{
    HostDrawLayer,   HostMetadataLayer,
};

type TrackedFlagIter<'a> =
    std::iter::Map<std::slice::Iter<'a, TrackedElementRect>, fn(&TrackedElementRect) -> bool>;
type TrackedListIter<'a> = std::iter::Flatten<
    std::option::IntoIter<
        std::iter::Map<
            std::collections::btree_map::Values<'a, TrackedElementFeature, Vec<TrackedElementRect>>,
            fn(&Vec<TrackedElementRect>) -> TrackedFlagIter<'_>,
        >,
    >,
>;
fn tracked_flag(rect: &TrackedElementRect) -> bool {
    rect.should_exclude_fixed_and_sticky_occlusions
}
fn tracked_flags(rects: &Vec<TrackedElementRect>) -> TrackedFlagIter<'_> {
    rects
        .iter()
        .map(tracked_flag as fn(&TrackedElementRect) -> bool)
}

impl HostDrawLayer for CompositorLayer {
    type TrackedRectLists<'a>
        = TrackedListIter<'a>
    where
        Self: 'a;
    type TrackedRectList<'a>
        = TrackedFlagIter<'a>
    where
        Self: 'a;
    fn tracked_element_rects_empty(&self) -> Option<bool> {
        self.impl_base()
            .tracked_element_rects()
            .map(|rects| rects.0.is_empty())
    }
    fn tracked_element_rects(&self) -> Self::TrackedRectLists<'_> {
        self.impl_base()
            .tracked_element_rects()
            .map(|rects| {
                rects
                    .0
                    .values()
                    .map(tracked_flags as fn(&Vec<TrackedElementRect>) -> TrackedFlagIter<'_>)
            })
            .into_iter()
            .flatten()
    }
    fn WillDraw(
        &mut self,
        mode: crate::cc::layers::draw_mode::DrawMode,
        c: &mut cc_types::PictureLayerContext<'_>,
    ) -> bool {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        c.WithPicture(|context| self.impl_base().WillDraw(mode, &context.BaseContext()))
    }
    fn layer_tree_impl_id(&self) -> crate::adapter::layer_tree_impl::LayerTreeId {
        self.impl_base().tree_id()
    }
    fn NotifyKnownResourceIdsBeforeAppendQuads(
        &mut self,
        ids: &std::collections::BTreeSet<
            crate::adapter::property_types::ViewTransitionElementResourceId,
        >,
    ) {
        use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
        LayerImplBaseVirtual.NotifyKnownResourceIdsBeforeAppendQuads(self.impl_base_mut(), ids);
    }
    fn AppendQuads(
        &mut self,
        append: &crate::cc::layers::append_quads_context::AppendQuadsContext,
        pass: &mut cc_types::RenderPass,
        data: &mut crate::cc::layers::append_quads_data::AppendQuadsData<cc_types::SurfaceId>,
        c: &mut cc_types::PictureLayerContext<'_>,
    ) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        c.WithPicture(|context| match self {
            Self::Picture(layer) => layer.AppendQuads(append, pass, data, context),
            Self::SolidColor(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::Surface(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::SolidColorScrollbar(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::PaintedScrollbar(layer) => {
                layer.AppendQuads(append, pass, data, &mut context.BaseContext())
            }
            Self::Base(layer) => {
                use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
                LayerImplBaseVirtual.AppendQuads(
                    layer,
                    append,
                    pass,
                    data,
                    &mut context.BaseContext(),
                );
            }
        });
    }
    fn HasMissingTiles(&self, c: &mut cc_types::PictureLayerContext<'_>) -> bool {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => {
                c.WithPicture(|context| layer.HasMissingTiles(&context.BaseContext()))
            }
            _ => self.impl_base().HasMissingTiles(),
        }
    }
    fn screen_space_transform_is_animating(&self) -> bool {
        self.impl_base().screen_space_transform_is_animating()
    }
    fn ComputeCheckerboardedNeedsRecord(&mut self, c: &mut cc_types::PictureLayerContext<'_>) -> bool {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        match self {
            Self::Picture(layer) => {
                c.WithPicture(|context| layer.ComputeCheckerboardedNeedsRecord(context))
            }
            _ => self.impl_base_mut().ComputeCheckerboardedNeedsRecord(),
        }
    }
}
impl HostMetadataLayer for CompositorLayer {
    fn tracked_element_rects_value(&self) -> Option<&TrackedElementRects> {
        self.impl_base().tracked_element_rects()
    }
    fn capture_bounds(&self) -> Option<&RegionCaptureBounds> {
        self.impl_base().capture_bounds()
    }
    fn draw_opacity(&self) -> f32 {
        self.impl_base().draw_opacity()
    }
    fn DidBeginTracing(&mut self) {
        match self {
            Self::Picture(layer) => layer.DidBeginTracing(),
            _ => self.impl_base_mut().DidBeginTracing(),
        }
    }
    fn DidDraw(&mut self, c: &mut cc_types::PictureLayerContext<'_>) {
        use crate::adapter::layer_tree_impl::LayerTreePictureContext;
        c.WithPicture(|context| match self {
            Self::Picture(layer) => layer.DidDraw(context),
            _ => {
                use crate::cc::layers::layer_impl::{LayerImplBaseVirtual, LayerImplVirtual};
                LayerImplBaseVirtual.DidDraw(self.impl_base_mut(), &mut context.BaseContext());
            }
        });
    }
}

// Concrete over the one Skia value backend: the main PictureLayer pushes the
// concrete cc::RasterSource (RasterSourceStorage<SkRegion>).
type CpuLayer = CompositorLayer;
impl layerize_commit::layers::picture_layer::PictureLayerImplTarget for CpuLayer {
    fn set_has_non_animated_image_update_rect(&mut self) {
        self.picture_impl_mut()
            .expect("native Picture target")
            .set_has_non_animated_image_update_rect()
    }
    fn set_gpu_raster_max_texture_size(
        &mut self,
        size: crate::adapter::geometry::Size,
        tree: &mut Self::ImplContext<'_>,
    ) {
        self.picture_impl_mut()
            .expect("native Picture target")
            .set_gpu_raster_max_texture_size(size, tree)
    }
    fn SetIsBackdropFilterMask(&mut self, value: bool, tree: &mut Self::ImplContext<'_>) {
        self.picture_impl_mut()
            .expect("native Picture target")
            .SetIsBackdropFilterMask(value, tree)
    }
    fn StageNewRasterSourceForCommit(
        &mut self,
        source: std::sync::Arc<cc_raster::raster_source::RasterSourceStorage<super::skia::SkRegion>>,
        invalidation: crate::cc::base::region::Region<super::skia::SkRegion>,
    ) {
        self.picture_impl_mut()
            .expect("native Picture target")
            .StageNewRasterSourceForCommit(source, invalidation)
    }
    fn set_should_batch_updated_tiles(&mut self) {
        self.picture_impl_mut()
            .expect("native Picture target")
            .set_should_batch_updated_tiles()
    }
}
