//! Typed live services owned outside cc/trees/layer_tree_impl. No tree, layer,
//! property-node or draw-result snapshots are constructed by these contracts.

#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use compositor_input::input_types::ElementId;
use layerize_commit::property_tree_services::PropertyTreeCopyOutputRequest;
use layerize_commit::property_tree_services::PropertyTreeRenderSurface;
use layerize_commit::property_types::PropertyPath;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use crate::cc::{
    input::{
        event_listener_properties::{EventListenerClass, EventListenerProperties},
        scrollbar::ScrollbarOrientation,
    },
    trees::{
        layer_tree_impl::LayerTreeImpl, property_tree::PropertyTrees,
        viewport_property_ids::ViewportPropertyIds,
    },
};
// The values and the LayerImpl-facing tree facets live with the LayerImpl
// classes in compositor_layers; this hub keeps the LayerTreeImpl-side facets.
pub use compositor_layers::cc::layers::layer_impl::layer_tree_impl::*;
pub use crate::cc::trees::swap_promise::{DidNotSwapAction, DidNotSwapReason, SwapPromise};

// cc::LayerTreeHostImpl, as LayerTreeImpl's host_impl_ sees it, is the
// concrete crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade:
// the per-call field split of the one LayerTreeHostImpl, with the selected
// receiver tree excluded (LayerTreeContext::host).

/// Native storage/tracking field split during synchronous scroll callbacks.
/// The callback can mutate an actual scrollbar and the disjoint source push set.
pub trait LayerTreeScrollStore {
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(
            &mut dyn LayerTreeScrollbarGeometry,
            &mut std::collections::BTreeSet<i32>,
        ),
    );
}



// cc::MutatorHost's LayerTreeImpl queries (cc/trees/mutator_host.h), shared.
pub use layerize_commit::mutator_host::LayerTreeMutatorHost;

/// Only borrowed owner fields required by draw_property_utils. This view never
/// owns a layer, node, tree, raster result, or copied configuration aggregate.
pub struct LayerTreeDrawState<'a> {
    pub layers: &'a mut crate::cc::layers::layer_collections::OwnedLayerImplList,
    pub viewport: &'a ViewportPropertyIds,
    pub page_scale:
        &'a std::rc::Rc<std::cell::RefCell<crate::cc::trees::layer_tree_impl::SyncedScale>>,
    pub device_scale: &'a f32,
    pub external_scale: &'a f32,
    pub device_viewport: &'a Rect,
    pub capture_tokens: &'a std::collections::BTreeSet<compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken>,
    pub tree_id: LayerTreeId,
    /// The native request vector remains resident while its setter is invoked.
    pub view_transition_requests: &'a [Box<layerize_commit::view_transition_request::ViewTransitionRequest>],
}




// gfx::RectF inclusive intersection is a geometry primitive, including zero
// area intersections at touching edges (ordinary Intersect excludes those).
pub fn InclusiveIntersectRectF(rect: &mut RectF, other: RectF) -> bool {
    paint_artifact::source_geometry::InclusiveIntersectRectF(rect, other)
}

// components/viz/common/traced_value.cc:14-18,29-35. These are trace-output
// dictionary annotations, not rendering/data snapshots or a retained pipeline.
pub fn AppendIDRef(value: &mut impl layerize_commit::property_types::PropertyTrace, id: usize) {
    value.BeginDictionaryUnnamed();
    value.SetString("id_ref", &format!("0x{id:x}"));
    value.EndDictionary();
}
pub fn MakeDictIntoImplicitSnapshot(
    value: &mut impl layerize_commit::property_types::PropertyTrace,
    name: &str,
    id: usize,
) {
    value.SetString("id", &format!("{name}/0x{id:x}"));
}


/// Live callbacks used by the source scroll/page-scale mutation call chain.
/// This subset cannot register input children and never holds their owner.
pub mod mutation {
    use super::*;
    pub trait LayerTreeScrollHost {
        fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings;
        fn IsCCSlimmingEnabled(&self) -> bool;
        fn TreesInVizInClientProcess(&self) -> bool;
        fn IsActiveTree(&self, id: LayerTreeId) -> bool;
        fn HasPendingTree(&self) -> bool;
        fn HasRecycleTree(&self) -> bool;
        fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId);
        fn PendingTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool);
        fn RecycleTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool);
        fn DidAnimateScrollOffset(&mut self);
    }
    impl LayerTreeScrollHost for crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'_, '_> {
        fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::settings(self)
        }
        fn IsCCSlimmingEnabled(&self) -> bool {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::IsCCSlimmingEnabled(self)
        }
        fn TreesInVizInClientProcess(&self) -> bool {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::TreesInVizInClientProcess(self)
        }
        fn IsActiveTree(&self, id: LayerTreeId) -> bool {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::IsActiveTree(self, id)
        }
        fn HasPendingTree(&self) -> bool {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::HasPendingTree(self)
        }
        fn HasRecycleTree(&self) -> bool {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::HasRecycleTree(self)
        }
        fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::RequestImplSideInvalidationForRasterInducingScroll(self, id)
        }
        fn PendingTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::PendingTreeDidUpdateScrollOffset(self, id, pushed)
        }
        fn RecycleTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::RecycleTreeDidUpdateScrollOffset(self, id, pushed)
        }
        fn DidAnimateScrollOffset(&mut self) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::DidAnimateScrollOffset(self)
        }
    }
    pub trait LayerTreeScaleHost: LayerTreeScrollHost {
        fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32);
        fn PendingTreeDidUpdatePageScale(&mut self);
        fn RecycleTreeDidUpdatePageScale(&mut self);
        fn OnPageScaleUpdated(&mut self, receiver: &mut LayerTreeImpl);
        fn OuterViewportScrollNode<'a>(
            &'a self,
            receiver: &'a LayerTreeImpl,
        ) -> Option<&'a crate::cc::trees::scroll_node::ScrollNode>;
        fn WithScrollbarAnimationController(
            &mut self,
            receiver: &mut LayerTreeImpl,
            id: ElementId,
            callback:&mut dyn FnMut(Option<&mut dyn crate::cc::input::scrollbar_animation_controller::IScrollbarAnimationController>, &mut dyn crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationControllerClient),
        );
    }
    impl LayerTreeScaleHost for crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'_, '_> {
        fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::ReportUnexpectedOopifPageScaleOnce(self, scale)
        }
        fn PendingTreeDidUpdatePageScale(&mut self) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::PendingTreeDidUpdatePageScale(self)
        }
        fn RecycleTreeDidUpdatePageScale(&mut self) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::RecycleTreeDidUpdatePageScale(self)
        }
        fn OnPageScaleUpdated(&mut self, receiver: &mut LayerTreeImpl) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::OnPageScaleUpdated(self, receiver)
        }
        fn OuterViewportScrollNode<'a>(
            &'a self,
            receiver: &'a LayerTreeImpl,
        ) -> Option<&'a crate::cc::trees::scroll_node::ScrollNode> {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::OuterViewportScrollNode(self, receiver)
        }
        fn WithScrollbarAnimationController(
            &mut self,
            receiver: &mut LayerTreeImpl,
            id: ElementId,
            callback:&mut dyn FnMut(Option<&mut dyn crate::cc::input::scrollbar_animation_controller::IScrollbarAnimationController>, &mut dyn crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationControllerClient),
        ) {
            crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade::WithScrollbarAnimationController(self, receiver, id, callback)
        }
    }
}

/// Capability split for native UpdateDrawProperties and hit-test callers. This
/// borrows original state; setters keep explicit unique host/map access. The
/// source draw context must drop before the factory's host borrow is reused.
pub mod draw_host {
    use super::*;
    pub trait LayerTreeDrawServices {
        fn SizeOopifEffectSurfacesAtExternalScale(&self) -> bool;
        fn AllowUndamagedNonrootRenderPassToSkip(&self) -> bool;
        fn ViewTransitionsNewRoundingChange(&self) -> bool;
        fn LogDoubleBlur(&self, first: &str, second: &str);
        fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32);
        fn TraceCategoryEnabled(&self) -> bool;
        fn TraceRenderSurfaceReasonCount(&self, name: &str, count: usize);
        fn TraceScope(&self, name: &str, count: Option<usize>);
    }
    pub trait LayerTreeDrawHost:
        compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost
    {
        fn DrawServices(&self) -> &dyn LayerTreeDrawServices;
        fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings;
        fn IsActiveTree(&self, id: LayerTreeId) -> bool;
        fn HasLayerTreeFrameSink(&self) -> bool;
        fn IsResourcelessSoftwareDraw(&self) -> bool;
        fn HasImageAnimationController(&self) -> bool;
        fn ViewTransitionCaptureAndDisplay(&self) -> bool;
        fn IsCCSlimmingEnabled(&self) -> bool;
        fn DrawTransform(&self) -> &layerize_commit::transform::Transform;
        fn external_viewport(&self) -> Rect;
        fn max_texture_size(&self) -> i32;
        fn SetViewTransitionContentRect(
            &mut self,
            sequence: u32,
            id: &ViewTransitionElementResourceId,
            rect: &RectF,
        );
        fn UpdateImageAnimationStateFromDrivers(&mut self, receiver: &mut LayerTreeImpl);
        fn DidModifyTilePriorities(&mut self, pending_update_tiles: bool);
        fn TraceLayersUpdatedCount(&self, count: usize);
    }
    /// This single borrowed capability adapts an existing full native host. It
    /// owns no flags, trees, requests, map or callback beyond this invocation.
    pub struct LayerTreeDrawHostRef<'a, H: ?Sized>(pub &'a mut H);
    impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost
        for LayerTreeDrawHostRef<'_, crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'_, '_>>
    {
        fn WithPictureContextParts(
            &mut self,
            selected: LayerTreeId,
            callback: &mut dyn FnMut(
                &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
                &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
                &mut dyn compositor_layers::cc::layers::layer_impl::context::LayerImplServices,
                &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
            ),
        ) {
            compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost::WithPictureContextParts(&mut *self.0, selected, callback)
        }
    }
    impl LayerTreeDrawHost
        for LayerTreeDrawHostRef<'_, crate::cc::trees::layer_tree_host_impl::HostImplTreeHostFacade<'_, '_>>
    {
        fn DrawServices(&self) -> &dyn LayerTreeDrawServices {
            self.0.DrawServices()
        }
        fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
            self.0.settings()
        }
        fn IsActiveTree(&self, id: LayerTreeId) -> bool {
            self.0.IsActiveTree(id)
        }
        fn HasLayerTreeFrameSink(&self) -> bool {
            self.0.HasLayerTreeFrameSink()
        }
        fn IsResourcelessSoftwareDraw(&self) -> bool {
            self.0.IsResourcelessSoftwareDraw()
        }
        fn HasImageAnimationController(&self) -> bool {
            self.0.HasImageAnimationController()
        }
        fn ViewTransitionCaptureAndDisplay(&self) -> bool {
            self.0.ViewTransitionCaptureAndDisplay()
        }
        fn IsCCSlimmingEnabled(&self) -> bool {
            self.0.IsCCSlimmingEnabled()
        }
        fn DrawTransform(&self) -> &layerize_commit::transform::Transform {
            self.0.DrawTransform()
        }
        fn external_viewport(&self) -> Rect {
            self.0.external_viewport()
        }
        fn max_texture_size(&self) -> i32 {
            self.0.max_texture_size()
        }
        fn SetViewTransitionContentRect(
            &mut self,
            sequence: u32,
            id: &ViewTransitionElementResourceId,
            rect: &RectF,
        ) {
            self.0.SetViewTransitionContentRect(sequence, id, rect)
        }
        fn UpdateImageAnimationStateFromDrivers(&mut self, receiver: &mut LayerTreeImpl) {
            self.0.UpdateImageAnimationStateFromDrivers(receiver)
        }
        fn DidModifyTilePriorities(&mut self, pending_update_tiles: bool) {
            self.0.DidModifyTilePriorities(pending_update_tiles)
        }
        fn TraceLayersUpdatedCount(&self, count: usize) {
            self.0.TraceLayersUpdatedCount(count)
        }
    }
}

/// Source scrollbar-controller lookup consumes only these live scroll nodes.
/// Both a resident LTI and a selected-layer split expose the same native nodes.
pub trait ScrollbarControllerTree {
    fn InnerViewportScrollNode(&self) -> Option<&crate::cc::trees::scroll_node::ScrollNode>;
    fn OuterViewportScrollNode(&self) -> Option<&crate::cc::trees::scroll_node::ScrollNode>;
}
pub struct ScrollbarControllerTreeFields<'a> {
    pub property_trees: &'a PropertyTreesFor,
    pub viewport: &'a crate::cc::trees::viewport_property_ids::ViewportPropertyIds,
}
impl ScrollbarControllerTree for ScrollbarControllerTreeFields<'_> {
    fn InnerViewportScrollNode(&self) -> Option<&crate::cc::trees::scroll_node::ScrollNode> {
        let id = self.viewport.inner_scroll;
        (id != crate::cc::trees::property_ids::kInvalidPropertyNodeId)
            .then(|| self.property_trees.scroll_tree().Node(id))
    }
    fn OuterViewportScrollNode(&self) -> Option<&crate::cc::trees::scroll_node::ScrollNode> {
        let id = self.viewport.outer_scroll;
        (id != crate::cc::trees::property_ids::kInvalidPropertyNodeId)
            .then(|| self.property_trees.scroll_tree().Node(id))
    }
}
