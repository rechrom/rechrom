//! Source scrollbar virtual dispatch on the actual resident selected layer.
//! No layer/tree handle carries state; every operation borrows the current LTI.
use super::{engine_factory::FactoryCapabilities, layer::CompositorLayer};
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Size;
use compositor_input::input_types::InputLayerId;
use compositor_input::input_types::ElementId;
use compositor_layers::cc::layers::layer_impl::context::LayerImplPushContext;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplLayerServices;
use compositor_trees::cc::trees::layer_tree_impl::services::LayerTreeId;
use compositor_trees::cc::trees::layer_tree_impl::services::PropertyTreesFor;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryRead;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarOpacityContext;
use crate::cc::input::scrollbar::ScrollbarOrientation;
use crate::cc::input::scrollbar::ScrollbarPart;
use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase;
use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplOwner;
use crate::cc::layers::solid_color_scrollbar_layer_impl::SolidColorScrollbarLayerImpl;
use crate::cc::trees::layer_tree_impl::LayerTreeImpl;
use crate::cc::trees::layer_tree_settings::LayerTreeSettings;
use crate::cc::trees::layer_tree_settings::ScrollbarAnimator;
use std::{collections::BTreeSet, sync::Arc};

pub(crate) struct ScrollbarLayerServices {
    capabilities: Arc<FactoryCapabilities>,
    settings: LayerTreeSettings,
}
struct Read<'a> {
    trees: &'a PropertyTreesFor,
    settings: &'a LayerTreeSettings,
}
impl ScrollbarGeometryStyle for Read<'_> {
    fn ScrollbarAnimator(&self) -> ScrollbarAnimator {
        self.settings.scrollbar_animator
    }
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool {
        self.settings.enable_fluent_overlay_scrollbar
    }
}
impl ScrollbarGeometryRead for Read<'_> {
    fn PropertyTrees(&self) -> &PropertyTreesFor {
        self.trees
    }
    fn Settings(&self) -> &LayerTreeSettings {
        self.settings
    }
}
struct Mutation<'a> {
    id: LayerTreeId,
    trees: &'a mut PropertyTreesFor,
    draw: &'a mut bool,
    push: &'a mut BTreeSet<i32>,
    capabilities: &'a FactoryCapabilities,
    settings: &'a LayerTreeSettings,
}
impl LayerImplPushContext for Mutation<'_> {
    fn id(&self) -> LayerTreeId {
        self.id
    }
    fn IsActiveTree(&self) -> bool {
        self.trees.is_active()
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.capabilities.picture.settings.trees_in_viz && !self.settings.trees_in_viz_in_viz_process
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.capabilities.picture.cc_slimming
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.push.insert(id);
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.draw = true;
    }
}
impl ScrollbarOpacityContext for Mutation<'_> {
    fn trees_in_viz_in_viz_process(&self) -> bool {
        self.settings.trees_in_viz_in_viz_process
    }
    fn TreeAnimationsInVizInVizProcess(&self) -> bool {
        self.capabilities.picture.settings.tree_animations_in_viz
            && self.settings.trees_in_viz_in_viz_process
    }
    fn property_trees_mut(&mut self) -> &mut PropertyTreesFor {
        self.trees
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.draw = true;
    }
}
impl ScrollbarLayerServices {
    pub(crate) fn new(capabilities: Arc<FactoryCapabilities>, settings: LayerTreeSettings) -> Self {
        Self {
            capabilities,
            settings,
        }
    }
    fn With<R>(
        &self,
        tree: &LayerTreeImpl,
        id: &InputLayerId,
        callback: impl FnOnce(&ScrollbarLayerImplBase, &Read<'_>) -> R,
    ) -> R {
        assert_eq!(tree.id, id.tree);
        let layer = tree.LayerById(id.id).expect("source live scrollbar layer");
        let base = layer
            .AsScrollbarBase()
            .expect("source ToScrollbarLayer subtype");
        assert_eq!(base.base().tree_id(), tree.id);
        callback(
            base,
            &Read {
                trees: tree.property_trees(),
                settings: &self.settings,
            },
        )
    }
    fn Geometry<R>(
        &self,
        tree: &LayerTreeImpl,
        id: &InputLayerId,
        callback: impl FnOnce(&SolidColorScrollbarLayerImpl, &Read<'_>) -> R,
    ) -> R {
        assert_eq!(tree.id, id.tree);
        let CompositorLayer::SolidColorScrollbar(layer) =
            tree.LayerById(id.id).expect("source live scrollbar layer")
        else {
            panic!("source scrollbar subtype outside the configured CPU family")
        };
        callback(
            layer,
            &Read {
                trees: tree.property_trees(),
                settings: &self.settings,
            },
        )
    }
    fn Mutate<R>(
        &self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
        callback: impl FnOnce(&mut ScrollbarLayerImplBase, &mut Mutation<'_>) -> R,
    ) -> R {
        assert_eq!(tree.id, id.tree);
        let (layers, fields) = tree.SplitLayerTreeFields();
        layers.WithStorageAndTracking(|storage, tracking| {
            let layer = storage
                .find_mut(id.id)
                .expect("source live scrollbar layer")
                .AsScrollbarBaseMutable()
                .expect("source ToScrollbarLayer subtype");
            let mut context = Mutation {
                id: fields.id,
                trees: fields.property_trees,
                draw: fields.needs_update_draw_properties,
                push: tracking.should_push_properties,
                capabilities: &self.capabilities,
                settings: &self.settings,
            };
            callback(layer, &mut context)
        })
    }
}
impl HostImplLayerServices for ScrollbarLayerServices {
    fn Layer_Scrollbar_orientation(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> ScrollbarOrientation {
        self.With(tree, layer, |base, _c| base.orientation())
    }
    fn Layer_Scrollbar_scroll_element_id(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> ElementId {
        self.With(tree, layer, |base, _c| base.scroll_element_id())
    }
    fn Layer_Scrollbar_OverlayScrollbarOpacity(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.With(tree, layer, |base, c| base.OverlayScrollbarOpacity(c))
    }
    fn Layer_Scrollbar_UsesAuraOverlayAnimator(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.With(tree, layer, |base, c| {
            base.GetScrollbarAnimatorWithStyle(c) == ScrollbarAnimator::AURA_OVERLAY
        })
    }
    fn Layer_Scrollbar_has_find_in_page_tickmarks(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.With(tree, layer, |base, _c| base.has_find_in_page_tickmarks())
    }
    fn Layer_Scrollbar_JumpOnTrackClick(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.With(tree, layer, |base, _c| base.JumpOnTrackClick())
    }
    fn Layer_Scrollbar_current_pos(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.With(tree, layer, |base, _c| base.current_pos())
    }
    fn Layer_Scrollbar_scroll_layer_length(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.With(tree, layer, |base, _c| base.scroll_layer_length())
    }
    fn Layer_Scrollbar_SupportsDragSnapBack(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.With(tree, layer, |base, _c| base.SupportsDragSnapBack())
    }
    fn Layer_Scrollbar_ForwardTrackRect(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.With(tree, layer, |base, _c| base.ForwardTrackRect())
    }
    fn Layer_Scrollbar_BackTrackRect(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.With(tree, layer, |base, _c| base.BackTrackRect())
    }
    fn Layer_Scrollbar_BackButtonRect(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.With(tree, layer, |base, _c| base.BackButtonRect())
    }
    fn Layer_Scrollbar_ForwardButtonRect(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Rect {
        self.With(tree, layer, |base, _c| base.ForwardButtonRect())
    }
    fn Layer_Scrollbar_ScreenSpaceTransform(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> super::geometry::Transform<super::skia::SkRegion> {
        self.With(tree, layer, |base, c| {
            base.base().ScreenSpaceTransformForPropertyTrees(c.trees)
        })
    }
    fn Layer_Scrollbar_is_overlay_scrollbar(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.With(tree, layer, |base, _c| base.is_overlay_scrollbar())
    }
    fn Layer_Scrollbar_bounds(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> Size {
        self.With(tree, layer, |base, c| {
            base.base().bounds_for_property_trees(c.trees)
        })
    }
    fn Layer_Scrollbar_CanScrollOrientation(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> bool {
        self.With(tree, layer, |base, c| base.CanScrollOrientation(c))
    }
    fn Layer_Scrollbar_thumb_thickness_scale_factor(
        &mut self,
        tree: &mut LayerTreeImpl,
        layer: &InputLayerId,
    ) -> f32 {
        self.With(tree, layer, |base, _c| base.thumb_thickness_scale_factor())
    }
    fn Layer_Scrollbar_ComputeThumbQuadRect(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
    ) -> Rect {
        self.Geometry(tree, id, |layer, c| {
            layer
                .scrollbar_base()
                .ComputeThumbQuadRect(&layer.Geometry(), c)
        })
    }
    fn Layer_Scrollbar_ThumbThickness(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
    ) -> i32 {
        self.Geometry(tree, id, |layer, c| layer.ThumbThickness(c))
    }
    fn Layer_Scrollbar_ThumbLength(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
    ) -> i32 {
        self.Geometry(tree, id, |layer, c| {
            layer.scrollbar_base().ThumbLength(&layer.Geometry(), c)
        })
    }
    fn Layer_Scrollbar_TrackLength(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
    ) -> f32 {
        self.Geometry(tree, id, |layer, c| layer.TrackLength(c))
    }
    fn Layer_Scrollbar_ComputeHitTestableExpandedThumbQuadRect(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
    ) -> Rect {
        self.Geometry(tree, id, |layer, c| {
            layer
                .scrollbar_base()
                .ComputeHitTestableExpandedThumbQuadRect(&layer.Geometry(), c)
        })
    }
    fn Layer_Scrollbar_IdentifyScrollbarPart(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
        position: PointF,
    ) -> ScrollbarPart {
        self.Geometry(tree, id, |layer, c| {
            layer
                .scrollbar_base()
                .IdentifyScrollbarPart(&layer.Geometry(), position, c)
        })
    }
    fn Layer_Scrollbar_device_scale_factor(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
    ) -> f32 {
        assert_eq!(tree.id, id.tree);
        tree.device_scale_factor()
    }
    fn Layer_Scrollbar_SetThumbThicknessScaleFactor(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
        scale: f32,
    ) {
        self.Mutate(tree, id, |layer, c| {
            let (base, mut fields) = layer.SplitGeometryFields();
            fields.SetThumbThicknessScaleFactor(base, scale, c);
        });
    }
    fn Layer_Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        tree: &mut LayerTreeImpl,
        id: &InputLayerId,
        opacity: f32,
        fade: bool,
    ) {
        self.Mutate(tree, id, |layer, c| {
            layer.SetOverlayScrollbarLayerOpacityAnimatedWithContext(opacity, fade, c)
        });
    }
}
