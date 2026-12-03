//! Typed live services owned outside cc/trees/layer_tree_impl. No tree, layer,
//! property-node or draw-result snapshots are constructed by these contracts.
use compositor_tree::region_backend::SkRegionBackend;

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
pub trait LayerTreeSelectionBound {
    fn r#type(&self) -> SelectionBoundType;
    fn visible(&self) -> bool;
    fn edge_start(&self) -> PointF;
    fn edge_end(&self) -> PointF;
    fn SetEdgeStart(&mut self, point: PointF);
    fn SetEdgeEnd(&mut self, point: PointF);
    fn SetVisibleEdgeStart(&mut self, point: PointF);
    fn SetVisibleEdgeEnd(&mut self, point: PointF);
    fn set_type(&mut self, value: SelectionBoundType);
    fn SetEdge(&mut self, start: PointF, end: PointF);
    fn SetVisibleEdge(&mut self, start: PointF, end: PointF);
    fn set_visible(&mut self, value: bool);
}
pub use crate::cc::trees::swap_promise::{DidNotSwapAction, DidNotSwapReason, SwapPromise};

pub trait LayerTreePictureLayer {
    fn IdentityForDestruction(&self) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId;
    fn TwinForDestruction(
        &self,
    ) -> Option<crate::cc::layers::picture_layer_impl::PictureLayerImplId>;
    fn ClearTwinForDestruction(
        &mut self,
    ) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId;
    fn HasValidTilePriorities(
        &self,
        context: &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext,
    ) -> bool;
    fn UpdateTiles(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>) -> bool;
    fn ReleaseResources(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>);
    fn AnnotateAnimatedImages(
        &self,
        map: &mut compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap,
        context: &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext,
    );
    fn ResetRasterScale(&mut self);
    fn CommitPendingRasterSource(
        &mut self,
        updates: &mut Vec<i32>,
        context: &mut crate::runtime::layer_context::PictureContext<'_>,
    );
    fn RegenerateDiscardableImageMap(&mut self, context: &mut crate::runtime::layer_context::PictureContext<'_>);
    fn InvalidateRegionForImages(
        &mut self,
        images: &std::collections::BTreeSet<compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId>,
        context: &mut crate::runtime::layer_context::PictureContext<'_>,
    ) -> ImageInvalidationResult;
    fn InvalidateRasterInducingScrolls(
        &mut self,
        scrolls: &std::collections::BTreeSet<ElementId>,
        context: &mut crate::runtime::layer_context::PictureContext<'_>,
    );
}
/// Borrowed resident layer storage, excluding the three independently mutated
/// push/animated-image/worklet tracking sets. No owner, index or layer is copied.
pub trait LayerTreeLayerStorage {
    type Iter<'a>: DoubleEndedIterator<Item = &'a crate::runtime::layer::CompositorLayer> where Self: 'a ;
    type IterMut<'a>: DoubleEndedIterator<Item = &'a mut crate::runtime::layer::CompositorLayer> where Self: 'a ;
    fn iter(&self) -> Self::Iter<'_>;
    fn iter_mut(&mut self) -> Self::IterMut<'_>;
    fn LayerByIdMut(&mut self, id: i32) -> Option<&mut crate::runtime::layer::CompositorLayer>;
    /// Native picture-id map order, each mutable reference scoped to one call.
    fn ForEachPictureLayer(
        &mut self,
        callback: &mut dyn FnMut(&mut crate::cc::layers::picture_layer_impl::PictureLayerImpl) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()>;
}
pub trait LayerTreeLayerList {
    type Iter<'a>: DoubleEndedIterator<Item = &'a crate::runtime::layer::CompositorLayer> where Self: 'a ;
    type IterMut<'a>: DoubleEndedIterator<Item = &'a mut crate::runtime::layer::CompositorLayer> where Self: 'a ;
    type PictureIter<'a>: Iterator<Item = &'a crate::cc::layers::picture_layer_impl::PictureLayerImpl> where Self: 'a ;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool;
    fn iter(&self) -> Self::Iter<'_>;
    fn iter_mut(&mut self) -> Self::IterMut<'_>;
    fn PictureLayers(&self) -> Self::PictureIter<'_>;
    fn ForEachPictureLayer(
        &mut self,
        callback: &mut dyn FnMut(&mut crate::cc::layers::picture_layer_impl::PictureLayerImpl) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()>;
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(
            &mut dyn LayerTreeScrollbarGeometry,
            &mut std::collections::BTreeSet<i32>,
        ),
    );
    fn LayerAt(&self, index: usize) -> &crate::runtime::layer::CompositorLayer;
    fn LayerById(&self, id: i32) -> Option<&crate::runtime::layer::CompositorLayer>;
    fn LayerByIdMut(&mut self, id: i32) -> Option<&mut crate::runtime::layer::CompositorLayer>;
    fn LayerByElementId(&self, id: ElementId) -> Option<&crate::runtime::layer::CompositorLayer>;
    fn AddLayer(&mut self, layer: Box<crate::runtime::layer::CompositorLayer>);
    fn Reserve(&mut self, count: usize);
    fn ReleaseLayerForTesting(&mut self, id: i32) -> Box<crate::runtime::layer::CompositorLayer>;
    fn SetPictureLayerWithAnimatedImages(&mut self, id: i32);
    fn RemovePictureLayerWithAnimatedImages(&mut self, id: i32);
    fn HasPictureLayerWithAnimatedImages(&self, id: i32) -> bool;
    fn SetPictureLayerWithWorklet(&mut self, id: i32);
    fn RemovePictureLayerWithWorklet(&mut self, id: i32);
    fn HasPictureLayerWithWorklet(&self, id: i32) -> bool;
    fn PictureLayersWithAnimatedImages(&self) -> Self::PictureIter<'_>;
    fn PictureLayersWithWorklets(&self) -> Self::PictureIter<'_>;
    fn LayersThatShouldPushProperties(&self) -> Self::Iter<'_>;
    fn AddLayerShouldPushProperties(&mut self, id: i32);
    fn ClearLayersThatShouldPushProperties(&mut self);
    fn RemainingLayerIds(&self) -> Vec<i32>;
}
pub trait LayerTreeHost:
    compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost
{
    fn DisconnectPictureTwin(
        &mut self,
        id: crate::cc::layers::picture_layer_impl::PictureLayerImplId,
    ) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId;
    fn WithLayerContextParts(
        &mut self,
        selected: LayerTreeId,
        callback: &mut dyn FnMut(
            &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
            &mut dyn LayerTreeScrollbarRegistrationHost,
        ),
    ) ;
    fn NewLayerTraceValue(&self) -> crate::runtime::host::TraceValue;
    /// External feature and diagnostic calls only, shared with the narrow draw host.
    fn DrawServices(&self) -> &dyn draw_host::LayerTreeDrawServices;

    /// Synchronously lends the real source tree back to the host while another
    /// selected tree executes its native child-to-owner callback sequence.
    fn WithBorrowedTree(
        &mut self,
        source: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        callback: &mut dyn FnMut(&mut dyn LayerTreeHost),
    );

    fn MonotonicTimeNow(&self) -> compositor_scheduler::TimeTicks;
    fn identity(&self) -> LayerTreeHostId;
    fn SelectionEdgeVisibilityUsesFullEdge(&self) -> bool;
    fn ViewTransitionCaptureAndDisplay(&self) -> bool;
    fn GetTreePriority(&self) -> compositor_scheduler::services::TreePriority;
    fn GetVideoFrameControllerClient(&self) -> &crate::runtime::host_owners::VideoFrameControllerClient;
    fn UpdateImageDecodingHints(
        &mut self,
        map: std::collections::BTreeMap<compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId, compositor_layers::cc::layers::picture_layer_impl::context::PictureImageDecodingMode>,
    );
    fn GetMSAASampleCountForRaster(
        &self,
        receiver: &crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        list: &crate::runtime::paint::ContentDisplayItemList<crate::runtime::skia::SkRegion>,
    ) -> i32;
    fn GetTargetColorParams(
        &self,
        receiver: &crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        usage: crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage,
    ) -> crate::cc::trees::layer_tree_host_impl::services::HostTargetColorParams<crate::runtime::resources::RasterColorSpace>;
    fn ResetBrowserControlsAnimations(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    );
    fn SetViewTransitionContentRect(
        &mut self,
        sequence: u32,
        id: &ViewTransitionElementResourceId,
        rect: &RectF,
    );
    fn IsReadyToActivate(&self) -> bool;
    fn RequestImplSideInvalidationForRerasterTiling(&mut self);
    fn global_tile_state(&self) -> &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority;
    fn paint_worklet_tracker(&mut self) -> &mut crate::cc::trees::animated_paint_worklet_tracker::AnimatedPaintWorkletTracker;
    fn DrawTransform(&self) -> &layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>;
    fn IsInSynchronousComposite(&self) -> bool;
    fn GetActivelyScrollingType(
        &self,
        receiver: &crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    ) -> crate::cc::input::actively_scrolling_type::ActivelyScrollingType;
    fn viewport_mobile_optimized(&self) -> bool;

    fn IsCCSlimmingEnabled(&self) -> bool;
    fn DidRegisterScrollbarLayer(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: ElementId,
        orientation: ScrollbarOrientation,
    );
    fn DidUnregisterScrollbarLayer(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: ElementId,
        orientation: ScrollbarOrientation,
    );
    fn RegisterScrollbarAnimationController(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: ElementId,
        opacity: f32,
    );

    /// Source factory uses the actual borrowed tree and an ephemeral live client.
    fn CreateScrollbarAnimationController(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: ElementId,
        opacity: f32,
    ) -> Option<Box<crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>>;
    fn ResetRequiresHighResToDraw(&mut self);
    fn TraceDidActivateLayerTree(&self, source_frame_number: i32);
    fn RequiresHighResToDraw(&self) -> bool;
    fn task_runner_provider(&self) -> &crate::runtime::host_owners::TaskRunnerProvider;
    fn WithLayerTreeFrameSink(&self, callback: &mut dyn FnMut(Option<&crate::runtime::frame_sink::FrameSink>));
    fn max_texture_size(&self) -> i32;
    fn debug_state(&self) -> &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState;
    fn context_provider(&self) -> Option<&crate::runtime::host_owners::RasterContextProvider>;
    fn resource_provider(&self) -> Option<&crate::runtime::host_owners::ClientResourceProvider>;
    fn tile_manager(&self) -> &crate::cc::tiles::tile_manager::TileManager;
    fn GetImageDecodeCache(&self) -> Option<&crate::runtime::host_owners::ImageDecodeCache>;
    fn image_animation_controller(&self) -> Option<&crate::cc::trees::image_animation_controller::ImageAnimationController>;
    fn frame_sorter(&self) -> &crate::runtime::host_owners::FrameSorter;
    fn memory_history(&self) -> &crate::cc::resources::memory_history::MemoryHistory;
    fn debug_rect_history(&self) -> &crate::cc::trees::debug_rect_history::DebugRectHistory;
    fn ActiveTreeLayerById<'a>(
        &'a self,
        receiver: &'a crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: i32,
    ) -> Option<&'a crate::runtime::layer::CompositorLayer>;
    fn PendingTreeLayerById<'a>(
        &'a self,
        receiver: &'a crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: i32,
    ) -> Option<&'a crate::runtime::layer::CompositorLayer>;
    fn IsPinchGestureActive(&self) -> bool;
    fn CurrentBeginFrameArgs(&self) -> &compositor_scheduler::begin_frame::BeginFrameArgs;
    fn CurrentBeginFrameInterval(&self) -> compositor_scheduler::TimeDelta;
    fn viewport_rect_for_tile_priority(&self) -> Rect;
    fn raster_caps(&self) -> &crate::cc::trees::raster_capabilities::RasterCapabilities;
    fn SetNeedsRedraw(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        animation_only: bool,
        skip_if_inside_draw: bool,
    );
    fn ResourceIdForUIResource(&self, id: UIResourceId) -> ResourceId;
    fn GetUIResourceSize(&self, id: UIResourceId) -> Size;
    fn IsUIResourceOpaque(&self, id: UIResourceId) -> bool;
    fn CreateUIResource(
        &mut self,
        receiver: &crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: UIResourceId,
        bitmap: &layerize_commit::ui_resource::UIBitmap,
    );
    fn DeleteUIResource(
        &mut self,
        receiver: &crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: UIResourceId,
    );
    fn EvictedUIResourcesExist(&self) -> bool;

    fn mutator_host(&self) -> &crate::runtime::input::MutatorHost;
    fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32);
    fn OnBrowserControlsParamsChanged(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        animate_height_changes: bool,
    );
    fn TopControlsShownRatioRange(&self) -> (f32, f32);
    fn BottomControlsShownRatioRange(&self) -> (f32, f32);
    fn DidChangeBrowserControlsPosition(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    );
    fn PendingTreeDidUpdatePageScale(&mut self);
    fn RecycleTreeDidUpdatePageScale(&mut self);
    fn OnPageScaleUpdated(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    );
    fn SetViewportDamage(&mut self, rect: Rect);
    fn external_viewport(&self) -> Rect;
    fn IsActiveTree(&self, id: LayerTreeId) -> bool;
    fn IsPendingTree(&self, id: LayerTreeId) -> bool;
    fn IsRecycleTree(&self, id: LayerTreeId) -> bool;
    fn IsSyncTree(&self, id: LayerTreeId) -> bool;
    fn HasPendingTree(&self) -> bool;
    fn HasRecycleTree(&self) -> bool;
    fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings;
    /// Synchronous canonical settings + live feature-service queries.
    fn TreesInVizInClientProcess(&self) -> bool;
    fn TreeAnimationsInVizInVizProcess(&self) -> bool;
    fn HasLayerTreeFrameSink(&self) -> bool;
    fn IsResourcelessSoftwareDraw(&self) -> bool;
    fn HasImageAnimationController(&self) -> bool;
    fn UpdateImageAnimationStateFromDrivers(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    );
    fn DidModifyTilePriorities(&mut self, pending_update_tiles: bool);
    fn TraceLayersUpdatedCount(&self, count: usize);

    fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId);
    fn PendingTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool);
    fn RecycleTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool);
    fn OnCanDrawStateChangedForTree(
        &mut self,
        receiver: &crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    );
    fn SetNeedsCommit(&mut self);
    fn MissingPropertyNodeForElementId(
        &self,
        mutation: crate::cc::trees::layer_tree_impl::PropertyMutation,
    );
    fn TraceDelegatedInkMetadataPush(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata);
    fn OuterViewportScrollNode<'a>(
        &'a self,
        receiver: &'a crate::cc::trees::layer_tree_impl::LayerTreeImpl,
    ) -> Option<&'a crate::cc::trees::scroll_node::ScrollNode>;
    /// Source native pointers are borrowed only inside this synchronous callback.
    fn WithScrollbarAnimationController(
        &mut self,
        receiver: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
        id: ElementId,
        callback: &mut dyn FnMut(Option<&mut crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>, &mut dyn crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationControllerClient<Transform=layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>),
    );
    fn DidAnimateScrollOffset(&mut self);
    fn TraceImageInvalidationCounts(
        &self,
        no_images: usize,
        no_invalidation: usize,
        invalidated: usize,
    );
    fn ClearHistory(&mut self);
    fn ClearCaches(&mut self);
    fn PushMutatorPropertiesFrom(
        &mut self,
        unsafe_state: &crate::cc::trees::commit_state::ThreadUnsafeCommitState,
        trees: &MainPropertyTreesFor,
    );
    fn CreateRenderSurface(&mut self, tree: LayerTreeId, id: ElementId) -> Box<crate::cc::layers::render_surface_impl::RenderSurfaceImpl>;
}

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

/// Field-level access to the live main-thread CommitState. Moves are explicit;
/// no aggregate commit/tree snapshot is fabricated at this boundary.
pub trait LayerTreeCommitState {
    fn property_trees(&self) -> &MainPropertyTreesFor;
    fn property_trees_mut(&mut self) -> &mut MainPropertyTreesFor;
    fn next_commit_forces_redraw(&self) -> bool;
    fn next_commit_forces_recalculate_raster_scales(&self) -> bool;
    fn needs_full_tree_sync(&self) -> bool;
    fn clear_caches_on_next_commit(&self) -> bool;
    fn needs_surface_ranges_sync(&self) -> bool;
    fn TakePresentationCallbacks(&mut self) -> Vec<layerize_commit::presentation_time_callback::PresentationCallback>;
    fn TakeSuccessfulPresentationCallbacks(&mut self) -> Vec<layerize_commit::presentation_time_callback::SuccessfulPresentationCallback>;
    fn SurfaceRanges(&self) -> std::collections::BTreeSet<compositor_values::surface_id::SurfaceRange>;
    fn scrollers_clobbering_active_value(&self) -> &std::collections::BTreeSet<ElementId>;
    fn picture_layer_ids_with_new_raster_source(&self) -> &std::collections::BTreeSet<i32>;
    fn TakeSwapPromises(&mut self) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>>;
    fn TakeEventMetrics(&mut self) -> Vec<compositor_values::event_metrics::EventMetrics>;
    fn ui_resource_request_queue(&mut self) -> Vec<layerize_commit::ui_resource::UIResourceRequest>;
    fn hud_layer_id(&self) -> i32;
    fn background_color(&self) -> Color4f;
    fn have_scroll_event_handlers(&self) -> bool;
    fn GetEventListenerProperties(&self, class: EventListenerClass) -> EventListenerProperties;
    fn property_change_forces_commit_criteria(&self) -> PropertyChangeForcesCommitCriteria;
    fn viewport_property_ids(&self) -> ViewportPropertyIds;
    fn selection(&self) -> &crate::cc::input::layer_selection_bound::LayerSelection;
    fn page_scale_factor(&self) -> f32;
    fn min_page_scale_factor(&self) -> f32;
    fn max_page_scale_factor(&self) -> f32;
    fn page_scale_factor_limits_set(&self) -> bool;
    fn browser_controls_params(
        &self,
    ) -> &crate::cc::trees::browser_controls_params::BrowserControlsParams;
    fn overscroll_behavior(&self) -> crate::cc::input::overscroll_behavior::OverscrollBehavior;
    fn top_controls_shown_ratio(&self) -> f32;
    fn bottom_controls_shown_ratio(&self) -> f32;
    fn display_color_spaces(&self) -> &compositor_values::display_color_spaces::RasterDisplayColorSpaces;
    fn external_page_scale_factor(&self) -> f32;
    fn painted_device_scale_factor(&self) -> f32;
    fn device_scale_factor(&self) -> f32;
    fn device_viewport_rect(&self) -> Rect;
    fn max_safe_area_inset_bottom(&self) -> f32;
    fn new_local_surface_id_request(&self) -> bool;
    fn screenshot_destination_token(&self) -> UnguessableToken;
    fn primary_main_frame_item_sequence_number(&self) -> i64;
    fn local_surface_id_from_parent(&self) -> &compositor_values::surface_id::LocalSurfaceId;
    fn TakePendingPageScaleAnimation(
        &mut self,
    ) -> Option<Box<crate::cc::input::page_scale_animation::PendingPageScaleAnimation>>;
    fn force_send_metadata_request(&self) -> bool;
    fn display_transform_hint(&self) -> OverlayTransform;
    fn TakeDelegatedInkMetadata(&mut self) -> Option<Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata>>;
    fn ViewTransitionRequests(&mut self) -> &mut Vec<Option<Box<layerize_commit::view_transition_request::ViewTransitionRequest>>>;
}
pub trait LayerTreeUnsafeCommitState {
    fn HasRootLayer(&self) -> bool;
}

pub trait LayerTreeRenderSurface: PropertyTreeRenderSurface {
    fn SetOcclusionInContentSpace(
        &mut self,
        occlusion: crate::cc::trees::occlusion::Occlusion<layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>,
    );
    fn AncestorPropertyChanged(&self, trees: &PropertyTreesFor) -> bool;
    fn NoteAncestorPropertyChanged(&mut self);
}

// cc::MutatorHost's LayerTreeImpl queries (cc/trees/mutator_host.h), shared.
pub use layerize_commit::mutator_host::LayerTreeMutatorHost;

/// Only borrowed owner fields required by draw_property_utils. This view never
/// owns a layer, node, tree, raster result, or copied configuration aggregate.
pub struct LayerTreeDrawState<'a> {
    pub layers: &'a mut crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer>,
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

pub trait LayerTreeUIResourceRequest {
    fn GetType(&self) -> UIResourceRequestType;
    fn GetId(&self) -> UIResourceId;
    fn GetBitmap(&self) -> &layerize_commit::ui_resource::UIBitmap;
}


pub trait LayerTreeViewTransitionRequest {
    fn IsSave(&self) -> bool;
    fn token(&self) -> compositor_layers::cc::trees::draw_property_utils::draw_property::ViewTransitionToken;
    fn sequence_id(&self) -> u32;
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

// Rust borrowed field access to the canonical source CommitState. This facet
// never owns/copies the aggregate; take() corresponds to each native std::move.
impl LayerTreeCommitState
    for crate::cc::trees::commit_state::CommitState
{
    fn property_trees(&self) -> &MainPropertyTreesFor {
        &self.property_trees
    }
    fn property_trees_mut(&mut self) -> &mut MainPropertyTreesFor {
        &mut self.property_trees
    }
    fn next_commit_forces_redraw(&self) -> bool {
        self.next_commit_forces_redraw
    }
    fn next_commit_forces_recalculate_raster_scales(&self) -> bool {
        self.next_commit_forces_recalculate_raster_scales
    }
    fn needs_full_tree_sync(&self) -> bool {
        self.needs_full_tree_sync
    }
    fn clear_caches_on_next_commit(&self) -> bool {
        self.clear_caches_on_next_commit
    }
    fn needs_surface_ranges_sync(&self) -> bool {
        self.needs_surface_ranges_sync
    }
    fn TakePresentationCallbacks(&mut self) -> Vec<layerize_commit::presentation_time_callback::PresentationCallback> {
        std::mem::take(&mut self.pending_presentation_callbacks)
    }
    fn TakeSuccessfulPresentationCallbacks(&mut self) -> Vec<layerize_commit::presentation_time_callback::SuccessfulPresentationCallback> {
        std::mem::take(&mut self.pending_successful_presentation_callbacks)
    }
    fn SurfaceRanges(&self) -> std::collections::BTreeSet<compositor_values::surface_id::SurfaceRange> {
        Self::SurfaceRanges(self)
    }
    fn scrollers_clobbering_active_value(&self) -> &std::collections::BTreeSet<ElementId> {
        &self.scrollers_clobbering_active_value
    }
    fn picture_layer_ids_with_new_raster_source(&self) -> &std::collections::BTreeSet<i32> {
        &self.picture_layer_ids_with_new_raster_source
    }
    fn TakeSwapPromises(&mut self) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
        std::mem::take(&mut self.swap_promises)
    }
    fn TakeEventMetrics(&mut self) -> Vec<compositor_values::event_metrics::EventMetrics> {
        std::mem::take(&mut self.event_metrics)
    }
    fn ui_resource_request_queue(&mut self) -> Vec<layerize_commit::ui_resource::UIResourceRequest> {
        std::mem::take(&mut self.ui_resource_request_queue)
    }
    fn hud_layer_id(&self) -> i32 {
        self.hud_layer_id
    }
    fn background_color(&self) -> Color4f {
        self.background_color
    }
    fn have_scroll_event_handlers(&self) -> bool {
        self.have_scroll_event_handlers
    }
    fn GetEventListenerProperties(&self, class: EventListenerClass) -> EventListenerProperties {
        Self::GetEventListenerProperties(self, class)
    }
    fn property_change_forces_commit_criteria(&self) -> PropertyChangeForcesCommitCriteria {
        self.property_change_forces_commit_criteria
    }
    fn viewport_property_ids(&self) -> ViewportPropertyIds {
        self.viewport_property_ids
    }
    fn selection(&self) -> &crate::cc::input::layer_selection_bound::LayerSelection {
        &self.selection
    }
    fn page_scale_factor(&self) -> f32 {
        self.page_scale_factor
    }
    fn min_page_scale_factor(&self) -> f32 {
        self.min_page_scale_factor
    }
    fn max_page_scale_factor(&self) -> f32 {
        self.max_page_scale_factor
    }
    fn page_scale_factor_limits_set(&self) -> bool {
        self.page_scale_factor_limits_set
    }
    fn browser_controls_params(
        &self,
    ) -> &crate::cc::trees::browser_controls_params::BrowserControlsParams {
        &self.browser_controls_params
    }
    fn overscroll_behavior(&self) -> crate::cc::input::overscroll_behavior::OverscrollBehavior {
        self.overscroll_behavior
    }
    fn top_controls_shown_ratio(&self) -> f32 {
        self.top_controls_shown_ratio
    }
    fn bottom_controls_shown_ratio(&self) -> f32 {
        self.bottom_controls_shown_ratio
    }
    fn display_color_spaces(&self) -> &compositor_values::display_color_spaces::RasterDisplayColorSpaces {
        &self.display_color_spaces
    }
    fn external_page_scale_factor(&self) -> f32 {
        self.external_page_scale_factor
    }
    fn painted_device_scale_factor(&self) -> f32 {
        self.painted_device_scale_factor
    }
    fn device_scale_factor(&self) -> f32 {
        self.device_scale_factor
    }
    fn device_viewport_rect(&self) -> Rect {
        self.device_viewport_rect
    }
    fn max_safe_area_inset_bottom(&self) -> f32 {
        self.max_safe_area_insets.bottom
    }
    fn new_local_surface_id_request(&self) -> bool {
        self.new_local_surface_id_request
    }
    fn screenshot_destination_token(&self) -> UnguessableToken {
        self.screenshot_destination_token
    }
    fn primary_main_frame_item_sequence_number(&self) -> i64 {
        self.primary_main_frame_item_sequence_number
    }
    fn local_surface_id_from_parent(&self) -> &compositor_values::surface_id::LocalSurfaceId {
        &self.local_surface_id_from_parent
    }
    fn TakePendingPageScaleAnimation(
        &mut self,
    ) -> Option<Box<crate::cc::input::page_scale_animation::PendingPageScaleAnimation>> {
        self.pending_page_scale_animation.take()
    }
    fn force_send_metadata_request(&self) -> bool {
        self.force_send_metadata_request
    }
    fn display_transform_hint(&self) -> OverlayTransform {
        self.display_transform_hint
    }
    fn TakeDelegatedInkMetadata(&mut self) -> Option<Box<viz_common::compositor_frame_metadata::DelegatedInkMetadata>> {
        self.delegated_ink_metadata.take()
    }
    fn ViewTransitionRequests(&mut self) -> &mut Vec<Option<Box<layerize_commit::view_transition_request::ViewTransitionRequest>>> {
        &mut self.view_transition_requests
    }
}
impl LayerTreeUnsafeCommitState
    for crate::cc::trees::commit_state::ThreadUnsafeCommitState
{
    fn HasRootLayer(&self) -> bool {
        self.root_layer.is_some()
    }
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
    impl LayerTreeScrollHost for dyn LayerTreeHost + '_ {
        fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
            LayerTreeHost::settings(self)
        }
        fn IsCCSlimmingEnabled(&self) -> bool {
            LayerTreeHost::IsCCSlimmingEnabled(self)
        }
        fn TreesInVizInClientProcess(&self) -> bool {
            LayerTreeHost::TreesInVizInClientProcess(self)
        }
        fn IsActiveTree(&self, id: LayerTreeId) -> bool {
            LayerTreeHost::IsActiveTree(self, id)
        }
        fn HasPendingTree(&self) -> bool {
            LayerTreeHost::HasPendingTree(self)
        }
        fn HasRecycleTree(&self) -> bool {
            LayerTreeHost::HasRecycleTree(self)
        }
        fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId) {
            LayerTreeHost::RequestImplSideInvalidationForRasterInducingScroll(self, id)
        }
        fn PendingTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
            LayerTreeHost::PendingTreeDidUpdateScrollOffset(self, id, pushed)
        }
        fn RecycleTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
            LayerTreeHost::RecycleTreeDidUpdateScrollOffset(self, id, pushed)
        }
        fn DidAnimateScrollOffset(&mut self) {
            LayerTreeHost::DidAnimateScrollOffset(self)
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
            callback:&mut dyn FnMut(Option<&mut crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>, &mut dyn crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationControllerClient<Transform=layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>),
        );
    }
    impl LayerTreeScaleHost for dyn LayerTreeHost + '_ {
        fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32) {
            LayerTreeHost::ReportUnexpectedOopifPageScaleOnce(self, scale)
        }
        fn PendingTreeDidUpdatePageScale(&mut self) {
            LayerTreeHost::PendingTreeDidUpdatePageScale(self)
        }
        fn RecycleTreeDidUpdatePageScale(&mut self) {
            LayerTreeHost::RecycleTreeDidUpdatePageScale(self)
        }
        fn OnPageScaleUpdated(&mut self, receiver: &mut LayerTreeImpl) {
            LayerTreeHost::OnPageScaleUpdated(self, receiver)
        }
        fn OuterViewportScrollNode<'a>(
            &'a self,
            receiver: &'a LayerTreeImpl,
        ) -> Option<&'a crate::cc::trees::scroll_node::ScrollNode> {
            LayerTreeHost::OuterViewportScrollNode(self, receiver)
        }
        fn WithScrollbarAnimationController(
            &mut self,
            receiver: &mut LayerTreeImpl,
            id: ElementId,
            callback:&mut dyn FnMut(Option<&mut crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>, &mut dyn crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationControllerClient<Transform=layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>),
        ) {
            LayerTreeHost::WithScrollbarAnimationController(self, receiver, id, callback)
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
        fn DrawTransform(&self) -> &layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>;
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
        for LayerTreeDrawHostRef<'_, dyn LayerTreeHost + '_>
    {
        fn WithPictureContextParts(
            &mut self,
            selected: LayerTreeId,
            callback: &mut dyn FnMut(
                &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
                &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
                &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
                &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
            ),
        ) {
            self.0.WithPictureContextParts(selected, callback)
        }
    }
    impl LayerTreeDrawHost
        for LayerTreeDrawHostRef<'_, dyn LayerTreeHost + '_>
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
        fn DrawTransform(&self) -> &layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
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

pub trait LayerTreeRemainingStorage {
    fn LayerObjectIdentity(&self, id: i32) -> Option<usize>;
    fn selected_id(&self) -> i32;
    fn WithScrollbarGeometry(
        &mut self,
        id: i32,
        callback: &mut dyn FnMut(&mut dyn LayerTreeScrollbarGeometry),
    );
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
/// Full-lifecycle-only host callbacks. cc registration/map/opacity decisions
/// remain in canonical LTI; the client resolves actual current/rest storage.
pub trait LayerTreeScrollbarRegistrationHost {
    fn DidRegisterScrollbarLayer(&mut self, id: ElementId, orientation: ScrollbarOrientation);
    fn DidUnregisterScrollbarLayer(
        &mut self,
        id: ElementId,
        orientation: ScrollbarOrientation,
        client: &mut dyn compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient,
    );
    fn RegisterScrollbarAnimationController(
        &mut self,
        id: ElementId,
        opacity: f32,
        tree: &dyn ScrollbarControllerTree,
        client: &mut dyn compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient,
    );
}
