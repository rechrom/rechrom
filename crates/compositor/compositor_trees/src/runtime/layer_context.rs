//! Scoped borrows of the canonical selected tree. Views own references to the
//! original fields only; they contain no copied layer/tree state or backpointer.
use layerize_commit::push_properties::MainLayerImplTree;

#[allow(unused_imports)]
use crate::traits::*;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use compositor_layers::cc::layers::layer_impl::context::*;
use crate::cc::trees::layer_tree_impl::services::*;
use compositor_layers::cc::layers::picture_layer_impl::context::*;
use crate::cc::layers::layer_collections::LayerTracking;
use crate::cc::trees::layer_tree_impl::LayerTreeLayerFields;
use crate::cc::trees::layer_tree_settings::LayerTreeSettings;
use crate::cc::trees::transform_node::TransformNode;

pub struct LayerContextTree<'a, Extra> {
    pub fields: LayerTreeLayerFields<'a>,
    pub tracking: LayerTracking<'a>,
    pub read_host: &'a dyn PictureLayerReadHost,
    pub host: &'a mut dyn PictureLayerTreeHost,
    pub extra: Extra,
}
impl<E> MainLayerImplTree for LayerContextTree<'_, E> {
    fn source_frame_number(&self) -> i32 {
        *self.fields.source_frame_number
    }
}
impl<E> PictureLayerReadContext for LayerContextTree<'_, E> {
    fn IsRecycleTree(&self) -> bool {
        self.read_host.IsRecycleTree(self.fields.id)
    }
}
impl<E> LayerImplReadTree for LayerContextTree<'_, E> {
    fn id(&self) -> LayerTreeId {
        self.fields.id
    }
    fn IsActiveTree(&self) -> bool {
        self.read_host.IsActiveTree(self.fields.id)
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.read_host.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.read_host.IsCCSlimmingEnabled()
    }
    fn property_trees(&self) -> &PropertyTreesFor {
        self.fields.property_trees
    }
    fn settings(&self) -> &LayerTreeSettings {
        self.read_host.settings()
    }
    fn debug_state(&self) -> &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState {
        self.read_host.debug_state()
    }
    fn device_scale_factor(&self) -> f32 {
        *self.fields.device_scale_factor
    }
    fn max_texture_size(&self) -> i32 {
        self.read_host.raster_caps().max_texture_size
    }
    fn current_page_scale_factor(&self) -> f32 {
        self.fields
            .page_scale_factor
            .borrow()
            .Current(self.IsActiveTree())
    }
    fn LifecycleAllowsPropertyTreeAccess(&self) -> bool {
        self.fields.lifecycle.AllowsPropertyTreeAccess()
    }
}
impl<E> LayerImplTree for LayerContextTree<'_, E> {
    fn ResourceIdForUIResource(&self, id: UIResourceId) -> ResourceId {
        self.read_host.ResourceIdForUIResource(id)
    }
    fn GetUIResourceSize(&self, id: UIResourceId) -> layerize_commit::geometry::Size {
        self.read_host.GetUIResourceSize(id)
    }
    fn property_trees_mut(&mut self) -> &mut PropertyTreesFor {
        self.fields.property_trees
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.tracking.should_push_properties.insert(id);
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.fields.needs_update_draw_properties = true;
    }
}
impl<E> PictureLayerImplReadTree for LayerContextTree<'_, E> {
    fn raster_caps(&self) -> &crate::cc::trees::raster_capabilities::RasterCapabilities {
        self.read_host.raster_caps()
    }
    fn GetMSAASampleCountForRaster(
        &self,
        list:&<crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as PictureRasterSource>::DisplayItemList,
    ) -> i32 {
        self.read_host.GetMSAASampleCountForRaster(
            list,
            self.fields.id,
            self.fields.device_scale_factor,
        )
    }
    fn GetTargetColorParams(
        &self,
        usage: crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage,
    ) -> crate::runtime::paint::TargetColorParams {
        self.read_host
            .GetTargetColorParams(usage, self.fields.id, self.fields.display_color_spaces)
    }
    fn ViewportRectForTilePriority(&self) -> Rect {
        // Source: cc/trees/layer_tree_impl.cc:2204-2211.
        let viewport = self.read_host.ViewportRectForTilePriority();
        if viewport.IsEmpty() {
            self.GetDeviceViewport()
        } else {
            viewport
        }
    }
    fn IsReadyToActivate(&self) -> bool {
        self.read_host.IsReadyToActivate()
    }
    fn HasPendingTree(&self) -> bool {
        self.read_host.HasPendingTree()
    }
    fn GetActivelyScrollingType(
        &self,
    ) -> crate::cc::input::actively_scrolling_type::ActivelyScrollingType {
        self.read_host
            .GetActivelyScrollingType(self.fields.property_trees.scroll_tree())
    }
    fn SmoothnessTakesPriority(&self) -> bool {
        self.read_host.SmoothnessTakesPriority()
    }
    fn CurrentBeginFrameArgs(&self) -> &compositor_scheduler::begin_frame::BeginFrameArgs {
        self.read_host.CurrentBeginFrameArgs()
    }
    fn UseGpuRasterization(&self) -> bool {
        self.read_host.UseGpuRasterization()
    }
    fn RequiresHighResToDraw(&self) -> bool {
        self.read_host.RequiresHighResToDraw()
    }
    fn global_tile_state(
        &self,
    ) -> &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        self.read_host.global_tile_state()
    }
    fn IsPendingTree(&self) -> bool {
        self.read_host.IsPendingTree(self.fields.id)
    }
    fn IsSyncTree(&self) -> bool {
        self.read_host.IsSyncTree(self.fields.id)
    }
    fn PinchGestureActive(&self) -> bool {
        self.read_host.IsPinchGestureActive()
    }
    fn device_viewport_rect_changed(&self) -> bool {
        *self.fields.device_viewport_rect_changed
    }
    fn GetDeviceViewport(&self) -> Rect {
        crate::cc::trees::layer_tree_impl::LayerTreeImpl::GetDeviceViewportForRects(
            *self.fields.device_viewport_rect,
            self.read_host.external_viewport(),
        )
    }
    fn PageScaleTransformNode(&self) -> Option<&TransformNode<layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>> {
        let id = self.fields.viewport_property_ids.page_scale_transform;
        (id != crate::cc::trees::property_ids::kInvalidPropertyNodeId)
            .then(|| self.fields.property_trees.transform_tree().Node(id))
    }
    fn external_page_scale_factor(&self) -> f32 {
        *self.fields.external_page_scale_factor
    }
}
impl<E> PictureLayerImplTree for LayerContextTree<'_, E> {
    fn NotifyLayerHasAnimatedImagesChanged(&mut self, id: i32, has_images: bool) {
        if has_images {
            self.tracking.with_animated_images.insert(id);
        } else {
            self.tracking.with_animated_images.remove(&id);
        }
    }
    fn AddLayerNeedingUpdateDiscardableImageMap(&mut self, id: i32, updates: &mut Vec<i32>) {
        updates.push(id);
    }
    fn image_animation_controller(
        &mut self,
    ) -> &mut crate::cc::trees::image_animation_controller::ImageAnimationController {
        self.host.image_animation_controller()
    }
    fn UpdateImageDecodingHints(&mut self, modes: PictureImageDecodingModeMap) {
        self.host.UpdateImageDecodingHints(modes)
    }
    fn BeginDiscardableImageMapUpdate(&mut self) {
        self.fields
            .BeginDiscardableImageMapUpdate(self.read_host.IsSyncTree(self.fields.id));
    }
    fn EndDiscardableImageMapUpdate(&mut self) {
        self.fields.EndDiscardableImageMapUpdate();
    }
    fn WithDiscardableImageMapUpdater(
        &mut self,
        action: &mut dyn DiscardableImageMapUpdateAction,
    ) {
        crate::cc::trees::layer_tree_impl::WithScopedPictureImageMapUpdater(self, action);
    }
    fn RequestImplSideInvalidationForRerasterTiling(&mut self) {
        self.host.RequestImplSideInvalidationForRerasterTiling()
    }
    fn NotifyLayerHasPaintWorkletsChanged(&mut self, id: i32, has_worklets: bool) {
        if has_worklets {
            self.tracking.with_worklets.insert(id);
        } else {
            self.tracking.with_worklets.remove(&id);
        }
    }
    fn paint_worklet_tracker(
        &mut self,
    ) -> &mut crate::cc::trees::animated_paint_worklet_tracker::AnimatedPaintWorkletTracker {
        self.host.paint_worklet_tracker()
    }
}

pub struct PictureContext<'a> {
    pub tree: LayerContextTree<'a, ()>,
    pub services: &'a mut dyn PictureLayerImplServices,
    pub tiling: &'a mut dyn PictureLayerImplTilingEnvironment,
}
impl PictureContext<'_> {
    // The PictureLayerImpl view of this layer context (the same borrowed tree,
    // services and tiling environment).
    pub fn Picture(&mut self) -> PictureLayerImplContext<'_> {
        PictureLayerImplContext {
            tree: &mut self.tree,
            services: self.services,
            tiling: self.tiling,
        }
    }
}
impl PictureLayerReadContext for PictureContext<'_> {
    fn IsRecycleTree(&self) -> bool {
        self.tree.IsRecycleTree()
    }
}
impl LayerTreePictureContext for PictureContext<'_> {
    fn WithPicture<Output>(
        &mut self,
        callback: impl FnOnce(&mut PictureLayerImplContext<'_>) -> Output,
    ) -> Output {
        callback(&mut PictureLayerImplContext {
            tree: &mut self.tree,
            services: self.services,
            tiling: self.tiling,
        })
    }
}

/// Source has no mutable host, services, registration or scroll capability.
/// Its resident field borrows are private and only readonly traits are exposed.
pub struct SourceContext<'a> {
    fields: LayerTreeLayerFields<'a>,
    read_host: &'a dyn PictureLayerReadHost,
}
impl<'a> SourceContext<'a> {
    pub fn new(
        fields: LayerTreeLayerFields<'a>,
        read_host: &'a dyn PictureLayerReadHost,
    ) -> Self {
        Self { fields, read_host }
    }
}
impl MainLayerImplTree for SourceContext<'_> {
    fn source_frame_number(&self) -> i32 {
        *self.fields.source_frame_number
    }
}
impl PictureLayerReadContext for SourceContext<'_> {
    fn IsRecycleTree(&self) -> bool {
        self.read_host.IsRecycleTree(self.fields.id)
    }
}
impl LayerImplReadTree for SourceContext<'_> {
    fn id(&self) -> LayerTreeId {
        self.fields.id
    }
    fn IsActiveTree(&self) -> bool {
        self.read_host.IsActiveTree(self.fields.id)
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.read_host.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.read_host.IsCCSlimmingEnabled()
    }
    fn property_trees(&self) -> &PropertyTreesFor {
        self.fields.property_trees
    }
    fn settings(&self) -> &LayerTreeSettings {
        self.read_host.settings()
    }
    fn debug_state(&self) -> &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState {
        self.read_host.debug_state()
    }
    fn device_scale_factor(&self) -> f32 {
        *self.fields.device_scale_factor
    }
    fn max_texture_size(&self) -> i32 {
        self.read_host.raster_caps().max_texture_size
    }
    fn current_page_scale_factor(&self) -> f32 {
        self.fields
            .page_scale_factor
            .borrow()
            .Current(self.IsActiveTree())
    }
    fn LifecycleAllowsPropertyTreeAccess(&self) -> bool {
        self.fields.lifecycle.AllowsPropertyTreeAccess()
    }
}
impl PictureLayerImplReadTree for SourceContext<'_> {
    fn raster_caps(&self) -> &crate::cc::trees::raster_capabilities::RasterCapabilities {
        self.read_host.raster_caps()
    }
    fn GetMSAASampleCountForRaster(
        &self,
        list:&<crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as PictureRasterSource>::DisplayItemList,
    ) -> i32 {
        self.read_host.GetMSAASampleCountForRaster(
            list,
            self.fields.id,
            self.fields.device_scale_factor,
        )
    }
    fn GetTargetColorParams(
        &self,
        usage: crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage,
    ) -> crate::runtime::paint::TargetColorParams {
        self.read_host
            .GetTargetColorParams(usage, self.fields.id, self.fields.display_color_spaces)
    }
    fn ViewportRectForTilePriority(&self) -> Rect {
        // Source: cc/trees/layer_tree_impl.cc:2204-2211.
        let viewport = self.read_host.ViewportRectForTilePriority();
        if viewport.IsEmpty() {
            self.GetDeviceViewport()
        } else {
            viewport
        }
    }
    fn IsReadyToActivate(&self) -> bool {
        self.read_host.IsReadyToActivate()
    }
    fn HasPendingTree(&self) -> bool {
        self.read_host.HasPendingTree()
    }
    fn GetActivelyScrollingType(
        &self,
    ) -> crate::cc::input::actively_scrolling_type::ActivelyScrollingType {
        self.read_host
            .GetActivelyScrollingType(self.fields.property_trees.scroll_tree())
    }
    fn SmoothnessTakesPriority(&self) -> bool {
        self.read_host.SmoothnessTakesPriority()
    }
    fn CurrentBeginFrameArgs(&self) -> &compositor_scheduler::begin_frame::BeginFrameArgs {
        self.read_host.CurrentBeginFrameArgs()
    }
    fn UseGpuRasterization(&self) -> bool {
        self.read_host.UseGpuRasterization()
    }
    fn RequiresHighResToDraw(&self) -> bool {
        self.read_host.RequiresHighResToDraw()
    }
    fn global_tile_state(
        &self,
    ) -> &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        self.read_host.global_tile_state()
    }
    fn IsPendingTree(&self) -> bool {
        self.read_host.IsPendingTree(self.fields.id)
    }
    fn IsSyncTree(&self) -> bool {
        self.read_host.IsSyncTree(self.fields.id)
    }
    fn PinchGestureActive(&self) -> bool {
        self.read_host.IsPinchGestureActive()
    }
    fn device_viewport_rect_changed(&self) -> bool {
        *self.fields.device_viewport_rect_changed
    }
    fn GetDeviceViewport(&self) -> Rect {
        crate::cc::trees::layer_tree_impl::LayerTreeImpl::GetDeviceViewportForRects(
            *self.fields.device_viewport_rect,
            self.read_host.external_viewport(),
        )
    }
    fn PageScaleTransformNode(&self) -> Option<&TransformNode<layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>> {
        let id = self.fields.viewport_property_ids.page_scale_transform;
        (id != crate::cc::trees::property_ids::kInvalidPropertyNodeId)
            .then(|| self.fields.property_trees.transform_tree().Node(id))
    }
    fn external_page_scale_factor(&self) -> f32 {
        *self.fields.external_page_scale_factor
    }
}
impl LayerTreeSourceContext for SourceContext<'_> {
    fn WithBaseSource<Output>(
        &self,
        callback: impl FnOnce(&LayerImplReadContext<'_>) -> Output,
    ) -> Output {
        callback(&LayerImplReadContext { tree: self })
    }
    fn WithPictureSource<Output>(
        &self,
        callback: impl FnOnce(&PictureLayerSourceContext<'_>) -> Output,
    ) -> Output {
        callback(&PictureLayerSourceContext { tree: self })
    }
}

/// The narrow Picture factory splits native storage/tracking once and lends
/// only short host capabilities. The FnOnce slot is callback ownership only,
/// not a missing runtime capability or a saved tree/owner.
pub fn WithPictureLayersContext<Output>(
    tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    host: &mut dyn PictureLayerContextHost,
    callback: impl FnOnce(&mut crate::cc::layers::layer_collections::LayerStorage<'_, crate::runtime::layer::CompositorLayer>, &mut crate::runtime::layer_context::PictureContext<'_>) -> Output,
) -> Output {
    let (layers, mut fields) = tree.SplitLayerTreeFields();
    let selected = fields.id;
    let mut callback = Some(callback);
    let mut result = None;
    host.WithPictureContextParts(selected, &mut |read_host, host, services, tiling| {
        assert!(
            result.is_none(),
            "source host field factory invokes synchronously once"
        );
        layers.WithStorageAndTracking(|storage, tracking| {
            let mut context = PictureContext {
                tree: LayerContextTree {
                    fields: fields.reborrow(),
                    tracking: tracking.reborrow(),
                    read_host,
                    host,
                    extra: (),
                },
                services,
                tiling,
            };
            result = Some(callback.take().expect("source field factory invokes once")(
                storage,
                &mut context,
            ));
        });
    });
    result.expect("source field factory must invoke its current synchronous callback")
}

use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryContext;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarGeometryStyle;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarLayerImplContext;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarLayerImplTree;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarOpacityContext;
use compositor_layers::cc::layers::scrollbar_layer_impl_base::context::ScrollbarRegistrationContext;
use crate::cc::input::scrollbar::ScrollbarOrientation;
use crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase;
use crate::cc::trees::layer_tree_impl::{CurrentScrollbarInitializationClient, ScrollbarLayerIds};
use std::collections::{BTreeMap, BTreeSet};

pub struct RegistrationParts<'a> {
    pub remaining: crate::cc::layers::layer_collections::LayerStorageRemaining<'a, crate::runtime::layer::CompositorLayer>,
    pub host: &'a mut dyn LayerTreeScrollbarRegistrationHost,
    pub current_identity: usize,
}
/// Independent mutable leaves consumed while native controller constructors
/// adjust thumb scale. It contains no selected/other-layer lookup.
struct GeometryContext<'a> {
    id: LayerTreeId,
    read: &'a dyn PictureLayerReadHost,
    push: &'a mut BTreeSet<i32>,
    draw: &'a mut bool,
    show: &'a mut BTreeSet<ElementId>,
}
impl LayerImplPushContext for GeometryContext<'_> {
    fn id(&self) -> LayerTreeId {
        self.id
    }
    fn IsActiveTree(&self) -> bool {
        self.read.IsActiveTree(self.id)
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.read.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.read.IsCCSlimmingEnabled()
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.push.insert(id);
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.draw = true;
    }
}
impl ScrollbarGeometryStyle for GeometryContext<'_> {
    fn ScrollbarAnimator(&self) -> crate::cc::trees::layer_tree_settings::ScrollbarAnimator {
        self.read.settings().scrollbar_animator
    }
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool {
        self.read.settings().enable_fluent_overlay_scrollbar
    }
}
impl ScrollbarGeometryContext for GeometryContext<'_> {
    fn RequestShowScrollbars(&mut self, id: ElementId) {
        self.show.insert(id);
    }
}
impl<E> ScrollbarGeometryStyle for LayerContextTree<'_, E> {
    fn ScrollbarAnimator(&self) -> crate::cc::trees::layer_tree_settings::ScrollbarAnimator {
        self.read_host.settings().scrollbar_animator
    }
    fn IsFluentOverlayScrollbarEnabled(&self) -> bool {
        self.read_host.settings().enable_fluent_overlay_scrollbar
    }
}
impl<E> ScrollbarOpacityContext for LayerContextTree<'_, E> {
    fn trees_in_viz_in_viz_process(&self) -> bool {
        self.read_host.settings().trees_in_viz_in_viz_process
    }
    fn TreeAnimationsInVizInVizProcess(&self) -> bool {
        self.read_host.TreeAnimationsInVizInVizProcess()
    }
    fn property_trees_mut(&mut self) -> &mut PropertyTreesFor {
        self.fields.property_trees
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.fields.needs_update_draw_properties = true;
    }
}
impl ScrollbarRegistrationContext
    for LayerContextTree<'_, RegistrationParts<'_>>
{
    fn IsActiveTree(&self) -> bool {
        self.read_host.IsActiveTree(self.fields.id)
    }
    fn Registry(&self) -> &BTreeMap<ElementId, ScrollbarLayerIds> {
        self.fields.scrollbar_ids
    }
    fn RegistryMut(&mut self) -> &mut BTreeMap<ElementId, ScrollbarLayerIds> {
        self.fields.scrollbar_ids
    }
    fn PropertyTrees(&self) -> &PropertyTreesFor {
        self.fields.property_trees
    }
    fn DidRegisterScrollbarLayer(&mut self, id: ElementId, orientation: ScrollbarOrientation) {
        self.extra.host.DidRegisterScrollbarLayer(id, orientation)
    }
    fn DidUnregisterScrollbarLayer(&mut self, layer: &mut ScrollbarLayerImplBase) {
        let id = layer.scroll_element_id();
        let orientation = layer.orientation();
        let mut geometry = GeometryContext {
            id: self.fields.id,
            read: self.read_host,
            push: self.tracking.should_push_properties,
            draw: self.fields.needs_update_draw_properties,
            show: self.fields.show_scrollbar_requests,
        };
        let mut client = CurrentScrollbarInitializationClient {
            tree: self.fields.id,
            current_identity: self.extra.current_identity,
            current: layer,
            remaining: &mut self.extra.remaining,
            registry: self.fields.scrollbar_ids,
            geometry: &mut geometry,
        };
        self.extra
            .host
            .DidUnregisterScrollbarLayer(id, orientation, &mut client);
    }
    fn RegisterScrollbarAnimationController(
        &mut self,
        layer: &mut ScrollbarLayerImplBase,
        opacity: f32,
    ) {
        let id = layer.scroll_element_id();
        let tree = ScrollbarControllerTreeFields {
            property_trees: self.fields.property_trees,
            viewport: self.fields.viewport_property_ids,
        };
        let mut geometry = GeometryContext {
            id: self.fields.id,
            read: self.read_host,
            push: self.tracking.should_push_properties,
            draw: self.fields.needs_update_draw_properties,
            show: self.fields.show_scrollbar_requests,
        };
        let mut client = CurrentScrollbarInitializationClient {
            tree: self.fields.id,
            current_identity: self.extra.current_identity,
            current: layer,
            remaining: &mut self.extra.remaining,
            registry: self.fields.scrollbar_ids,
            geometry: &mut geometry,
        };
        self.extra
            .host
            .RegisterScrollbarAnimationController(id, opacity, &tree, &mut client);
    }
}
impl ScrollbarLayerImplTree
    for LayerContextTree<'_, RegistrationParts<'_>>
{
    fn UnregisterScrollbar(&mut self, layer: &mut ScrollbarLayerImplBase) {
        crate::cc::trees::layer_tree_impl::UnregisterScrollbarWithContext(layer, self)
    }
    fn RegisterScrollbar(&mut self, layer: &mut ScrollbarLayerImplBase) {
        crate::cc::trees::layer_tree_impl::RegisterScrollbarWithContext(layer, self)
    }
    fn RequestShowScrollbars(&mut self, id: ElementId) {
        self.fields.show_scrollbar_requests.insert(id);
    }
    fn TreeAnimationsInVizInVizProcess(&self) -> bool {
        self.read_host.TreeAnimationsInVizInVizProcess()
    }
}

pub struct FullLayerContext<'a> {
    pub tree: LayerContextTree<'a, RegistrationParts<'a>>,
    pub services: &'a mut dyn PictureLayerImplServices,
    pub tiling: &'a mut dyn PictureLayerImplTilingEnvironment,
}
impl PictureLayerReadContext for FullLayerContext<'_> {
    fn IsRecycleTree(&self) -> bool {
        self.tree.IsRecycleTree()
    }
}
impl LayerTreePictureContext for FullLayerContext<'_> {
    fn WithPicture<Output>(
        &mut self,
        callback: impl FnOnce(&mut PictureLayerImplContext<'_>) -> Output,
    ) -> Output {
        callback(&mut PictureLayerImplContext {
            tree: &mut self.tree,
            services: self.services,
            tiling: self.tiling,
        })
    }
}
impl
    LayerTreeLayerContext for FullLayerContext<'_>
{
    fn RegisterScrollbar(&mut self, layer: &mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase) {
        self.tree.RegisterScrollbar(layer)
    }
    fn UnregisterScrollbar(&mut self, layer: &mut crate::cc::layers::scrollbar_layer_impl_base::ScrollbarLayerImplBase) {
        self.tree.UnregisterScrollbar(layer)
    }
    fn WithScrollbarOpacity<Output>(
        &mut self,
        callback: impl FnOnce(&mut dyn ScrollbarOpacityContext) -> Output,
    ) -> Output {
        callback(&mut self.tree)
    }
    fn PropertyTrees(&self) -> &PropertyTreesFor {
        self.tree.fields.property_trees
    }
    fn WithBase<Output>(
        &mut self,
        callback: impl FnOnce(&mut LayerImplContext<'_>) -> Output,
    ) -> Output {
        callback(&mut LayerImplContext {
            tree: &mut self.tree,
            services: self.services,
        })
    }
    fn WithScrollbar<Output>(
        &mut self,
        callback: impl FnOnce(&mut ScrollbarLayerImplContext<'_>) -> Output,
    ) -> Output {
        callback(&mut ScrollbarLayerImplContext {
            tree: &mut self.tree,
            services: self.services,
        })
    }
}

/// One native current receiver and the disjoint remaining vector slices. This
/// factory performs field projection only; source decisions remain canonical.
pub fn WithLayerContext<Output>(
    tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    tree_context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
    id: i32,
    callback: impl FnOnce(&mut crate::runtime::layer::CompositorLayer, &mut crate::runtime::layer_context::FullLayerContext<'_>) -> Output,
) -> Output {
    let (layers, mut fields) = tree.SplitLayerTreeFields();
    let selected = fields.id;
    let mut callback = Some(callback);
    let mut output = None;
    tree_context.host.WithLayerContextParts(
        selected,
        &mut |read_host, host, services, tiling, registration| {
            layers.WithStorageAndTracking(|storage, tracking| {
                storage.WithLayer(id, |layer, remaining| {
                    let current_identity =
                        layer as *const super::layer::CompositorLayer as usize;
                    let mut context = FullLayerContext {
                        tree: LayerContextTree {
                            fields: fields.reborrow(),
                            tracking: tracking.reborrow(),
                            read_host,
                            host,
                            extra: RegistrationParts {
                                remaining,
                                host: registration,
                                current_identity,
                            },
                        },
                        services,
                        tiling,
                    };
                    output = Some(
                        callback.take().expect("one synchronous native layer scope")(
                            layer,
                            &mut context,
                        ),
                    );
                })
            });
        },
    );
    output.expect("native factory invokes its current synchronous callback")
}

pub fn WithDetachedLayerContext<Output>(
    tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    tree_context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
    layer: &mut crate::runtime::layer::CompositorLayer,
    callback: impl FnOnce(&mut crate::runtime::layer::CompositorLayer, &mut crate::runtime::layer_context::FullLayerContext<'_>) -> Output,
) -> Output {
    let (layers, mut fields) = tree.SplitLayerTreeFields();
    let selected = fields.id;
    let mut callback = Some(callback);
    let mut output = None;
    tree_context.host.WithLayerContextParts(
        selected,
        &mut |read_host, host, services, tiling, registration| {
            layers.WithStorageAndTracking(|storage, tracking| {
                storage.WithDetachedLayer(layer, |layer, remaining| {
                    let current_identity =
                        layer as *const super::layer::CompositorLayer as usize;
                    let mut context = FullLayerContext {
                        tree: LayerContextTree {
                            fields: fields.reborrow(),
                            tracking: tracking.reborrow(),
                            read_host,
                            host,
                            extra: RegistrationParts {
                                remaining,
                                host: registration,
                                current_identity,
                            },
                        },
                        services,
                        tiling,
                    };
                    output = Some(callback
                        .take()
                        .expect("one synchronous detached layer scope")(
                        layer, &mut context
                    ));
                })
            });
        },
    );
    output.expect("native factory invokes its detached layer callback")
}

/// Native source and target are lent together. Source context exposes only
/// readonly source-tree facts, while target owns its actual mutation fields.
pub fn WithLayerSyncContext<Output>(
    source: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    target: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    tree_context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
    id: i32,
    callback: impl FnOnce(
        &mut crate::runtime::layer::CompositorLayer,
        &crate::runtime::layer_context::SourceContext<'_>,
        &mut crate::runtime::layer::CompositorLayer,
        &mut crate::runtime::layer_context::FullLayerContext<'_>,
    ) -> Output,
) -> Output {
    let (source_layers, mut source_fields) = source.SplitLayerTreeFields();
    let (target_layers, mut target_fields) = target.SplitLayerTreeFields();
    let selected = target_fields.id;
    let mut callback = Some(callback);
    let mut output = None;
    tree_context.host.WithLayerContextParts(
        selected,
        &mut |read_host, host, services, tiling, registration| {
            source_layers.WithStorageAndTracking(|source_storage, _| {
                source_storage.WithLayer(id, |source_layer, _| {
                    target_layers.WithStorageAndTracking(|target_storage, tracking| {
                        target_storage.WithLayer(id, |target_layer, remaining| {
                            let current_identity =
                                target_layer as *const super::layer::CompositorLayer as usize;
                            let source_context =
                                SourceContext::new(source_fields.reborrow(), read_host);
                            let mut target_context = FullLayerContext {
                                tree: LayerContextTree {
                                    fields: target_fields.reborrow(),
                                    tracking: tracking.reborrow(),
                                    read_host,
                                    host,
                                    extra: RegistrationParts {
                                        remaining,
                                        host: registration,
                                        current_identity,
                                    },
                                },
                                services,
                                tiling,
                            };
                            output = Some(callback
                                .take()
                                .expect("one synchronous source/target scope")(
                                source_layer,
                                &source_context,
                                target_layer,
                                &mut target_context,
                            ));
                        })
                    });
                })
            });
        },
    );
    output.expect("native factory invokes its current synchronous callback")
}

/// Constructors use the actual tree's property/push fields and services, with
/// no selected layer yet. They do not acquire scroll/registration capability.
pub fn WithLayerImplContext<Output>(
    tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    tree_context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
    callback: impl FnOnce(LayerTreeId, &mut LayerImplContext<'_>) -> Output,
) -> Output {
    let (layers, mut fields) = tree.SplitLayerTreeFields();
    let selected = fields.id;
    let mut callback = Some(callback);
    let mut output = None;
    tree_context
        .host
        .WithPictureContextParts(selected, &mut |read_host, host, services, _| {
            layers.WithStorageAndTracking(|_, tracking| {
                let mut context_tree = LayerContextTree {
                    fields: fields.reborrow(),
                    tracking: tracking.reborrow(),
                    read_host,
                    host,
                    extra: (),
                };
                output = Some(callback.take().expect("one synchronous native ctor scope")(
                    selected,
                    &mut LayerImplContext {
                        tree: &mut context_tree,
                        services,
                    },
                ));
            });
        });
    output.expect("native factory invokes its current synchronous callback")
}

/// The native raw current pointer resolves to the explicit receiver; every
/// other id resolves to its original disjoint vector slot. Tracking remains a
/// separate leaf of the one native LayerList owner.
struct CurrentScrollStore<'a> {
    current: &'a mut dyn LayerTreeCurrentReceiver,
    remaining: &'a mut dyn LayerTreeRemainingStorage,
    push: &'a mut BTreeSet<i32>,
}
impl LayerTreeScrollStore for CurrentScrollStore<'_> {
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(&mut dyn LayerTreeScrollbarGeometry, &mut BTreeSet<i32>),
    ) {
        let push = &mut *self.push;
        if id == self.current.id() {
            self.current
                .WithScrollbarGeometry(&mut |layer| callback(layer, push));
        } else {
            self.remaining
                .WithScrollbarGeometry(id, &mut |layer| callback(layer, push));
        }
    }
}
/// Property/scroll callbacks borrow only their real selected tree fields and
/// the native narrow synchronous scroll host. No Picture, registration, task,
/// input owner or synthetic default service is claimed by this context.
pub struct ScrollContextTree<'a> {
    fields: LayerTreeLayerFields<'a>,
    tracking: LayerTracking<'a>,
    remaining: crate::cc::layers::layer_collections::LayerStorageRemaining<'a, crate::runtime::layer::CompositorLayer>,
    host: &'a mut dyn mutation::LayerTreeScrollHost,
    debug: &'a crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState,
    caps: &'a crate::cc::trees::raster_capabilities::RasterCapabilities,
}
impl MainLayerImplTree for ScrollContextTree<'_> {
    fn source_frame_number(&self) -> i32 {
        *self.fields.source_frame_number
    }
}
impl LayerImplReadTree
    for ScrollContextTree<'_>
{
    fn id(&self) -> LayerTreeId {
        self.fields.id
    }
    fn IsActiveTree(&self) -> bool {
        self.host.IsActiveTree(self.fields.id)
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.host.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.host.IsCCSlimmingEnabled()
    }
    fn property_trees(&self) -> &PropertyTreesFor {
        self.fields.property_trees
    }
    fn settings(&self) -> &LayerTreeSettings {
        self.host.settings()
    }
    fn debug_state(&self) -> &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState {
        self.debug
    }
    fn device_scale_factor(&self) -> f32 {
        *self.fields.device_scale_factor
    }
    fn max_texture_size(&self) -> i32 {
        self.caps.max_texture_size
    }
    fn current_page_scale_factor(&self) -> f32 {
        self.fields
            .page_scale_factor
            .borrow()
            .Current(self.IsActiveTree())
    }
    fn LifecycleAllowsPropertyTreeAccess(&self) -> bool {
        self.fields.lifecycle.AllowsPropertyTreeAccess()
    }
}
impl LayerImplTree
    for ScrollContextTree<'_>
{
    fn property_trees_mut(&mut self) -> &mut PropertyTreesFor {
        self.fields.property_trees
    }
    fn AddLayerShouldPushProperties(&mut self, id: i32) {
        self.tracking.should_push_properties.insert(id);
    }
    fn set_needs_update_draw_properties(&mut self) {
        *self.fields.needs_update_draw_properties = true;
    }
}
impl LayerImplScrollTree
    for ScrollContextTree<'_>
{
    fn ScrollTreeScrollBy(
        &mut self,
        current: &mut dyn LayerTreeCurrentReceiver,
        node: i32,
        scroll: Vector2dF,
    ) -> Vector2dF {
        let mut storage = CurrentScrollStore {
            current,
            remaining: &mut self.remaining,
            push: self.tracking.should_push_properties,
        };
        self.fields
            .ScrollNodeByWithStore(node, &scroll, self.host, &mut storage)
    }
    fn DidUpdateScrollOffset(
        &mut self,
        current: &mut dyn LayerTreeCurrentReceiver,
        element: ElementId,
        pushed: bool,
    ) {
        let mut storage = CurrentScrollStore {
            current,
            remaining: &mut self.remaining,
            push: self.tracking.should_push_properties,
        };
        self.fields
            .DidUpdateScrollOffsetWithStore(element, pushed, self.host, &mut storage)
    }
}
/// Assembly supplies the same native host's field-split readonly diagnostic
/// fields and mutable scroll callback facet. The callback cannot escape this
/// selected receiver or the remaining native storage borrow.
pub fn WithLayerScrollContext<Output>(
    tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    host: &mut dyn mutation::LayerTreeScrollHost,
    debug: &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState,
    caps: &crate::cc::trees::raster_capabilities::RasterCapabilities,
    id: i32,
    callback: impl FnOnce(&mut crate::runtime::layer::CompositorLayer, &mut LayerImplScrollContext<'_>) -> Output,
) -> Output {
    let (layers, fields) = tree.SplitLayerTreeFields();
    layers.WithStorageAndTracking(|storage, tracking| {
        storage.WithLayer(id, |layer, remaining| {
            let mut tree = ScrollContextTree {
                fields,
                tracking: tracking.reborrow(),
                remaining,
                host,
                debug,
                caps,
            };
            callback(layer, &mut LayerImplScrollContext { tree: &mut tree })
        })
    })
}
