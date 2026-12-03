//! Call-scoped actual scrollbar tree fields and callbacks; no owner is retained.
use compositor_input::input_types::ElementId;
use crate::cc::layers::layer_impl::context::LayerImplContext;
use crate::cc::layers::layer_impl::context::LayerImplServices;
use crate::cc::layers::layer_impl::context::LayerImplTree;
use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase;
// Kept: LayerImpl::layer_tree_impl() upward call (scrollbar registration on
// LayerTreeImpl, implemented in compositor_trees).
pub trait ScrollbarLayerImplTree: LayerImplTree {
    /// Source LayerTreeImpl::{UnregisterScrollbar,RegisterScrollbar}. The
    /// receiver is the actual split-borrowed resident layer, including callbacks.
    fn UnregisterScrollbar(&mut self, layer: &mut ScrollbarLayerImplBase);
    fn RegisterScrollbar(&mut self, layer: &mut ScrollbarLayerImplBase);
    fn RequestShowScrollbars(&mut self, element: ElementId);
    fn TreeAnimationsInVizInVizProcess(&self) -> bool;
}
pub struct ScrollbarLayerImplContext<'a> {
    pub tree: &'a mut dyn ScrollbarLayerImplTree,
    pub services: &'a mut dyn LayerImplServices,
}
impl ScrollbarLayerImplContext<'_> {
    pub fn Base(&mut self) -> LayerImplContext<'_> {
        LayerImplContext {
            tree: self.tree,
            services: self.services,
        }
    }
}

/// Style is read directly at the source call point. It is never cached on a
/// scrollbar geometry view or copied into a second state object.
pub trait ScrollbarGeometryStyle {
    fn ScrollbarAnimator(&self) -> crate::cc::trees::layer_tree_settings::ScrollbarAnimator;
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool;
}
pub trait ScrollbarGeometryContext:
    crate::cc::layers::layer_impl::context::LayerImplPushContext + ScrollbarGeometryStyle
{
    fn RequestShowScrollbars(&mut self, element: ElementId);
}
impl crate::cc::layers::layer_impl::context::LayerImplPushContext
    for ScrollbarLayerImplContext<'_>
{
    fn id(&self) -> crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeId {
        self.tree.id()
    }
    fn IsActiveTree(&self) -> bool {
        self.tree.IsActiveTree()
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.tree.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.tree.IsCCSlimmingEnabled()
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.tree.AddLayerShouldPushProperties(id)
    }
    fn set_needs_update_draw_properties(&mut self) {
        self.tree.set_needs_update_draw_properties()
    }
}
impl ScrollbarGeometryStyle for ScrollbarLayerImplContext<'_> {
    fn ScrollbarAnimator(&self) -> crate::cc::trees::layer_tree_settings::ScrollbarAnimator {
        self.tree.settings().scrollbar_animator
    }
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool {
        self.tree.settings().enable_fluent_overlay_scrollbar
    }
}
impl ScrollbarGeometryStyle for crate::cc::layers::layer_impl::context::LayerImplContext<'_> {
    fn ScrollbarAnimator(&self) -> crate::cc::trees::layer_tree_settings::ScrollbarAnimator {
        self.tree.settings().scrollbar_animator
    }
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool {
        self.tree.settings().enable_fluent_overlay_scrollbar
    }
}
impl ScrollbarGeometryContext for ScrollbarLayerImplContext<'_> {
    fn RequestShowScrollbars(&mut self, id: ElementId) {
        self.tree.RequestShowScrollbars(id)
    }
}

/// Exact properties touched by native scrollbar opacity updates. No layer
/// table, input owner, task client or callback registration is exposed here.
pub trait ScrollbarOpacityContext {
    fn trees_in_viz_in_viz_process(&self) -> bool;
    fn TreeAnimationsInVizInVizProcess(&self) -> bool;
    fn property_trees_mut(&mut self) -> &mut crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
    fn set_needs_update_draw_properties(&mut self);
}
impl ScrollbarOpacityContext for ScrollbarLayerImplContext<'_> {
    fn trees_in_viz_in_viz_process(&self) -> bool {
        self.tree.settings().trees_in_viz_in_viz_process
    }
    fn TreeAnimationsInVizInVizProcess(&self) -> bool {
        self.tree.TreeAnimationsInVizInVizProcess()
    }
    fn property_trees_mut(&mut self) -> &mut crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor {
        self.tree.property_trees_mut()
    }
    fn set_needs_update_draw_properties(&mut self) {
        self.tree.set_needs_update_draw_properties()
    }
}

/// The source LTI registration body borrows its actual registry and callbacks.
/// No layer lookup escapes the current receiver/remaining-storage scope.
// Kept: LayerImpl::layer_tree_impl() upward call (LayerTreeImpl::RegisterScrollbar,
// implemented in compositor_trees).
pub trait ScrollbarRegistrationContext:
    ScrollbarGeometryStyle + ScrollbarOpacityContext
{
    fn IsActiveTree(&self) -> bool;
    fn Registry(
        &self,
    ) -> &std::collections::BTreeMap<ElementId, crate::cc::layers::layer_impl::layer_tree_impl::ScrollbarLayerIds>;
    fn RegistryMut(
        &mut self,
    ) -> &mut std::collections::BTreeMap<
        ElementId,
        crate::cc::layers::layer_impl::layer_tree_impl::ScrollbarLayerIds,
    >;
    fn PropertyTrees(&self) -> &crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
    fn DidRegisterScrollbarLayer(
        &mut self,
        id: ElementId,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
    );
    fn DidUnregisterScrollbarLayer(&mut self, layer: &mut ScrollbarLayerImplBase);
    fn RegisterScrollbarAnimationController(
        &mut self,
        layer: &mut ScrollbarLayerImplBase,
        opacity: f32,
    );
}

/// Source scrollbar geometry reads only its current property trees and settings.
/// This short borrow replaces the source layer->tree pointer access, not the
/// entire mutable LayerImplContext or any cached layer/tree projection.
pub trait ScrollbarGeometryRead: ScrollbarGeometryStyle {
    fn PropertyTrees(&self) -> &crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
    fn Settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings;
}
impl ScrollbarGeometryRead for LayerImplContext<'_> {
    fn PropertyTrees(&self) -> &crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor {
        self.tree.property_trees()
    }
    fn Settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
        self.tree.settings()
    }
}
