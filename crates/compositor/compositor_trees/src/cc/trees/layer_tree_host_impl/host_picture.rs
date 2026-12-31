//! Borrow-only constructor inputs for the CPU type family's short Picture
//! contexts. No private host facade or owner backpointer crosses this boundary.
use crate::cc::trees::layer_tree_host_impl::services::HostImplDelegateId;
use crate::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use crate::cc::trees::layer_tree_impl::services::LayerTreeHostId;
use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
use crate::cc::{
    debug::layer_tree_debug_state::LayerTreeDebugState,
    input::input_handler::InputHandlerView,
    scheduler::begin_frame_tracker::BeginFrameTracker,
    trees::{
        animated_paint_worklet_tracker::AnimatedPaintWorkletTracker,
        image_animation_controller::ImageAnimationController, layer_tree_impl::LayerTreeImpl,
        layer_tree_settings::LayerTreeSettings, raster_capabilities::RasterCapabilities,
    },
};
/// Source raw tree pointers retain either their actual resident slot/receiver,
/// or the selected identity whose resident fields the caller is already lending.
/// Selected is never interpreted as a missing tree.
pub enum HostPictureTreeSlot<'a> {
    Resident(&'a mut Option<Box<LayerTreeImpl>>),
    Direct(&'a mut LayerTreeImpl),
    Selected(LayerTreeId),
}
pub struct HostPictureFields<'a> {
    pub owner_id: LayerTreeHostId,
    pub selected_id: LayerTreeId,
    pub active: HostPictureTreeSlot<'a>,
    pub pending: HostPictureTreeSlot<'a>,
    pub recycle: HostPictureTreeSlot<'a>,
    pub settings: &'a LayerTreeSettings,
    pub debug_state: &'a LayerTreeDebugState,
    pub raster_caps: &'a RasterCapabilities,
    pub global_tile_state: &'a mut crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    pub resource_pool: &'a mut Option<Box<crate::cc::resources::resource_pool::ResourcePool>>,
    pub resource_provider: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
    pub layer_context: &'a mut Option<Box<crate::runtime::host_owners::LayerContext>>,
    pub latency_monitors:
        &'a std::collections::BTreeSet<crate::cc::trees::layer_tree_host_impl::services::HostImplLatencyMonitorId>,
    pub events_metrics: &'a mut crate::runtime::host_owners::EventsMetricsManager,
    pub checker: Option<compositor_tile::tile_manager_services::CheckerImageTrackerId>,
    pub tile_store: &'a mut compositor_tile::tile_manager::TileStore,
    pub image_animation_controller: &'a mut Option<Box<ImageAnimationController>>,
    pub paint_worklet_tracker: &'a mut AnimatedPaintWorkletTracker,
    pub requires_high_res_to_draw: &'a bool,
    pub external_viewport: &'a layerize_commit::geometry::Rect,
    pub viewport_rect_for_tile_priority: &'a layerize_commit::geometry::Rect,
    pub layer_tree_frame_sink: &'a Option<HostImplFrameSinkId>,
    pub current_begin_frame_tracker: &'a BeginFrameTracker,
    pub delegate: HostImplDelegateId,
    /// None is the source's genuinely absent input_delegate_ before creation;
    /// input-triggered draw always supplies Some(actual borrowed View).
    pub input_view: Option<InputHandlerView<'a>>,
    pub services: &'a mut crate::runtime::host_services::CpuHostServices,
    pub ui_resources: &'a dyn HostUIResourceRead,
}

pub trait HostUIResourceRead {
    fn ResourceIdForUIResource(
        &self,
        id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId;
    fn GetUIResourceSize(&self, id: crate::cc::trees::layer_tree_impl::services::UIResourceId) -> layerize_commit::geometry::Size;
}
pub struct EmptyHostUIResourceRead;
impl HostUIResourceRead for EmptyHostUIResourceRead {
    fn ResourceIdForUIResource(
        &self,
        _id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId {
        crate::cc::trees::layer_tree_impl::services::ResourceId::default()
    }
    fn GetUIResourceSize(
        &self,
        _id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> layerize_commit::geometry::Size {
        layerize_commit::geometry::Size::default()
    }
}
pub static EMPTY_HOST_UI_RESOURCES: EmptyHostUIResourceRead = EmptyHostUIResourceRead;

/// Independent immutable platform/feature capability. It contains no cc owner,
/// tree, layer or manager; all decisions remain in the source host helpers.
// Kept: engine service injected by the compositor facade (reads the
// engine's scheduler and frame-sink state).
pub trait HostPictureReadEnvironment:
    crate::cc::trees::layer_tree_host_impl::services::HostColorContextServices
{
    fn SettingsFeatures(&self) -> &dyn compositor_scheduler::settings::LayerTreeSettingsFeatures;
    fn IsLowEndDevice(&self) -> bool;
    fn IsCCSlimmingEnabled(&self) -> bool;
    fn IsReadyToActivate(&self, delegate: HostImplDelegateId) -> bool;
}

/// IDs and tracing are independent process capabilities. This interface cannot
/// find a compositor owner, allocate a tile, release a resource, or schedule.
// Kept: engine service injected by the compositor facade (tiling ids and
// tile traces over the embedder's event sink).
pub trait HostPictureTileServices {
    fn AllocateTilingId(&mut self) -> compositor_tile::tile_types::PictureLayerTilingId;
    fn TraceTileDeleted(
        &self,
        category: &str,
        event: &str,
        id: compositor_tile::tile_types::TileTraceId,
        flow: &str,
    );
    fn MakeTileTrace(
        &self,
        category: &str,
        value: &mut dyn layerize_commit::property_types::PropertyTrace,
        name: &str,
        id: compositor_tile::tile_types::TileTraceId,
    );
}

/// Independent external side effects consumed by native scrollbar registration.
/// The capability owns no cc tree, layer, controller or mutator state.
// Kept: engine service injected by the compositor facade (posts
// autoscroll tasks onto the engine task queue).
pub trait HostPictureRegistrationServices {
    fn PostDelayedAutoscrollTask(
        &mut self,
        owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
        delay: compositor_scheduler::TimeDelta,
    );
    fn ScrollAnimationAbort(
        &mut self,
        mutator: &mut crate::runtime::input::MutatorHost,
        id: compositor_input::input_types::ElementId,
    );
}
use compositor_input::scrollbar_controller_boundary::IScrollbarRegistration;

/// Actual owner fields needed by HostImpl's registration source bodies. The
/// InputHandler controller is split from its simultaneous readonly InputView.
pub struct HostPictureRegistrationFields<'a> {
    pub owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
    pub settings: &'a LayerTreeSettings,
    pub input_registration: Option<&'a mut (dyn IScrollbarRegistration + 'static)>,
    pub controllers: &'a mut std::collections::HashMap<
        compositor_input::input_types::ElementId,
        Option<Box<crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>>,
    >,
    pub flashed: &'a mut std::collections::HashSet<compositor_input::input_types::ElementId>,
    pub previously_visible: &'a mut std::collections::BTreeSet<compositor_input::input_types::ElementId>,
    pub accumulated: &'a mut std::collections::HashMap<
        compositor_input::input_types::ElementId,
        layerize_commit::geometry::Vector2dF,
    >,
    pub mutator: &'a mut crate::runtime::input::MutatorHost,
    pub services: &'a mut dyn HostPictureRegistrationServices,
}

/// Same resident registration fields before the external services are lent.
pub struct HostPictureRegistrationOwnerFields<'a> {
    pub owner: crate::cc::trees::layer_tree_host_impl::services::HostImplWeak,
    pub settings: &'a LayerTreeSettings,
    pub input_registration: Option<&'a mut (dyn IScrollbarRegistration + 'static)>,
    pub controllers: &'a mut std::collections::HashMap<
        compositor_input::input_types::ElementId,
        Option<Box<crate::cc::input::scrollbar_animation_controller::ScrollbarAnimationController>>,
    >,
    pub flashed: &'a mut std::collections::HashSet<compositor_input::input_types::ElementId>,
    pub previously_visible: &'a mut std::collections::BTreeSet<compositor_input::input_types::ElementId>,
    pub accumulated: &'a mut std::collections::HashMap<
        compositor_input::input_types::ElementId,
        layerize_commit::geometry::Vector2dF,
    >,
    pub mutator: &'a mut crate::runtime::input::MutatorHost,
}

/// External checker/invalidator calls only, with actual native identities. All
/// scheduling and invalidation decisions remain in translated source methods.
// Kept: engine service injected by the compositor facade (routes
// invalidation and decode hints to the engine's scheduler and checker).
pub trait HostPictureMutationServices {
    fn RequestImplSideInvalidation(
        &mut self,
        delegate: HostImplDelegateId,
        needs_first_draw_on_activation: bool,
    );
    fn UpdateCheckerImageDecodingHints(
        &mut self,
        checker: compositor_tile::tile_manager_services::CheckerImageTrackerId,
        modes: compositor_layers::cc::layers::picture_layer_impl::context::PictureImageDecodingModeMap,
    );
}

/// Native external redraw and Viz primitives. Each owner argument is borrowed
/// only for this call; implementations must not retain compositor state.
pub trait HostPictureRedrawServices {
    fn SettingsFeatures(&self) -> &dyn compositor_scheduler::settings::LayerTreeSettingsFeatures;
    fn DelegateIsInsideDraw(&self, delegate: HostImplDelegateId) -> bool;
    fn NotifyLatencyInfoSwapPromiseMonitor(
        &mut self,
        id: crate::cc::trees::layer_tree_host_impl::services::HostImplLatencyMonitorId,
    ) -> Option<Box<layerize_commit::swap_promise::SwapPromise>>;
    fn SaveActiveEventMetrics(&mut self, events: &mut crate::runtime::host_owners::EventsMetricsManager);
    fn DelegateSetNeedsRedrawOnImplThread(&mut self, delegate: HostImplDelegateId);
}
// Kept: engine service injected by the compositor facade (tile release
// over the engine's resource and display transport).
pub trait HostPictureReleaseServices: HostPictureRedrawServices
{
    fn TraceTileStateNotification(&mut self);
    fn UpdateDisplayTile(
        &mut self,
        context: &mut crate::runtime::host_owners::LayerContext,
        layer: &dyn crate::cc::trees::layer_tree_host_impl::services::PictureLayerDisplayRead,
        tiling: &crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
        tile: &crate::cc::tiles::tile::Tile,
        provider: &mut crate::runtime::host_owners::ClientResourceProvider,
        sink: HostImplFrameSinkId,
        update_damage: bool,
    );
}
