pub mod host_picture;
pub mod services;
use crate::runtime::skia::SkRegion;
use crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
// Translation status: in_progress
// Source: cc/trees/layer_tree_host_impl.h:1-1417
// Source: cc/trees/layer_tree_host_impl.cc:1-6496
// Copyright 2011 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::Size;
use crate::cc::trees::layer_tree_host_impl::services::*;
use layerize_commit::property_tree_services::PropertyTreeTransform;
use compositor_scheduler::TimeDelta;
use crate::cc::base::math_util::MathUtil;
use crate::cc::trees::mobile_optimized_viewport_util;
use crate::cc::trees::property_ids::kInvalidPropertyNodeId;
use crate::cc::trees::property_tree::TransformTree;
use crate::cc::trees::raster_capabilities::RasterCapabilities;
use std::collections::{BTreeMap, HashMap};

// Source: cc/trees/layer_tree_host_impl.h:130-135
#[derive(Clone, Copy, Debug, Default)]
pub struct UIResourceChange {
    pub resource_created: bool,
    pub resource_deleted: bool,
}
pub type UIResourceChangeMap<Id> = HashMap<Id, UIResourceChange>;
// Source: cc/trees/layer_tree_host_impl.h:152-177
// Source: cc/trees/layer_tree_host_impl.cc:578-583
pub struct UIResourceData {
    pub opaque: bool,
    pub shared_mapping: crate::runtime::host_resources::SharedMemoryMapping,
    pub shared_image: Option<crate::runtime::resources::RasterSharedImage>,
    pub resource_id_for_export: crate::cc::trees::layer_tree_impl::services::ResourceId,
    pub size: Size,
}
impl Default for UIResourceData {
    fn default() -> Self {
        Self {
            opaque: false,
            shared_mapping: crate::runtime::host_resources::SharedMemoryMapping::default(),
            shared_image: None,
            resource_id_for_export: crate::cc::trees::layer_tree_impl::services::ResourceId::default(),
            size: Size::default(),
        }
    }
}
impl crate::cc::trees::layer_tree_host_impl::host_picture::HostUIResourceRead
    for HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>
{
    fn ResourceIdForUIResource(
        &self,
        id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId {
        self.get(&id).map_or(
            crate::cc::trees::layer_tree_impl::services::ResourceId::default(),
            |data| data.resource_id_for_export,
        )
    }
    fn GetUIResourceSize(&self, id: crate::cc::trees::layer_tree_impl::services::UIResourceId) -> Size {
        self.get(&id).map_or(Size::default(), |data| data.size)
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:166-187
const kAssumeOverlapThreshold: usize = 100;
const kHasInputResetDelay: TimeDelta = TimeDelta::Milliseconds(250);
const kScrollDeltaThreshold: f32 = 25.;
const kIntersectionThresholdAreaPercentage: f32 = 5. / 100.;
const kContainsSrgbCacheSize: usize = 3;

// Source: cc/trees/layer_tree_host_impl.cc:188-202
fn AccumulateInvalidatedArea(
    layer: &crate::runtime::layer::CompositorLayer,
    trees: &PropertyTreesFor,
    total: &mut CheckedU32,
) {
    let region =
        layer.GetInvalidationRegionForDebugging();
    if region.IsEmpty() || !layer.draws_content() {
        return;
    }
    for rect in &region {
        total.AddCheckedRectArea(MathUtil::MapEnclosingClippedRect(
            &layer.ScreenSpaceTransform(trees),
            rect,
        ));
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:204-211
fn IsMobileOptimized(tree: &generate_frame::HostTreeView<'_, '_>) -> bool {
    mobile_optimized_viewport_util::IsMobileOptimized(
        tree.min_page_scale_factor(),
        tree.max_page_scale_factor(),
        tree.current_page_scale_factor(),
        tree.ScrollableViewportSize(),
        tree.ScrollableSize(),
        tree.viewport_mobile_optimized(),
    )
}
// Source: cc/trees/layer_tree_host_impl.cc:213-225
fn DidVisibilityChange(services: &(impl HostImplDebugServices + ?Sized), id: u64, visible: bool) {
    if visible {
        services.BeginVisibilityTrace(id);
        return;
    }
    services.EndVisibilityTrace(id);
}
// Source: cc/trees/layer_tree_host_impl.cc:227-238
fn PopulateMetadataContentColorUsage(
    tree: &generate_frame::HostTreeView<'_, '_>,
    frame: &impl HostImplFrameLayerList,
    metadata: &mut impl HostImplFrameMetadata,
) {
    metadata.set_content_color_usage(ContentColorUsage::kSRGB);
    for id in frame.will_draw_layers() {
        if let Some(layer) = tree.LayerById(*id) {
            metadata.set_content_color_usage(std::cmp::max(
                metadata.content_color_usage(),
                layer.GetContentColorUsage(),
            ));
        }
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:243-252
fn VerboseLogEnabled(services: &(impl HostImplDebugServices + ?Sized)) -> bool {
    if !services.VlogIsOn(3) {
        return false;
    }
    if services.VlogIsOn(4) {
        return true;
    }
    services
        .GetClientNameForMetrics()
        .is_some_and(|name| name == "Renderer")
}
// Source: cc/trees/layer_tree_host_impl.cc:254-257
fn ClientNameForVerboseLog(services: &(impl HostImplDebugServices + ?Sized)) -> &str {
    services
        .GetClientNameForMetrics()
        .unwrap_or("<unknown client>")
}
// Source: cc/trees/layer_tree_host_impl.cc:259-281
fn ShouldDumpCompositorFrame(
    services: &(impl HostImplDebugServices + ?Sized),
    begin: &mut u32,
    end: &mut u32,
) -> bool {
    let Some(param) = services.DumpCompositorFrameSwitch() else {
        *begin = 0;
        *end = 0;
        return false;
    };
    *begin = 1;
    *end = 10;
    if !param.is_empty() {
        let tokens: Vec<&str> = param
            .split(',')
            .map(|s| {
                s.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{b}' | '\u{c}'))
            })
            .collect();
        if tokens.len() == 2 {
            if let (Ok(a), Ok(b)) = (tokens[0].parse::<u32>(), tokens[1].parse::<u32>()) {
                if a < b {
                    *begin = a;
                    *end = b;
                }
            }
        }
    }
    true
}
// Source: cc/trees/layer_tree_host_impl.cc:283-299
fn DoDumpCompositorFrame(
    services: &(impl HostImplDebugServices + ?Sized),
    data: &str,
    client: bool,
    viz: bool,
    token: u32,
) {
    let prefix;
    if client {
        prefix = "compositor_frame_client_";
    } else if viz {
        prefix = "compositor_frame_viz_";
    } else {
        return;
    }
    let filename = format!("{prefix}{token}.txt");
    let result = services.WriteFileInCurrentDirectory(&filename, data);
    assert!(result);
}
// Source: cc/trees/layer_tree_host_impl.cc:301-304
pub struct HeuristicFixedOrStickyOccluder {
    rect: Rect,
    transform_tree_index: i32,
}
// Source: cc/trees/layer_tree_host_impl.cc:309-335
fn GetFirstStickyAncestorOrViewportScrollNode<T: PropertyTreeTransform>(
    id: i32,
    tree: &TransformTree<T>,
    inner: i32,
    outer: i32,
    cache: &mut BTreeMap<i32, i32>,
) -> i32 {
    if id == kInvalidPropertyNodeId {
        return kInvalidPropertyNodeId;
    }
    if let Some(result) = cache.get(&id) {
        return *result;
    }
    let node = tree.Node(id);
    if node.sticky_position_constraint_id != kInvalidPropertyNodeId
        || id == inner
        || id == outer
        || node.parent_id == kInvalidPropertyNodeId
    {
        cache.insert(id, id);
        return id;
    }
    let root =
        GetFirstStickyAncestorOrViewportScrollNode(node.parent_id, tree, inner, outer, cache);
    cache.insert(id, root);
    root
}
// Source: cc/trees/layer_tree_host_impl.cc:351-362
fn IsFixedOrStickyOccluderTransform<T: PropertyTreeTransform>(
    id: i32,
    tree: &TransformTree<T>,
    inner: i32,
    outer: i32,
    cache: &mut BTreeMap<i32, i32>,
) -> bool {
    let nearest = GetFirstStickyAncestorOrViewportScrollNode(id, tree, inner, outer, cache);
    nearest != kInvalidPropertyNodeId && nearest != outer
}
// Source: cc/trees/layer_tree_host_impl.cc:366-411
fn CalculateVisibleBounds(
    layer: &crate::runtime::layer::CompositorLayer,
    trees: &PropertyTreesFor,
    rect: &impl HostImplTrackedElementRect,
    occluders: &[HeuristicFixedOrStickyOccluder],
    tree: &TransformTree<layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>,
    inner: i32,
    outer: i32,
    cache: &mut BTreeMap<i32, i32>,
) -> Rect {
    let mut visible = layer.VisibleLayerRect(trees);
    visible.Intersect(rect.visible_bounds());
    let mut screen =
        MathUtil::ProjectEnclosingClippedRect(&layer.ScreenSpaceTransform(trees), visible);
    if rect.should_exclude_fixed_and_sticky_occlusions() {
        let id = layer.transform_tree_index();
        let nearest = GetFirstStickyAncestorOrViewportScrollNode(id, tree, inner, outer, cache);
        for occluder in occluders {
            let occluder_nearest = GetFirstStickyAncestorOrViewportScrollNode(
                occluder.transform_tree_index,
                tree,
                inner,
                outer,
                cache,
            );
            if occluder_nearest != kInvalidPropertyNodeId && occluder_nearest == nearest {
                continue;
            }
            screen.Subtract(occluder.rect);
            if screen.IsEmpty() {
                break;
            }
        }
    }
    screen
}

// Source: cc/trees/layer_tree_host_impl.cc:426-470
// The native non-owning pointer can only alias this source owning field.
// Rust represents that alias choice without an unsafe self-referential pointer.
enum ImageDecodeCacheAlias {
    Owned,
}
struct ImageDecodeCacheHolder<F: HostImplImageDecodeFactory> {
    image_decode_cache_: Option<Box<F::ImageDecodeCache>>,
    image_decode_cache_ptr_: Option<ImageDecodeCacheAlias>,
}
impl<F: HostImplImageDecodeFactory> ImageDecodeCacheHolder<F> {
    fn new(
        factory: &F,
        caps: &RasterCapabilities,
        provider: F::RasterContextProvider,
        budget: usize,
        filter: Option<&F::DarkModeFilter>,
    ) -> Self {
        let cache;
        if caps.use_gpu_rasterization {
            let color = factory.ToClosestSkColorType(caps.tile_format);
            cache = factory.CreateGpuImageDecodeCache(
                provider,
                color,
                budget,
                caps.max_texture_size,
                filter,
            );
        } else {
            cache = factory.CreateSoftwareImageDecodeCache(
                factory.ToClosestSkColorType(caps.tile_format),
                budget,
            );
        }
        let image_decode_cache_ = Some(cache);
        let mut image_decode_cache_ptr_ = None;
        if image_decode_cache_.is_some() {
            image_decode_cache_ptr_ = Some(ImageDecodeCacheAlias::Owned);
        }
        Self {
            image_decode_cache_,
            image_decode_cache_ptr_,
        }
    }
    fn SetShouldAggressivelyFreeResources(&mut self, aggressive: bool) {
        if let Some(cache) = self.image_decode_cache_.as_mut() {
            cache.SetShouldAggressivelyFreeResources(aggressive);
        }
    }
    fn image_decode_cache(&self) -> &F::ImageDecodeCache {
        debug_assert!(self.image_decode_cache_ptr_.is_some());
        match self.image_decode_cache_ptr_.as_ref().unwrap() {
            ImageDecodeCacheAlias::Owned => self.image_decode_cache_.as_deref().unwrap(),
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:457-460.
    // Const C++ pointer getter permits mutation of the same owned allocation;
    // Rust exposes a separate mutable borrow for callers owning &mut self.
    fn image_decode_cache_mut(&mut self) -> &mut F::ImageDecodeCache {
        debug_assert!(self.image_decode_cache_ptr_.is_some());
        match self.image_decode_cache_ptr_.as_ref().unwrap() {
            ImageDecodeCacheAlias::Owned => self.image_decode_cache_.as_deref_mut().unwrap(),
        }
    }
}

use compositor_scheduler::begin_frame::BeginFrameArgs;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use crate::cc::trees::layer_tree_impl::services::LayerTreeHostId;
use crate::cc::trees::layer_tree_impl::services::UnguessableToken;
use compositor_draw::render_metadata::VerticalScrollDirection;
use crate::cc::{
    benchmarks::micro_benchmark_controller_impl::MicroBenchmarkControllerImpl,
    debug::layer_tree_debug_state::LayerTreeDebugState,
    input::{
        browser_controls_offset_manager::BrowserControlsOffsetManager,
        page_scale_animation::PageScaleAnimation,
        scrollbar_animation_controller::ScrollbarAnimationController,
    },
    layers::viewport::Viewport,
    resources::memory_history::MemoryHistory,
    scheduler::begin_frame_tracker::BeginFrameTracker,
    trees::{
        animated_paint_worklet_tracker::AnimatedPaintWorkletTracker,
        debug_rect_history::DebugRectHistory, image_animation_controller::ImageAnimationController,
        layer_tree_impl::LayerTreeImpl, layer_tree_settings::LayerTreeSettings,
        managed_memory_policy::ManagedMemoryPolicy,
        presentation_time_callback_buffer::PresentationTimeCallbackBuffer,
        render_frame_metadata::RenderFrameMetadata, throttle_decider::ThrottleDecider,
        unbounded_frame_sink_handler::UnboundedFrameSinkHandler,
    },
};
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};

// Source: cc/trees/layer_tree_host_impl.h:1272-1276.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImplThreadPhase {
    IDLE,
    INSIDE_IMPL_FRAME,
}

// Source: cc/trees/layer_tree_host_impl.h:948-952,1092-1412.
// Rust drops fields in declaration order; C++ drops in reverse declaration
// order. Fields below deliberately follow the C++ destruction order. The
// explicit Destroy body runs first, then weak_factory_ invalidates all posted
// callbacks before any member can be destroyed. Identity is the typed `this`.
pub struct LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.h:1412.
    weak_factory_: Arc<()>,
    // Source: cc/trees/layer_tree_host_impl.h:1408.
    unbounded_local_surface_id_: compositor_values::surface_id::LocalSurfaceId,
    // Source: cc/trees/layer_tree_host_impl.h:1407.
    unbounded_frame_sink_id_:
        crate::runtime::types::FrameSinkId,
    // Source: cc/trees/layer_tree_host_impl.h:1405.
    unbounded_frame_sink_handler_: Option<Box<UnboundedFrameSinkHandler<crate::CompositorHostTypes>>>,
    // Source: cc/trees/layer_tree_host_impl.h:1403.
    dump_compositor_frame_end_: u32,
    // Source: cc/trees/layer_tree_host_impl.h:1402.
    dump_compositor_frame_begin_: u32,
    // Source: cc/trees/layer_tree_host_impl.h:1401.
    dump_compositor_frame_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1397.
    tracked_element_rects_from_client_:
        layerize_commit::viz_metadata::TrackedElementRects,
    // Source: cc/trees/layer_tree_host_impl.h:1393.
    is_handling_interaction_from_client_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1387.
    send_frame_token_to_embedder_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1379.
    previously_visible_scrollable_elements_: BTreeSet<ElementId>,
    // Source: cc/trees/layer_tree_host_impl.h:1375.
    pub new_local_surface_id_expected_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1371.
    last_draw_active_tree_begin_frame_args_: BeginFrameArgs,
    // Source: cc/trees/layer_tree_host_impl.h:1367.
    view_transition_content_rects_: HashMap<u32, HostViewTransitionElementResourceRects>,
    // Source: cc/trees/layer_tree_host_impl.h:1364.
    pub pending_invalidation_raster_inducing_scrolls_: BTreeSet<ElementId>,
    // Source: cc/trees/layer_tree_host_impl.h:1362.
    begin_frame_time_delta_: TimeDelta,
    // Source: cc/trees/layer_tree_host_impl.h:1359.
    frame_max_scroll_delta_: f32,
    // Source: cc/trees/layer_tree_host_impl.h:1355.
    top_controls_visible_height_: f32,
    // Source: cc/trees/layer_tree_host_impl.h:1353.
    screenshot_destination_: UnguessableToken,
    // Source: cc/trees/layer_tree_host_impl.h:1350.
    downsample_metrics_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1348.
    throttle_decider_: ThrottleDecider,
    // Source: cc/trees/layer_tree_host_impl.h:1344.
    contains_srgb_cache_: crate::runtime::host_owners::ColorSpaceCache,
    // Source: cc/trees/layer_tree_host_impl.h:1338.
    pub has_observed_first_scroll_delay_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1337.
    has_non_fling_input_since_last_frame_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1336.
    has_input_resetter_: Arc<crate::cc::base::delayed_unique_notifier::DelayedUniqueNotifier>,
    // Source: cc/trees/layer_tree_host_impl.h:1335.
    has_input_for_frame_interval_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1333.
    pub events_metrics_manager_: crate::runtime::host_owners::EventsMetricsManager,
    // Source: cc/trees/layer_tree_host_impl.h:1331.
    lag_tracking_manager_: crate::runtime::host_owners::AverageLagTrackingManager,
    // Source: cc/trees/layer_tree_host_impl.h:1329.
    pub paint_worklet_tracker_: AnimatedPaintWorkletTracker,
    #[cfg(debug_assertions)]
    // Source: cc/trees/layer_tree_host_impl.h:1322.
    doing_sync_draw_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1318.
    pub pending_tree_fully_painted_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1313.
    pub paint_worklet_painter_: Option<Box<crate::runtime::host_owners::PaintWorkletLayerPainter>>,
    // Source: cc/trees/layer_tree_host_impl.h:1309.
    pub frame_trackers_: crate::runtime::host_metrics::FrameSequenceTrackers,
    // Source: cc/trees/layer_tree_host_impl.h:1308.
    compositor_frame_reporting_controller_: Option<Box<crate::runtime::host_metrics::ReportingController>>,
    // Source: cc/trees/layer_tree_host_impl.h:1306.
    pub frame_sorter_: crate::runtime::host_owners::FrameSorter,
    // Source: cc/trees/layer_tree_host_impl.h:1302.
    presentation_time_callbacks_: PresentationTimeCallbackBuffer<
        crate::runtime::metadata::PresentationFeedback,
        crate::runtime::metadata::FrameTimingDetails,
        crate::runtime::host_owners::SequenceChecker,
    >,
    // Source: cc/trees/layer_tree_host_impl.h:1299.
    last_vertical_scroll_direction_: VerticalScrollDirection,
    // Source: cc/trees/layer_tree_host_impl.h:1294.
    current_local_surface_id_from_client_: compositor_values::surface_id::LocalSurfaceId,
    // Source: cc/trees/layer_tree_host_impl.h:1293.
    child_local_surface_id_allocator_: crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
    // Source: cc/trees/layer_tree_host_impl.h:1292.
    evicted_local_surface_id_: compositor_values::surface_id::LocalSurfaceId,
    // Source: cc/trees/layer_tree_host_impl.h:1291.
    target_local_surface_id_: compositor_values::surface_id::LocalSurfaceId,
    // Source: cc/trees/layer_tree_host_impl.h:1289.
    last_draw_render_frame_metadata_: Option<RenderFrameMetadata<crate::CompositorHostTypes>>,
    // Source: cc/trees/layer_tree_host_impl.h:1288.
    last_draw_referenced_surfaces_: BTreeSet<compositor_values::surface_id::SurfaceRange>,
    // Source: cc/trees/layer_tree_host_impl.h:1287.
    last_draw_local_surface_id_: compositor_values::surface_id::LocalSurfaceId,
    // Source: cc/trees/layer_tree_host_impl.h:1285.
    next_frame_token_from_client_: u32,
    // Source: cc/trees/layer_tree_host_impl.h:1284.
    next_frame_token_: crate::runtime::metadata::FrameTokenGenerator,
    // Source: cc/trees/layer_tree_host_impl.h:1282.
    render_frame_metadata_observer_: Option<Box<crate::runtime::host_owners::RenderFrameMetadataObserver>>,
    // Source: cc/trees/layer_tree_host_impl.h:1278.
    pub image_animation_controller_: Option<Box<ImageAnimationController>>,
    // Source: cc/trees/layer_tree_host_impl.h:1276.
    pub impl_thread_phase_: ImplThreadPhase,
    // Source: cc/trees/layer_tree_host_impl.h:1270.
    completed_image_decode_requests_: Vec<(i32, bool)>,
    // Source: cc/trees/layer_tree_host_impl.h:1265.
    may_throttle_if_undrawn_frames_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1263.
    prefers_reduced_motion_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1261.
    is_viewport_mobile_optimized_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1255.
    visual_device_viewport_size_: Size,
    // Source: cc/trees/layer_tree_host_impl.h:1253.
    viewport_: Option<Box<Viewport>>,
    // Source: cc/trees/layer_tree_host_impl.h:1251.
    consecutive_frame_with_damage_count_: i32,
    // Source: cc/trees/layer_tree_host_impl.h:1245.
    prioritize_new_content_due_to_checkerboarding_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1243.
    has_valid_layer_tree_frame_sink_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1239.
    is_likely_to_require_a_draw_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1238.
    requires_high_res_to_draw_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1236.
    latency_info_swap_promise_monitor_: BTreeSet<HostImplLatencyMonitorId>,
    // Source: cc/trees/layer_tree_host_impl.h:1233.
    id_: i32,
    // Source: cc/trees/layer_tree_host_impl.h:1232.
    task_graph_runner_: HostImplTaskGraphRunnerId,
    // Source: cc/trees/layer_tree_host_impl.h:1230.
    tree_activation_callback_: Option<compositor_values::task_runner::RepeatingClosure>,
    // Source: cc/trees/layer_tree_host_impl.h:1227.
    single_thread_synchronous_task_graph_runner_: Option<Box<std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>>>,
    // Source: cc/trees/layer_tree_host_impl.h:1225.
    pub micro_benchmark_controller_: MicroBenchmarkControllerImpl,
    // Source: cc/trees/layer_tree_host_impl.h:1224.
    rendering_stats_instrumentation_: HostImplRenderingStatsId,
    // Source: cc/trees/layer_tree_host_impl.h:1222.
    flashed_scrollbars_: HashSet<ElementId>,
    // Source: cc/trees/layer_tree_host_impl.h:1219.
    scrollbar_animation_controllers_: HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    // Source: cc/trees/layer_tree_host_impl.h:1212.
    dark_mode_filter_: Option<HostImplDarkModeFilterId>,
    // Source: cc/trees/layer_tree_host_impl.h:1211.
    video_frame_controllers_: BTreeSet<HostImplVideoFrameControllerId>,
    // Source: cc/trees/layer_tree_host_impl.h:1209.
    mutator_events_: Option<Box<crate::runtime::host_owners::MutatorEvents>>,
    // Source: cc/trees/layer_tree_host_impl.h:1208.
    pub mutator_host_: Box<crate::runtime::input::MutatorHost>,
    // Source: cc/trees/layer_tree_host_impl.h:1206.
    total_invalidated_area_: Option<CheckedU32>,
    // Source: cc/trees/layer_tree_host_impl.h:1205.
    root_layer_damage_rect_: Rect,
    // Source: cc/trees/layer_tree_host_impl.h:1204.
    viewport_damage_rect_: Rect,
    // Source: cc/trees/layer_tree_host_impl.h:1202.
    resourceless_software_draw_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1201.
    viewport_rect_for_tile_priority_: Rect,
    // Source: cc/trees/layer_tree_host_impl.h:1200.
    external_viewport_: Rect,
    // Source: cc/trees/layer_tree_host_impl.h:1199.
    external_transform_: layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
    // Source: cc/trees/layer_tree_host_impl.h:1191.
    max_memory_needed_bytes_: usize,
    // Source: cc/trees/layer_tree_host_impl.h:1187.
    debug_rect_history_: Option<Box<DebugRectHistory>>,
    // Source: cc/trees/layer_tree_host_impl.h:1186.
    memory_history_: Option<Box<MemoryHistory>>,
    // Source: cc/trees/layer_tree_host_impl.h:1184.
    page_scale_animation_: Option<Box<PageScaleAnimation>>,
    // Source: cc/trees/layer_tree_host_impl.h:1182.
    pub browser_controls_offset_manager_: Option<Box<BrowserControlsOffsetManager>>,
    // Source: cc/trees/layer_tree_host_impl.h:1179.
    pub tile_manager_: crate::cc::tiles::tile_manager::TileManager,
    // Source: cc/trees/layer_tree_host_impl.h:1177.
    cached_managed_memory_policy_: ManagedMemoryPolicy,
    // Source: cc/trees/layer_tree_host_impl.h:1176.
    visible_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1175.
    debug_state_: LayerTreeDebugState,
    // Source: cc/trees/layer_tree_host_impl.h:1173.
    pub tile_priorities_dirty_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1171.
    swap_promises_for_main_thread_scroll_update_: Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
    // Source: cc/trees/layer_tree_host_impl.h:1168.
    accumulated_scroll_deltas_by_element_id_: HashMap<ElementId, Vector2dF>,
    // Source: cc/trees/layer_tree_host_impl.h:1163.
    scroll_accumulated_this_frame_: Vector2dF,
    // Source: cc/trees/layer_tree_host_impl.h:1158.
    pub recycle_tree_: Option<Box<LayerTreeImpl>>,
    // Source: cc/trees/layer_tree_host_impl.h:1154.
    pub pending_tree_: Option<Box<LayerTreeImpl>>,
    // Source: cc/trees/layer_tree_host_impl.h:1150.
    pub active_tree_: Option<Box<LayerTreeImpl>>,
    // Source: cc/trees/layer_tree_host_impl.h:1147.
    pub global_tile_state_: crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    // Source: cc/trees/layer_tree_host_impl.h:1145.
    image_decode_cache_holder_: Option<Box<ImageDecodeCacheHolder<crate::runtime::host_owners::ImageDecodeFactory>>>,
    // Source: cc/trees/layer_tree_host_impl.h:1144.
    pending_raster_queries_: Option<Box<crate::runtime::host_owners::RasterQueryQueue>>,
    // Source: cc/trees/layer_tree_host_impl.h:1143.
    resource_pool_: Option<Box<crate::cc::resources::resource_pool::ResourcePool>>,
    // Source: cc/trees/layer_tree_host_impl.h:1142.
    raster_buffer_provider_: Option<Box<crate::runtime::host_owners::RasterBufferProvider>>,
    // Source: cc/trees/layer_tree_host_impl.h:1140.
    pub raster_caps_: RasterCapabilities,
    // Source: cc/trees/layer_tree_host_impl.h:1138.
    worker_context_visibility_: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    // Source: cc/trees/layer_tree_host_impl.h:1136.
    compositor_context_visibility_: Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    // Source: cc/trees/layer_tree_host_impl.h:1129.
    layer_context_: Option<Box<crate::runtime::host_owners::LayerContext>>,
    // Source: cc/trees/layer_tree_host_impl.h:1124.
    layer_tree_frame_sink_: Option<HostImplFrameSinkId>,
    // Source: cc/trees/layer_tree_host_impl.h:1118.
    ui_resource_changes_: UIResourceChangeMap<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    // Source: cc/trees/layer_tree_host_impl.h:1114.
    evicted_ui_resources_: BTreeSet<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    // Source: cc/trees/layer_tree_host_impl.h:1109.
    deleted_ui_resources_:
        HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    // Source: cc/trees/layer_tree_host_impl.h:1106.
    ui_resource_map_: HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    // Source: cc/trees/layer_tree_host_impl.h:1104.
    pub resource_provider_: Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
    // Source: cc/trees/layer_tree_host_impl.h:1102.
    is_synchronous_single_threaded_: bool,
    // Source: cc/trees/layer_tree_host_impl.h:1094.
    pub settings_: LayerTreeSettings,
    // Source: cc/trees/layer_tree_host_impl.h:1092.
    pub input_delegate_: Option<Box<crate::cc::input::input_handler::InputHandler>>,
    // Source: cc/trees/layer_tree_host_impl.h:952.
    current_begin_frame_tracker_: BeginFrameTracker,
    // Source: cc/trees/layer_tree_host_impl.h:950.
    pub task_runner_provider_: HostImplTaskRunnerProviderId,
    // Source: cc/trees/layer_tree_host_impl.h:949.
    scheduling_delegate_: HostImplSchedulingDelegateId,
    // Source: cc/trees/layer_tree_host_impl.h:948.
    pub delegate_: HostImplDelegateId,
    pub owner_id_: LayerTreeHostId,
}

use compositor_scheduler::trace_sink::SourceLocation;
use std::{cell::RefCell, rc::Rc};

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:585-628.
    // Stable owner/service IDs represent C++ non-owning pointers; the call
    // context supplies their live referents. Factories below only construct
    // objects owned by the external resource, task and metrics subsystems.
    pub fn new(
        owner: LayerTreeHostId,
        settings: &LayerTreeSettings,
        delegate: HostImplDelegateId,
        task_runner_provider: HostImplTaskRunnerProviderId,
        rendering_stats_instrumentation: HostImplRenderingStatsId,
        task_graph_runner: HostImplTaskGraphRunnerId,
        mutator_host: Box<crate::runtime::input::MutatorHost>,
        dark_mode_filter: Option<HostImplDarkModeFilterId>,
        id: i32,
        image_worker_task_runner: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
        scheduling_delegate: HostImplSchedulingDelegateId,
        context: &mut HostImplContext<'_>,
    ) -> Self {
        let is_synchronous_single_threaded = !context.services.HasImplThread(task_runner_provider)
            && !settings.single_thread_proxy_scheduler;
        let task_runner = if context.services.HasImplThread(task_runner_provider) {
            context.services.ImplThreadTaskRunner(task_runner_provider)
        } else {
            context.services.MainThreadTaskRunner(task_runner_provider)
        };
        let alive = Arc::new(());
        let weak = HostImplWeak {
            owner,
            alive: Arc::downgrade(&alive),
        };
        let mut result = Self {
            delegate_: delegate,
            scheduling_delegate_: scheduling_delegate,
            task_runner_provider_: task_runner_provider,
            current_begin_frame_tracker_: BeginFrameTracker::new(SourceLocation {
                function_name: "LayerTreeHostImpl".into(),
                file_name: "cc/trees/layer_tree_host_impl.cc".into(),
                line_number: 599,
            }),
            input_delegate_: None,
            settings_: settings.clone(),
            is_synchronous_single_threaded_: is_synchronous_single_threaded,
            resource_provider_: None,
            ui_resource_map_: Default::default(),
            deleted_ui_resources_: Default::default(),
            evicted_ui_resources_: Default::default(),
            ui_resource_changes_: Default::default(),
            layer_tree_frame_sink_: None,
            layer_context_: None,
            compositor_context_visibility_: None,
            worker_context_visibility_: None,
            raster_caps_: Default::default(),
            raster_buffer_provider_: None,
            resource_pool_: None,
            pending_raster_queries_: None,
            image_decode_cache_holder_: None,
            global_tile_state_: context.services.DefaultGlobalTileState(),
            active_tree_: None,
            pending_tree_: None,
            recycle_tree_: None,
            scroll_accumulated_this_frame_: Default::default(),
            accumulated_scroll_deltas_by_element_id_: Default::default(),
            swap_promises_for_main_thread_scroll_update_: Default::default(),
            tile_priorities_dirty_: false,
            debug_state_: Default::default(),
            visible_: false,
            cached_managed_memory_policy_: settings.memory_policy,
            tile_manager_: context.services.CreateTileManager(
                owner,
                task_runner,
                image_worker_task_runner,
                if is_synchronous_single_threaded {
                    usize::MAX
                } else {
                    settings.scheduled_raster_task_limit
                },
                !settings.single_thread_proxy_scheduler,
                settings.ToTileManagerSettings(),
            ),
            browser_controls_offset_manager_: None,
            page_scale_animation_: None,
            memory_history_: Some(MemoryHistory::Create()),
            debug_rect_history_: Some(DebugRectHistory::Create()),
            max_memory_needed_bytes_: 0,
            external_transform_: Default::default(),
            external_viewport_: Default::default(),
            viewport_rect_for_tile_priority_: Default::default(),
            resourceless_software_draw_: false,
            viewport_damage_rect_: Default::default(),
            root_layer_damage_rect_: Default::default(),
            total_invalidated_area_: Some(CheckedU32::FromValue(0)),
            mutator_host_: mutator_host,
            mutator_events_: None,
            video_frame_controllers_: Default::default(),
            dark_mode_filter_: dark_mode_filter,
            scrollbar_animation_controllers_: Default::default(),
            flashed_scrollbars_: Default::default(),
            rendering_stats_instrumentation_: rendering_stats_instrumentation,
            micro_benchmark_controller_: MicroBenchmarkControllerImpl::new(&owner),
            single_thread_synchronous_task_graph_runner_: None,
            tree_activation_callback_: None,
            task_graph_runner_: task_graph_runner,
            id_: id,
            latency_info_swap_promise_monitor_: Default::default(),
            requires_high_res_to_draw_: false,
            is_likely_to_require_a_draw_: false,
            has_valid_layer_tree_frame_sink_: false,
            prioritize_new_content_due_to_checkerboarding_: false,
            consecutive_frame_with_damage_count_: settings.damaged_frame_limit,
            viewport_: None,
            visual_device_viewport_size_: Default::default(),
            is_viewport_mobile_optimized_: false,
            prefers_reduced_motion_: false,
            may_throttle_if_undrawn_frames_: true,
            completed_image_decode_requests_: Default::default(),
            impl_thread_phase_: ImplThreadPhase::IDLE,
            image_animation_controller_: None,
            render_frame_metadata_observer_: None,
            next_frame_token_: Default::default(),
            next_frame_token_from_client_: 0,
            last_draw_local_surface_id_: Default::default(),
            last_draw_referenced_surfaces_: Default::default(),
            last_draw_render_frame_metadata_: None,
            target_local_surface_id_: Default::default(),
            evicted_local_surface_id_: Default::default(),
            child_local_surface_id_allocator_: context
                .services
                .CreateChildLocalSurfaceIdAllocator(),
            current_local_surface_id_from_client_: Default::default(),
            last_vertical_scroll_direction_: Default::default(),
            presentation_time_callbacks_: PresentationTimeCallbackBuffer::new(
                context.services.NewSequenceChecker(),
            ),
            frame_sorter_: context.services.CreateFrameSorter(),
            compositor_frame_reporting_controller_: None,
            frame_trackers_: context
                .services
                .CreateFrameTrackers(settings.single_thread_proxy_scheduler),
            paint_worklet_painter_: None,
            pending_tree_fully_painted_: false,
            #[cfg(debug_assertions)]
            doing_sync_draw_: false,
            paint_worklet_tracker_: Default::default(),
            lag_tracking_manager_: context.services.CreateAverageLagTrackingManager(),
            events_metrics_manager_: context.services.CreateEventsMetricsManager(),
            has_input_for_frame_interval_: false,
            has_input_resetter_:
                crate::cc::base::delayed_unique_notifier::DelayedUniqueNotifier::new(
                    context.services.ResolveSequencedTaskRunner(task_runner),
                    context.services.RouteHostRepeatingClosure(HostImplTask {
                        target: weak.clone(),
                        kind: HostImplTaskKind::ResetHasInputForFrameInterval,
                    }),
                    kHasInputResetDelay,
                ),
            has_non_fling_input_since_last_frame_: false,
            has_observed_first_scroll_delay_: false,
            contains_srgb_cache_: context
                .services
                .CreateColorSpaceCache(kContainsSrgbCacheSize),
            throttle_decider_: Default::default(),
            downsample_metrics_: true,
            screenshot_destination_: Default::default(),
            top_controls_visible_height_: 0.0,
            frame_max_scroll_delta_: 0.0,
            begin_frame_time_delta_: Default::default(),
            pending_invalidation_raster_inducing_scrolls_: Default::default(),
            view_transition_content_rects_: Default::default(),
            last_draw_active_tree_begin_frame_args_: Default::default(),
            new_local_surface_id_expected_: false,
            previously_visible_scrollable_elements_: Default::default(),
            send_frame_token_to_embedder_: false,
            is_handling_interaction_from_client_: false,
            tracked_element_rects_from_client_: Default::default(),
            dump_compositor_frame_: false,
            dump_compositor_frame_begin_: 0,
            dump_compositor_frame_end_: 0,
            unbounded_frame_sink_handler_: None,
            unbounded_frame_sink_id_: context.services.InvalidFrameSinkId(),
            unbounded_local_surface_id_: Default::default(),
            weak_factory_: alive,
            owner_id_: owner,
        };
        // Source: cc/trees/layer_tree_host_impl.cc:629-635.
        if !result.settings_.trees_in_viz_in_viz_process {
            let runner = result.GetTaskRunner(context);
            let image_animation_runner = context.services.CreateImageAnimationTaskRunner(runner);
            result.image_animation_controller_ = Some(Box::new(ImageAnimationController::new(
                compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationControllerId(owner.0),
                image_animation_runner,
                result.settings_.enable_image_animation_resync,
            )));
        }
        // Source: cc/trees/layer_tree_host_impl.cc:637-643.
        assert!(
            !(settings.scrollbar_flash_once_after_scroll_update
                && settings.scrollbar_flash_after_any_scroll_update),
            "Only one of scrollbar_flash_once_after_scroll_update or scrollbar_flash_after_any_scroll_update can be enabled"
        );
        // Source: cc/trees/layer_tree_host_impl.cc:645-666.
        if settings.trees_in_viz_in_viz_process {
            result.compositor_frame_reporting_controller_ = Some(
                context
                    .services
                    .CreateStubCompositorFrameReportingController(),
            );
            result.next_frame_token_from_client_ = 1;
        } else {
            let is_trees_in_viz_client = result
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures());
            result.compositor_frame_reporting_controller_ =
                Some(context.services.CreateCompositorFrameReportingController(
                    !settings.single_thread_proxy_scheduler,
                    id,
                    is_trees_in_viz_client,
                ));
            #[cfg(target_os = "android")]
            if context
                .services
                .ShouldScrollJankV4MetricReportAndroidAppJankStats()
            {
                // Source cc:665-666: create the native weak callback identity
                // before exclusively borrowing its reporting-controller sibling.
                let owner = result.AsWeakPtr();
                context.services.ReportingSetScrollJankOsReporter(
                    result
                        .compositor_frame_reporting_controller_
                        .as_mut()
                        .unwrap(),
                    owner,
                );
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:668-673.
        if context.services.SettingsFeatures().TreesInViz()
            || context.services.SettingsFeatures().TreeAnimationsInViz()
        {
            result.dump_compositor_frame_ = ShouldDumpCompositorFrame(
                context.services,
                &mut result.dump_compositor_frame_begin_,
                &mut result.dump_compositor_frame_end_,
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:675-682.
        let main_runner = context
            .services
            .MainThreadTaskRunner(result.task_runner_provider_);
        let impl_runner = result.GetTaskRunner(context);
        result.resource_provider_ = Some(context.services.CreateClientResourceProvider(
            main_runner,
            impl_runner,
            HostImplTask {
                target: result.AsWeakPtr(),
                kind: HostImplTaskKind::MaybeFlushPendingWork,
            },
        ));
        context
            .services
            .MutatorSetDelegate(&mut result.mutator_host_, Some(owner));
        result.mutator_events_ = Some(
            context
                .services
                .MutatorCreateEvents(&mut result.mutator_host_),
        );
        // Source: cc/trees/layer_tree_host_impl.cc:684-691.
        debug_assert!(context.services.IsImplThread(result.task_runner_provider_));
        DidVisibilityChange(context.services, owner.0, result.visible_);
        let (tree_id, property_owner) = context.services.AllocateLayerTreeIdentity();
        result.active_tree_ = Some(Box::new(LayerTreeImpl::new(
            tree_id,
            property_owner,
            owner,
            BeginFrameArgs::default(),
            Rc::new(RefCell::new(Default::default())),
            Rc::new(RefCell::new(Default::default())),
            Rc::new(RefCell::new(Default::default())),
        )));
        result
            .active_tree_
            .as_mut()
            .unwrap()
            .property_trees_mut()
            .set_is_active(true);
        // Source: cc/trees/layer_tree_host_impl.cc:693-704.
        result.viewport_ = Some(Viewport::Create(owner));
        context.services.TraceHostCreated(id);
        result.browser_controls_offset_manager_ =
            Some(BrowserControlsOffsetManager::CreateForHost(
                result
                    .active_tree_
                    .as_ref()
                    .unwrap()
                    .browser_controls_params(),
                context.services.BrowserControlsFeatureEnabled(
                    compositor_input::browser_controls::BrowserControlsFeature::ScrollSnapAnimation,
                ),
                settings.top_controls_show_threshold,
                settings.top_controls_hide_threshold,
                settings.trees_in_viz_in_viz_process,
            ));
        result.SetDebugState(&settings.initial_debug_state, context);
        // Source: cc/trees/layer_tree_host_impl.cc:705-719.
        let reporting = result
            .compositor_frame_reporting_controller_
            .as_mut()
            .unwrap();
        context
            .services
            .ReportingSetFrameSorter(reporting, &mut result.frame_sorter_);
        context
            .services
            .ReportingSetFrameSequenceTrackerCollection(reporting, &mut result.frame_trackers_);
        if settings.is_layer_tree_for_ui {
            context
                .services
                .ReportingSetEventLatencyTracker(reporting, Some(owner));
            #[cfg(feature = "chromeos")]
            context
                .services
                .TrackersUpdateSmoothMainThreadHistory(&mut result.frame_trackers_, 1);
        }
        // Source: cc/trees/layer_tree_host_impl.cc:721-726.
        context
            .services
            .TrackersSetCustomResultsAddedCallback(&mut result.frame_trackers_, weak);
        if result.settings_.is_layer_tree_for_ui {
            result.total_invalidated_area_ = Some(CheckedU32::FromValue(0));
        }
        result
    }

    // Source: cc/trees/layer_tree_host_impl.cc:728-774.
    // Explicit call context is the Rust representation of destructor access to
    // external non-owning pointers. Consuming self runs the complete destructor
    // body before automatic fields drop in the native reverse-member order.
    pub fn Destroy(mut self, context: &mut HostImplContext<'_>) {
        debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
        context.services.TraceHostDeleted(self.id_);
        debug_assert!(self.layer_tree_frame_sink_.is_none());
        debug_assert!(self.resource_pool_.is_none());
        debug_assert!(self.image_decode_cache_holder_.is_none());
        debug_assert!(self.single_thread_synchronous_task_graph_runner_.is_none());
        self.DetachInputDelegateAndRenderFrameObserver(context);
        // Source: cc/trees/layer_tree_host_impl.cc:740-749. Detached owned
        // layers execute their actual derived destructors before each tree's
        // swap promises are broken, in recycle/pending/active source order.
        for id in [
            self.recycle_tree_.as_ref().map(|tree| tree.id),
            self.pending_tree_.as_ref().map(|tree| tree.id),
            self.active_tree_.as_ref().map(|tree| tree.id),
        ]
        .into_iter()
        .flatten()
        {
            crate::cc::trees::layer_tree_host_impl::ShutdownCpuResidentTree(&mut self, id, context);
        }
        self.recycle_tree_ = None;
        self.pending_tree_ = None;
        self.active_tree_ = None;
        let mut release_client = UIResourceReleaseClient {
            owner: self.owner_id_,
            deleted: &mut self.deleted_ui_resources_,
        };
        context
            .services
            .ResourceProviderShutdownAndReleaseAllResources(
                self.resource_provider_.as_mut().unwrap(),
                &mut release_client,
            );
        context
            .services
            .MutatorClearMutators(&mut self.mutator_host_);
        context
            .services
            .MutatorSetDelegate(&mut self.mutator_host_, None);
        let reporting = self
            .compositor_frame_reporting_controller_
            .as_mut()
            .unwrap();
        context
            .services
            .ReportingSetEventLatencyTracker(reporting, None);
        context
            .services
            .ReportingClearFrameSequenceTrackerCollection(reporting);
        // Source: cc/trees/layer_tree_host_impl.h:1179; implicit member
        // destructor after cc:728-774. Rust requires its live services before
        // the canonical TileManager allocation itself can be dropped.
        crate::runtime::host_types::DestroyResidentTileManager(&mut self, context);
    }

    // Source: cc/trees/layer_tree_host_impl.h:797-802.
    pub fn GetTaskRunner(&self, context: &HostImplContext<'_>) -> HostImplTaskRunnerId {
        debug_assert_ne!(self.task_runner_provider_.0, 0);
        if context.services.HasImplThread(self.task_runner_provider_) {
            context
                .services
                .ImplThreadTaskRunner(self.task_runner_provider_)
        } else {
            context
                .services
                .MainThreadTaskRunner(self.task_runner_provider_)
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:776-786.
    pub fn GetInputHandler(&self) -> &crate::cc::input::input_handler::InputHandler {
        self.input_delegate_.as_deref().expect(
            "Requested InputHandler when one wasn't bound. Call BindToInputHandler to bind to one",
        )
    }
    pub fn GetInputHandlerMut(&mut self) -> &mut crate::cc::input::input_handler::InputHandler {
        self.input_delegate_.as_deref_mut().expect(
            "Requested InputHandler when one wasn't bound. Call BindToInputHandler to bind to one",
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6155-6157.
    pub fn CommitsToActiveTree(&self) -> bool {
        self.settings_.commit_to_active_tree
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6257-6259.
    pub fn AsWeakPtr(&self) -> HostImplWeak {
        HostImplWeak {
            owner: self.owner_id_,
            alive: Arc::downgrade(&self.weak_factory_),
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6296-6301.
    pub fn RunningOnRendererProcess(&self) -> bool {
        !self.settings_.single_thread_proxy_scheduler
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6303-6305.
    pub fn ResetHasInputForFrameInterval(&mut self) {
        self.has_input_for_frame_interval_ = false;
    }
}

impl layerize_commit::scroll_elasticity::LayerTreeHostImpl
    for LayerTreeHostImpl
{
    fn CommitsToActiveTree(&self) -> bool {
        LayerTreeHostImpl::CommitsToActiveTree(self)
    }
}
impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:1592-1594.
    pub fn SetViewportDamage(&mut self, damage: Rect, _context: &mut HostImplContext<'_>) {
        self.viewport_damage_rect_.Union(damage);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1596-1598.
    pub fn SetRootLayerDamageRect(&mut self, damage: Rect, _context: &mut HostImplContext<'_>) {
        self.root_layer_damage_rect_.Union(damage);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1809-1863.
    pub fn UpdateTileManagerMemoryPolicy(
        &mut self,
        policy: ManagedMemoryPolicy,
        context: &mut HostImplContext<'_>,
    ) {
        if self.resource_pool_.is_none() {
            return;
        }
        self.global_tile_state_.set_hard_memory_limit_in_bytes(0);
        self.global_tile_state_.set_soft_memory_limit_in_bytes(0);
        if self.visible_ && policy.bytes_limit_when_visible > 0 {
            self.global_tile_state_
                .set_hard_memory_limit_in_bytes(policy.bytes_limit_when_visible);
            let soft = (self.global_tile_state_.hard_memory_limit_in_bytes() as i64
                * self.settings_.max_memory_for_prepaint_percentage as i64)
                / 100;
            self.global_tile_state_
                .set_soft_memory_limit_in_bytes(soft as usize);
        }
        self.global_tile_state_.set_memory_limit_policy(
            ManagedMemoryPolicy::PriorityCutoffToTileMemoryLimitPolicy(if self.visible_ {
                policy.priority_cutoff_when_visible
            } else {
                compositor_resource::resource_types::PriorityCutoff::CUTOFF_ALLOW_NOTHING
            }),
        );
        self.global_tile_state_
            .set_num_resources_limit(policy.num_resources_limit);
        if self.global_tile_state_.hard_memory_limit_in_bytes() > 0 {
            self.SetContextVisibility(true, context);
            if let Some(holder) = self.image_decode_cache_holder_.as_mut() {
                holder.SetShouldAggressivelyFreeResources(false);
            }
        } else {
            let can_clear_decode_policy_tracking = false;
            crate::runtime::host_types::ClearResidentCheckerImages(
                &mut self.tile_manager_,
                can_clear_decode_policy_tracking,
                context,
            );
        }
        debug_assert!(self.resource_pool_.is_some());
        context.services.ResourcePoolSetResourceUsageLimits(
            self.resource_pool_.as_mut().unwrap(),
            self.global_tile_state_.soft_memory_limit_in_bytes(),
            self.global_tile_state_.num_resources_limit(),
        );
        self.DidModifyTilePriorities(false, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1865-1877.
    pub fn DidModifyTilePriorities(
        &mut self,
        pending_update_tiles: bool,
        context: &mut HostImplContext<'_>,
    ) {
        DidModifyTilePrioritiesForHost(
            &self.settings_,
            &mut self.tile_priorities_dirty_,
            &mut self.tile_manager_,
            self.delegate_,
            pending_update_tiles,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4292-4305.
    pub fn ActualManagedMemoryPolicy(
        &self,
        _context: &HostImplContext<'_>,
    ) -> ManagedMemoryPolicy {
        use compositor_resource::resource_types::PriorityCutoff;
        let mut actual = self.cached_managed_memory_policy_;
        if self.debug_state_.rasterize_only_visible_content {
            actual.priority_cutoff_when_visible = PriorityCutoff::CUTOFF_ALLOW_REQUIRED_ONLY;
        } else if self.raster_caps_.use_gpu_rasterization
            && actual.priority_cutoff_when_visible == PriorityCutoff::CUTOFF_ALLOW_EVERYTHING
        {
            actual.priority_cutoff_when_visible = PriorityCutoff::CUTOFF_ALLOW_NICE_TO_HAVE;
        }
        actual
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4836-4842.
    pub fn SetRenderFrameObserver(
        &mut self,
        observer: Option<Box<crate::runtime::host_owners::RenderFrameMetadataObserver>>,
        context: &mut HostImplContext<'_>,
    ) {
        self.render_frame_metadata_observer_ = observer;
        if let Some(observer) = self.render_frame_metadata_observer_.as_mut() {
            context
                .services
                .BindRenderFrameMetadataObserverToCurrentSequence(observer);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4988-4994.
    pub fn DetachInputDelegateAndRenderFrameObserver(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) {
        if let Some(input) = self.input_delegate_.as_mut() {
            input.WillShutdown();
        }
        self.input_delegate_ = None;
        self.SetRenderFrameObserver(None, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6159-6192.
    pub fn SetContextVisibility(&mut self, is_visible: bool, context: &mut HostImplContext<'_>) {
        SetContextVisibilityForLiveParts(
            self.layer_tree_frame_sink_,
            &mut self.compositor_context_visibility_,
            &mut self.worker_context_visibility_,
            is_visible,
            context.services,
        );
    }
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:5228-5237.
    pub fn SetFullViewportDamage(&mut self, _context: &mut HostImplContext<'_>) {
        SetFullViewportDamageForTree(
            self.active_tree_.as_ref().unwrap(),
            self.external_viewport_,
            &mut self.viewport_damage_rect_,
        );
    }
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:5592-5609.
    pub fn SetDebugState(
        &mut self,
        new_debug_state: &LayerTreeDebugState,
        context: &mut HostImplContext<'_>,
    ) {
        if self.debug_state_ == *new_debug_state {
            return;
        }
        self.debug_state_ = new_debug_state.clone();
        if self.settings_.trees_in_viz_in_viz_process {
            context.services.SetRecordRenderingStats(
                self.rendering_stats_instrumentation_,
                self.debug_state_.RecordRenderingStats(),
            );
        }
        let policy = self.ActualManagedMemoryPolicy(context);
        self.UpdateTileManagerMemoryPolicy(policy, context);
        self.SetFullViewportDamage(context);
    }
}

// HostImpl chunk I translation. Source: cc/trees/layer_tree_host_impl.cc:5610-5977.
// This file is temporary assembly input; final output remains the same-stem
// cc/trees/layer_tree_host_impl.rs module.

use compositor_resource::resource_types::SinglePlaneFormat;

// Source: cc/trees/layer_tree_host_impl.cc:578-583 (native defaulted moves).
// C++ scalar members retain their values after a move; only owning class fields
// become empty. mem::take(UIResourceData) would incorrectly zero the live source.
fn MoveUIResourceData(data: &mut UIResourceData) -> UIResourceData {
    UIResourceData {
        opaque: data.opaque,
        shared_mapping: std::mem::take(&mut data.shared_mapping),
        shared_image: data.shared_image.take(),
        resource_id_for_export: data.resource_id_for_export,
        size: data.size,
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:581-583.
// Defaulted move assignment acts member-by-member in declaration order and
// destroys replaced mapping/image owners at those assignments, not at map erase.
fn AssignMoveUIResourceData(
    to: &mut UIResourceData,
    from: &mut UIResourceData,
) {
    to.opaque = from.opaque;
    to.shared_mapping = std::mem::take(&mut from.shared_mapping);
    to.shared_image = from.shared_image.take();
    to.resource_id_for_export = from.resource_id_for_export;
    to.size = from.size;
}
// Source: cc/trees/layer_tree_host_impl.cc:5838-5842.
fn DeleteUIResourceBackingData(
    mut data: UIResourceData,
    sync_token: &crate::runtime::resources::RasterSyncToken,
) {
    data.shared_image
        .as_mut()
        .expect("source nonnull shared_image")
        .UpdateDestructionSyncToken(sync_token);
}
// Source: cc/trees/layer_tree_host_impl.cc:5844-5857.
// Both the public entry and synchronous resource-provider callback use this same
// algorithm over the resident deleted map. No copied host or deferred callback.
fn OnUIResourceReleasedInMap(
    deleted: &mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    sync_token: &crate::runtime::resources::RasterSyncToken,
    _lost: bool,
) {
    let Some(data) = deleted.get_mut(&uid) else {
        return;
    };
    DeleteUIResourceBackingData(MoveUIResourceData(data), sync_token);
    deleted.remove(&uid);
}
// Source dependency: base::BindOnce callback delivery at cc:5783-5785.
struct UIResourceReleaseClient<'a> {
    owner: LayerTreeHostId,
    deleted: &'a mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
}
impl HostUIResourceReleaseClient for UIResourceReleaseClient<'_> {
    fn OwnerId(&self) -> LayerTreeHostId {
        self.owner
    }
    fn OnUIResourceReleased(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        token: &crate::runtime::resources::RasterSyncToken,
        lost: bool,
    ) {
        OnUIResourceReleasedInMap(self.deleted, uid, token, lost);
    }
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:5611-5805.
    pub fn CreateUIResource(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        bitmap: &crate::runtime::host_resources::UIBitmap,
        context: &mut HostImplContext<'_>,
    ) {
        let HostImplRuntimeParts {
            mut core,
            active_tree_,
            ..
        } = self.BorrowRuntime();
        HostImplUIResourceState::new(&mut core, active_tree_.as_deref())
            .CreateUIResource(uid, bitmap, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5807-5836.
    pub fn DeleteUIResource(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        context: &mut HostImplContext<'_>,
    ) {
        let HostImplRuntimeParts {
            mut core,
            active_tree_,
            ..
        } = self.BorrowRuntime();
        HostImplUIResourceState::new(&mut core, active_tree_.as_deref())
            .DeleteUIResource(uid, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5838-5842.
    pub fn DeleteUIResourceBacking(&mut self, data: UIResourceData, token: &crate::runtime::resources::RasterSyncToken) {
        DeleteUIResourceBackingData(data, token);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5844-5857.
    pub fn OnUIResourceReleased(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        token: &crate::runtime::resources::RasterSyncToken,
        lost: bool,
    ) {
        OnUIResourceReleasedInMap(&mut self.deleted_ui_resources_, uid, token, lost);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5859-5882.
    pub fn ClearUIResources(&mut self, _context: &mut HostImplContext<'_>) {
        for (&uid, data) in &mut self.ui_resource_map_ {
            let mut client = UIResourceReleaseClient {
                owner: self.owner_id_,
                deleted: &mut self.deleted_ui_resources_,
            };
            self.resource_provider_
                .as_mut()
                .unwrap()
                .RemoveImportedResource(data.resource_id_for_export, &mut client);
            DeleteUIResourceBackingData(MoveUIResourceData(data), &crate::runtime::resources::RasterSyncToken::default());
            self.evicted_ui_resources_.insert(uid);
        }
        self.ui_resource_map_.clear();
        for data in self.deleted_ui_resources_.values_mut() {
            DeleteUIResourceBackingData(MoveUIResourceData(data), &crate::runtime::resources::RasterSyncToken::default());
        }
        self.deleted_ui_resources_.clear();
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5884-5896.
    pub fn EvictAllUIResources(&mut self, context: &mut HostImplContext<'_>) {
        if self.ui_resource_map_.is_empty() {
            return;
        }
        while !self.ui_resource_map_.is_empty() {
            let uid = *self.ui_resource_map_.keys().next().unwrap();
            self.DeleteUIResource(uid, context);
            self.evicted_ui_resources_.insert(uid);
        }
        self.SetNeedsCommit(context);
        let can_draw = self.CanDraw(context);
        context
            .services
            .OnCanDrawStateChanged(self.delegate_, can_draw);
        self.RenewTreePriority(context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5898-5905.
    pub fn ResourceIdForUIResource(
        &self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId {
        if let Some(data) = self.ui_resource_map_.get(&uid) {
            return data.resource_id_for_export;
        }
        crate::cc::trees::layer_tree_impl::services::ResourceId::default()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5907-5913.
    pub fn GetUIResourceSize(&self, uid: crate::cc::trees::layer_tree_impl::services::UIResourceId) -> Size {
        if let Some(data) = self.ui_resource_map_.get(&uid) {
            return data.size;
        }
        Size::default()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5915-5919.
    pub fn IsUIResourceOpaque(&self, uid: crate::cc::trees::layer_tree_impl::services::UIResourceId) -> bool {
        self.ui_resource_map_
            .get(&uid)
            .expect("CHECK UIResource exists")
            .opaque
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5921-5923.
    pub fn EvictedUIResourcesExist(&self) -> bool {
        !self.evicted_ui_resources_.is_empty()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5925-5934.
    pub fn MarkUIResourceNotEvicted(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        context: &mut HostImplContext<'_>,
    ) {
        let HostImplRuntimeParts {
            mut core,
            active_tree_,
            ..
        } = self.BorrowRuntime();
        HostImplUIResourceState::new(&mut core, active_tree_.as_deref())
            .MarkUIResourceNotEvicted(uid, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5936-5939.
    pub fn ScheduleMicroBenchmark(
        &mut self,
        benchmark: Box<dyn compositor_values::micro_benchmark_impl::MicroBenchmarkImpl>,
    ) {
        self.micro_benchmark_controller_.ScheduleRun(benchmark);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5941-5944.
    pub fn InsertLatencyInfoSwapPromiseMonitor(&mut self, monitor: HostImplLatencyMonitorId) {
        self.latency_info_swap_promise_monitor_.insert(monitor);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5946-5949.
    pub fn RemoveLatencyInfoSwapPromiseMonitor(&mut self, monitor: HostImplLatencyMonitorId) {
        self.latency_info_swap_promise_monitor_.remove(&monitor);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5951-5956.
    pub fn NotifyLatencyInfoSwapPromiseMonitors(&mut self, context: &mut HostImplContext<'_>) {
        let promises =
            NotifyLatencyMonitorsForHost(&self.latency_info_swap_promise_monitor_, context);
        self.QueuePinnedLatencyPromises(promises, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5958-5970.
    pub fn IsOwnerThread(&self, context: &mut HostImplContext<'_>) -> bool {
        let result;
        if context
            .services
            .OptionalImplThreadTaskRunner(self.task_runner_provider_)
            .is_some()
        {
            let runner = context
                .services
                .OptionalImplThreadTaskRunner(self.task_runner_provider_)
                .unwrap();
            result = context.services.RunsTasksInCurrentSequence(runner);
        } else {
            let runner = context
                .services
                .MainThreadTaskRunner(self.task_runner_provider_);
            result = context.services.RunsTasksInCurrentSequence(runner);
            debug_assert!(result);
        }
        result
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5973-5975.
    pub fn InProtectedSequence(&self) -> bool {
        false
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5977.
    pub fn WaitForProtectedSequenceCompletion(&self) {}
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:801-841.
    pub fn CanDraw(&self, context: &HostImplContext<'_>) -> bool {
        CanDrawForHost(
            &self.layer_tree_frame_sink_,
            &self.resourceless_software_draw_,
            self.active_tree_.as_deref(),
            &self.evicted_local_surface_id_,
            &self.external_viewport_,
            &self.evicted_ui_resources_,
            context.services,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3954-3958.
    // Rust represents the source default argument as a named forwarding entry.
    pub fn SetNeedsCommit(&mut self, context: &mut HostImplContext<'_>) {
        self.SetNeedsCommitWithReason((|| crate::runtime::input::BeginMainFrameReason::kOther)(), context);
    }
    pub fn SetNeedsCommitWithReason(
        &mut self,
        reason: crate::runtime::input::BeginMainFrameReason,
        context: &mut HostImplContext<'_>,
    ) {
        RequestCommitForHost(&self.settings_, self.delegate_, reason, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4832-4834.
    pub fn RenewTreePriority(&mut self, context: &mut HostImplContext<'_>) {
        context.services.DelegateRenewTreePriority(self.delegate_);
    }
}
impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.h:222-224.
    pub fn set_resourceless_software_draw_for_testing(&mut self, value: bool) {
        self.resourceless_software_draw_ = value;
    }
    // Source: cc/trees/layer_tree_host_impl.h:226-228.
    pub fn viewport_damage_rect_for_testing(&self) -> &Rect {
        &self.viewport_damage_rect_
    }
    // Source: cc/trees/layer_tree_host_impl.h:230-232.
    pub fn ResetViewportDamageRectForTesting(&mut self) {
        self.viewport_damage_rect_ = Rect::default();
    }
    // Source: cc/trees/layer_tree_host_impl.h:234-236.
    pub fn HasPendingRasterInvalidationScrollForTesting(&self, id: ElementId) -> bool {
        self.pending_invalidation_raster_inducing_scrolls_
            .contains(&id)
    }
    // Source: cc/trees/layer_tree_host_impl.h:238.
    pub fn WillSendBeginMainFrame(&mut self) {}
    // Source: cc/trees/layer_tree_host_impl.h:320.
    pub fn frame_trackers(&mut self) -> &mut crate::runtime::host_metrics::FrameSequenceTrackers {
        &mut self.frame_trackers_
    }
    // Source: cc/trees/layer_tree_host_impl.h:331-333.
    pub fn set_viewport_mobile_optimized(&mut self, optimized: bool) {
        self.is_viewport_mobile_optimized_ = optimized;
    }
    // Source: cc/trees/layer_tree_host_impl.h:335-337.
    pub fn viewport_mobile_optimized(&self) -> bool {
        self.is_viewport_mobile_optimized_
    }
    // Source: cc/trees/layer_tree_host_impl.h:342-344.
    pub fn may_throttle_if_undrawn_frames(&self) -> bool {
        self.may_throttle_if_undrawn_frames_
    }
    // Source: cc/trees/layer_tree_host_impl.h:346-348.
    pub fn SetScreenshotDestinationToken(&mut self, token: UnguessableToken) {
        self.screenshot_destination_ = token;
    }
    // Source: cc/trees/layer_tree_host_impl.h:349-353.
    pub fn TakeScreenshotDestinationToken(&mut self) -> UnguessableToken {
        let destination = self.screenshot_destination_;
        self.screenshot_destination_ = UnguessableToken::default();
        destination
    }
    // Source: cc/trees/layer_tree_host_impl.h:439.
    pub fn settings(&self) -> &LayerTreeSettings {
        &self.settings_
    }
    // Source: cc/trees/layer_tree_host_impl.h:479-481.
    pub fn PrioritizeNewContentDueToCheckerboarding(&self) -> bool {
        self.prioritize_new_content_due_to_checkerboarding_
    }
    // Source: cc/trees/layer_tree_host_impl.h:565.
    pub fn id(&self) -> i32 {
        self.id_
    }
    // Source: cc/trees/layer_tree_host_impl.h:567-569.
    pub fn layer_tree_frame_sink(&self) -> Option<HostImplFrameSinkId> {
        self.layer_tree_frame_sink_
    }
    // Source: cc/trees/layer_tree_host_impl.h:570.
    pub fn max_texture_size(&self) -> i32 {
        self.raster_caps().max_texture_size
    }
    // Source: cc/trees/layer_tree_host_impl.h:576.
    pub fn tile_manager(&mut self) -> &mut crate::cc::tiles::tile_manager::TileManager {
        &mut self.tile_manager_
    }
    // Source: cc/trees/layer_tree_host_impl.h:578.
    pub fn raster_caps(&self) -> &RasterCapabilities {
        &self.raster_caps_
    }
    // Source: cc/trees/layer_tree_host_impl.h:579-581.
    pub fn use_gpu_rasterization(&self) -> bool {
        self.raster_caps().use_gpu_rasterization
    }
    // Source: cc/trees/layer_tree_host_impl.h:583.
    pub fn resource_pool(&mut self) -> Option<&mut crate::cc::resources::resource_pool::ResourcePool> {
        self.resource_pool_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:584-586.
    pub fn image_animation_controller(&mut self) -> Option<&mut ImageAnimationController> {
        self.image_animation_controller_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:593-596.
    pub fn set_tracked_element_rects_from_client(
        &mut self,
        rects: layerize_commit::viz_metadata::TrackedElementRects,
    ) {
        self.tracked_element_rects_from_client_ = rects;
    }
    // Source: cc/trees/layer_tree_host_impl.h:598-600.
    pub fn tracked_element_rects_from_client(
        &self,
    ) -> &layerize_commit::viz_metadata::TrackedElementRects
    {
        &self.tracked_element_rects_from_client_
    }
    // Source: cc/trees/layer_tree_host_impl.h:636-638.
    pub fn last_draw_local_surface_id(&self) -> &compositor_values::surface_id::LocalSurfaceId {
        &self.last_draw_local_surface_id_
    }
    // Source: cc/trees/layer_tree_host_impl.h:640-645.
    pub fn GetCurrentLocalSurfaceId<'a>(
        &'a self,
        context: &HostImplContext<'_>,
    ) -> &'a compositor_values::surface_id::LocalSurfaceId {
        if self.settings().trees_in_viz_in_viz_process {
            return &self.current_local_surface_id_from_client_;
        }
        context
            .services
            .ChildLocalSurfaceIdAllocatorCurrent(&self.child_local_surface_id_allocator_)
    }
    // Source: cc/trees/layer_tree_host_impl.h:646-648.
    pub fn target_local_surface_id(&self) -> &compositor_values::surface_id::LocalSurfaceId {
        &self.target_local_surface_id_
    }
    // Source: cc/trees/layer_tree_host_impl.h:650-655.
    // Mutable/const overloads borrow the same unique owner allocation.
    pub fn active_tree(&self) -> Option<&LayerTreeImpl> {
        self.active_tree_.as_deref()
    }
    pub fn active_tree_mut(&mut self) -> Option<&mut LayerTreeImpl> {
        self.active_tree_.as_deref_mut()
    }
    pub fn pending_tree(&self) -> Option<&LayerTreeImpl> {
        self.pending_tree_.as_deref()
    }
    pub fn pending_tree_mut(&mut self) -> Option<&mut LayerTreeImpl> {
        self.pending_tree_.as_deref_mut()
    }
    pub fn recycle_tree(&self) -> Option<&LayerTreeImpl> {
        self.recycle_tree_.as_deref()
    }
    pub fn recycle_tree_mut(&mut self) -> Option<&mut LayerTreeImpl> {
        self.recycle_tree_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:657-659.
    pub fn sync_tree(&mut self) -> Option<&mut LayerTreeImpl> {
        if self.CommitsToActiveTree() {
            self.active_tree_.as_deref_mut()
        } else {
            self.pending_tree_.as_deref_mut()
        }
    }
    // Source: cc/trees/layer_tree_host_impl.h:683-685.
    pub fn set_force_smooth_wheel_scrolling_for_testing(&mut self, enabled: bool) {
        self.GetInputHandlerMut()
            .set_force_smooth_wheel_scrolling_for_testing(enabled);
    }
    // Source: cc/trees/layer_tree_host_impl.h:688.
    pub fn visible(&self) -> bool {
        self.visible_
    }
    // Source: cc/trees/layer_tree_host_impl.h:699-700.
    pub fn frame_sorter(&mut self) -> &mut crate::runtime::host_owners::FrameSorter {
        &mut self.frame_sorter_
    }
    pub fn memory_history(&mut self) -> Option<&mut MemoryHistory> {
        self.memory_history_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:701.
    pub fn debug_rect_history(&mut self) -> Option<&mut DebugRectHistory> {
        self.debug_rect_history_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:702-704.
    pub fn resource_provider(&mut self) -> Option<&mut crate::runtime::host_owners::ClientResourceProvider> {
        self.resource_provider_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:705-707.
    pub fn browser_controls_manager(&mut self) -> Option<&mut BrowserControlsOffsetManager> {
        self.browser_controls_offset_manager_.as_deref_mut()
    }
    // Source: cc/trees/layer_tree_host_impl.h:708-710.
    pub fn global_tile_state(&self) -> &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        &self.global_tile_state_
    }
    // Source: cc/trees/layer_tree_host_impl.h:712-714.
    pub fn task_runner_provider(&self) -> HostImplTaskRunnerProviderId {
        self.task_runner_provider_
    }
    // Source: cc/trees/layer_tree_host_impl.h:716.
    pub fn mutator_host(&mut self) -> &mut crate::runtime::input::MutatorHost {
        &mut self.mutator_host_
    }
    // Source: cc/trees/layer_tree_host_impl.h:719.
    pub fn debug_state(&self) -> &LayerTreeDebugState {
        &self.debug_state_
    }
    // Source: cc/trees/layer_tree_host_impl.h:738.
    pub fn page_scale_animation_active(&self) -> bool {
        self.page_scale_animation_.is_some()
    }
    // Source: cc/trees/layer_tree_host_impl.h:764.
    pub fn external_viewport(&self) -> &Rect {
        &self.external_viewport_
    }
    // Source: cc/trees/layer_tree_host_impl.h:768-770.
    pub fn viewport_rect_for_tile_priority(&self) -> &Rect {
        &self.viewport_rect_for_tile_priority_
    }
    // Source: cc/trees/layer_tree_host_impl.h:783-785.
    pub fn SetRequiresHighResToDraw(&mut self) {
        self.requires_high_res_to_draw_ = true;
    }
    pub fn ResetRequiresHighResToDraw(&mut self) {
        self.requires_high_res_to_draw_ = false;
    }
    pub fn RequiresHighResToDraw(&self) -> bool {
        self.requires_high_res_to_draw_
    }
    // Source: cc/trees/layer_tree_host_impl.h:795.
    pub fn prepare_tiles_needed(&self) -> bool {
        self.tile_priorities_dirty_
    }
    // Source: cc/trees/layer_tree_host_impl.h:817-819.
    pub fn GetPaintWorkletLayerPainterForTesting(&self) -> Option<&crate::runtime::host_owners::PaintWorkletLayerPainter> {
        self.paint_worklet_painter_.as_deref()
    }
    // Source: cc/trees/layer_tree_host_impl.h:837-839.
    pub fn FrameSequenceTrackerActiveTypes(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) -> compositor_tree::commit_types::ActiveFrameSequenceTrackers {
        context
            .services
            .FrameSequenceTrackerActiveTypes(&mut self.frame_trackers_)
    }
    // Source: cc/trees/layer_tree_host_impl.h:841.
    pub fn RenewTreePriorityForTesting(&mut self, context: &mut HostImplContext<'_>) {
        self.RenewTreePriority(context);
    }
    // Source: cc/trees/layer_tree_host_impl.h:854-857.
    pub fn compositor_frame_reporting_controller(
        &self,
    ) -> Option<&crate::runtime::host_metrics::ReportingController> {
        self.compositor_frame_reporting_controller_.as_deref()
    }
    // Source: cc/trees/layer_tree_host_impl.h:859-861.
    pub fn set_pending_tree_fully_painted_for_testing(&mut self, painted: bool) {
        self.pending_tree_fully_painted_ = painted;
    }
    // Source: cc/trees/layer_tree_host_impl.h:862-864.
    pub fn paint_worklet_tracker(&mut self) -> &mut AnimatedPaintWorkletTracker {
        &mut self.paint_worklet_tracker_
    }
    // Source: cc/trees/layer_tree_host_impl.h:866.
    pub fn can_use_msaa(&self) -> bool {
        self.raster_caps().can_use_msaa
    }
    // Source: cc/trees/layer_tree_host_impl.h:868.
    pub fn viewport(&mut self) -> &mut Viewport {
        self.viewport_
            .as_deref_mut()
            .expect("source nonnull viewport")
    }
    // Source: cc/trees/layer_tree_host_impl.h:870.
    pub fn frame_sorter_for_testing(&mut self) -> &mut crate::runtime::host_owners::FrameSorter {
        &mut self.frame_sorter_
    }
    // Source: cc/trees/layer_tree_host_impl.h:872-874.
    pub fn TakeSavedEventsMetricsForTesting(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) -> Vec<crate::runtime::input::EventMetrics> {
        context
            .services
            .TakeSavedEventsMetrics(&mut self.events_metrics_manager_)
    }
    // Source: cc/trees/layer_tree_host_impl.h:879-881.
    pub fn GetRasterQueryQueueForTesting(&self) -> Option<&crate::runtime::host_owners::RasterQueryQueue> {
        self.pending_raster_queries_.as_deref()
    }
    // Source: cc/trees/layer_tree_host_impl.h:883-885.
    pub fn GetFrameSinksToThrottleForTesting(
        &self,
    ) -> BTreeSet<crate::runtime::types::FrameSinkId> {
        self.throttle_decider_.ids().clone()
    }
    // Source: cc/trees/layer_tree_host_impl.h:893-895.
    pub fn SetDownsampleMetricsForTesting(&mut self, value: bool) {
        self.downsample_metrics_ = value;
    }
    // Source: cc/trees/layer_tree_host_impl.h:896-899.
    pub fn delegate_for_testing(&self) -> HostImplDelegateId {
        self.delegate_
    }
    // Source: cc/trees/layer_tree_host_impl.h:914-916.
    pub fn send_frame_token_to_embedder(&self) -> bool {
        self.send_frame_token_to_embedder_
    }
    // Source: cc/trees/layer_tree_host_impl.h:941-943.
    pub fn is_likely_to_require_a_draw(&self) -> bool {
        self.is_likely_to_require_a_draw_
    }
}
impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:419-422.
    pub fn GetTracingTrack(tree: Option<&LayerTreeImpl>) -> HostImplNamedTrack {
        HostImplNamedTrack {
            name: "cc::PendingTree",
            tree: tree.map(|t| t.id),
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:472-482.
    pub fn DidUpdateScrollAnimationCurve(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidUpdateScrollAnimationCurve(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:484-487.
    pub fn DidStartPinchZoom(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidStartPinchZoom(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:489-496.
    pub fn DidEndPinchZoom(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidEndPinchZoom(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:498-501.
    pub fn DidUpdatePinchZoom(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidUpdatePinchZoom(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:503-508.
    pub fn DidStartScroll(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidStartScroll(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:510-528.
    pub fn DidEndScroll(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidEndScroll(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:543-546.
    pub fn SetDeferBeginMainFrame(&self, defer: bool, context: &mut HostImplContext<'_>) {
        context
            .services
            .DelegateSetDeferBeginMainFrameFromImpl(self.delegate_, defer);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:558-560.
    pub fn HasScrollLinkedAnimation(
        &self,
        for_scroller: ElementId,
        context: &HostImplContext<'_>,
    ) -> bool {
        context
            .services
            .MutatorHasScrollLinkedAnimation(&self.mutator_host_, for_scroller)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:562-564.
    pub fn IsInHighLatencyMode(&self) -> bool {
        self.impl_thread_phase_ == ImplThreadPhase::IDLE
    }
    // Source: cc/trees/layer_tree_host_impl.cc:566-568.
    pub fn GetSettings(&self) -> &LayerTreeSettings {
        self.settings()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:788-799.
    pub fn GatherAnimatedImageDriverState(&self) -> compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap {
        GatherAnimatedImageDriverStateForTrees(
            self.active_tree_.as_deref().unwrap(),
            self.pending_tree_.as_deref(),
            self.recycle_tree_.as_deref(),
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:959-961.
    pub fn DidScrollForMetrics(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidScrollForMetrics(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:963-967.
    pub fn NotifyInputEvent(&mut self, is_fling: bool) {
        NotifyInputEventForHost(
            &mut self.has_input_for_frame_interval_,
            &self.has_input_resetter_,
            &mut self.has_non_fling_input_since_last_frame_,
            is_fling,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:969-973.
    pub fn QueueSwapPromiseForMainThreadScrollUpdate(&mut self, promise: Box<layerize_commit::swap_promise::SwapPromise>) {
        self.swap_promises_for_main_thread_scroll_update_
            .push(promise);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:975-985.
    pub fn GetDrawMode(&self, context: &HostImplContext<'_>) -> HostDrawMode {
        if self.resourceless_software_draw_ {
            HostDrawMode::DRAW_MODE_RESOURCELESS_SOFTWARE
        } else if context
            .services
            .FrameSinkContextProvider(
                self.layer_tree_frame_sink_
                    .expect("source nonnull frame sink"),
            )
            .is_some()
            || (self.settings_.trees_in_viz_in_viz_process
                && self.settings_.display_tree_draw_mode_is_gpu)
        {
            HostDrawMode::DRAW_MODE_HARDWARE
        } else {
            HostDrawMode::DRAW_MODE_SOFTWARE
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4268-4272.
    pub fn SetNeedsOneBeginImplFrame(&mut self, context: &mut HostImplContext<'_>) {
        let promises = RequestBeginImplFrameForHost(
            self.delegate_,
            &self.latency_info_swap_promise_monitor_,
            &mut self.events_metrics_manager_,
            context,
        );
        self.QueuePinnedLatencyPromises(promises, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4274-4290.
    pub fn SetNeedsRedraw(
        &mut self,
        animation_only: bool,
        skip_if_inside_draw: bool,
        context: &mut HostImplContext<'_>,
    ) {
        let promises = RequestRedrawForHost(
            &self.settings_,
            self.delegate_,
            &self.latency_info_swap_promise_monitor_,
            &mut self.events_metrics_manager_,
            animation_only,
            skip_if_inside_draw,
            context,
        );
        self.QueuePinnedLatencyPromises(promises, context);
    }

    fn QueuePinnedLatencyPromises(
        &mut self,
        promises: Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
        context: &mut HostImplContext<'_>,
    ) {
        if promises.is_empty() {
            return;
        }
        self.WithActiveTree(context, |tree, tree_context| {
            for promise in promises {
                tree.QueuePinnedSwapPromise(promise, tree_context);
            }
        });
    }
}

use layerize_commit::geometry::Point;
use crate::cc::trees::layer_tree_impl::services::ScrollbarSet;
use compositor_scheduler::TimeTicks;
use crate::cc::trees::{compositor_commit_data::CompositorCommitData, frame_data::FrameData};
impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:5182-5226.
    pub fn ProcessCompositorDeltas(
        &mut self,
        main_thread_mutator_host: Option<&crate::runtime::input::MutatorHost>,
        context: &mut HostImplContext<'_>,
    ) -> Box<CompositorCommitData> {
        let next_bmf = main_thread_mutator_host.is_some();
        self.ProcessCompositorDeltasInternal(main_thread_mutator_host, next_bmf, context)
    }

    /// ProxyImpl derives `next_bmf` from whether `data_for_commit_` already
    /// owns the previous main-thread mutator host. The native Engine retains
    /// that pipeline state separately, so its boundary passes the same source
    /// decision without fabricating a second mutator-host owner.
    pub fn ProcessCompositorDeltasForPipeline(
        &mut self,
        next_bmf: bool,
        context: &mut HostImplContext<'_>,
    ) -> Box<CompositorCommitData> {
        self.ProcessCompositorDeltasInternal(None, next_bmf, context)
    }

    fn ProcessCompositorDeltasInternal(
        &mut self,
        main_thread_mutator_host: Option<&crate::runtime::input::MutatorHost>,
        next_bmf: bool,
        context: &mut HostImplContext<'_>,
    ) -> Box<CompositorCommitData> {
        let mut commit_data = Box::new(CompositorCommitData::default());
        self.WithInputHandler(context, |input, host| {
            if let Some(input) = input {
                input.ProcessCommitDeltas(
                    host,
                    &mut commit_data,
                    main_thread_mutator_host,
                    next_bmf,
                );
            }
        });
        self.CollectScrollbarUpdatesForCommit(&mut commit_data);
        if let Some(controller) = self.image_animation_controller_.as_mut() {
            commit_data.advanced_image_animation_clients =
                controller.TakeAdvancedAnimationClients();
            commit_data.animated_image_frame_index_map = Some(controller.GatherFrameIndexes());
        }
        commit_data.page_scale_delta = self
            .active_tree_
            .as_mut()
            .unwrap()
            .page_scale_factor_mut()
            .PullDeltaForMainThread(next_bmf);
        // Source forwarding: LayerTreeImpl::PinchGestureActive immediately
        // queries this owner, so no current-tree alias is required.
        commit_data.is_pinch_gesture_active = self.IsPinchGestureActive();
        commit_data.is_scroll_active = self.WithInputHandler(context, |input, host| {
            input.is_some_and(|input| input.IsCurrentlyScrolling(host))
        });
        // Source pointer-to-bool conversion passes whether next BMF is supplied.
        commit_data.top_controls_delta = self
            .active_tree_
            .as_mut()
            .unwrap()
            .top_controls_shown_ratio_mut()
            .PullDeltaForMainThread(next_bmf);
        commit_data.bottom_controls_delta = self
            .active_tree_
            .as_mut()
            .unwrap()
            .bottom_controls_shown_ratio_mut()
            .PullDeltaForMainThread(next_bmf);
        // Source swap transfers the unique owners; erasure only changes vtable.
        commit_data.swap_promises =
            std::mem::take(&mut self.swap_promises_for_main_thread_scroll_update_)
                .into_iter()
                .map(|promise| promise as Box<dyn compositor_tree::commit_types::SwapPromise>)
                .collect();
        commit_data.ongoing_scroll_animation = context
            .services
            .MutatorHasImplOnlyScrollAnimatingElement(&self.mutator_host_);
        commit_data.is_auto_scrolling = context
            .services
            .MutatorHasImplOnlyAutoScrollAnimatingElement(&self.mutator_host_);
        if let Some(manager) = self.browser_controls_offset_manager_.as_ref() {
            commit_data.browser_controls_constraint = manager
                .PullConstraintForMainThread(&mut commit_data.browser_controls_constraint_changed);
        }
        commit_data
    }

    // Integrated by ctor owner: Source: cc/trees/layer_tree_host_impl.cc:5228-5237.
    // Source: cc/trees/layer_tree_host_impl.cc:5239-5266.
    pub fn AnimatePageScale(
        &mut self,
        monotonic_time: TimeTicks,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        if self.page_scale_animation_.is_none() {
            return false;
        }
        let scroll_total = self.active_tree_.as_ref().unwrap().TotalScrollOffset();
        let animation = self.page_scale_animation_.as_mut().unwrap();
        if !animation.IsAnimationStarted() {
            animation.StartAnimation(monotonic_time);
        }
        let scale = animation.PageScaleFactorAtTime(monotonic_time);
        self.WithActiveTree(context, |tree, c| tree.SetPageScaleOnActiveTree(scale, c));
        let next_scroll = self
            .page_scale_animation_
            .as_ref()
            .unwrap()
            .ScrollOffsetAtTime(monotonic_time);
        self.WithViewport(context, |viewport, c| {
            viewport.ScrollByInnerFirst(next_scroll - scroll_total, c)
        });
        if self
            .page_scale_animation_
            .as_ref()
            .unwrap()
            .IsAnimationCompleteAtTime(monotonic_time)
        {
            self.page_scale_animation_ = None;
            self.SetNeedsCommit(context);
            self.RenewTreePriority(context);
            context
                .services
                .DidCompletePageScaleAnimationOnImplThread(self.delegate_);
        } else {
            self.SetNeedsOneBeginImplFrame(context);
        }
        true
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5268-5305.
    pub fn AnimateBrowserControls(
        &mut self,
        time: TimeTicks,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        if !self
            .browser_controls_offset_manager_
            .as_ref()
            .unwrap()
            .HasAnimation()
        {
            return false;
        }
        let scroll_delta =
            self.WithBrowserControls(context, |manager, client| manager.Animate(client, time));
        if self
            .browser_controls_offset_manager_
            .as_ref()
            .unwrap()
            .HasAnimation()
        {
            self.SetNeedsOneBeginImplFrame(context);
        }
        if self.active_tree_.as_ref().unwrap().TotalScrollOffset().y() == 0.0
            || self.OnlyExpandTopControlsAtPageTop()
        {
            return false;
        }
        if scroll_delta.IsZero() {
            return false;
        }
        self.WithViewport(context, |viewport, c| {
            viewport.ScrollBy(scroll_delta, Point::default(), false, false, true, false, c);
        });
        self.WithViewport(context, |viewport, c| viewport.SnapIfNeeded(c));
        self.SetNeedsCommit(context);
        self.RenewTreePriority(context);
        true
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5307-5313.
    pub fn AnimateScrollbars(
        &mut self,
        monotonic_time: TimeTicks,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        self.WithScrollbarAnimationControllers(context, |controllers, client| {
            let mut animated = false;
            for controller in controllers.values_mut() {
                animated |= controller.as_mut().unwrap().Animate(client, monotonic_time);
            }
            animated
        })
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5315-5359.
    pub fn AnimateLayers(
        &mut self,
        monotonic_time: TimeTicks,
        is_active_tree: bool,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        let tick_result = self.WithLiveAnimation(context, |animation, owner, events, target| {
            animation.MutatorTickAnimations(owner, monotonic_time, is_active_tree, events, target)
        });
        use HostAnimationSequence::*;
        if tick_result.needs_next_frame {
            self.SetNeedsOneBeginImplFrame(context);
            context
                .services
                .TrackersStartSequence(&mut self.frame_trackers_, kCompositorAnimation);
            if context
                .services
                .MutatorHasInvalidationAnimation(&self.mutator_host_)
            {
                context
                    .services
                    .TrackersStartSequence(&mut self.frame_trackers_, kCompositorRasterAnimation);
            } else {
                context
                    .services
                    .TrackersStopSequence(&mut self.frame_trackers_, kCompositorRasterAnimation);
            }
            if context
                .services
                .MutatorHasPropertyAnimation(&self.mutator_host_)
            {
                context
                    .services
                    .TrackersStartSequence(&mut self.frame_trackers_, kCompositorAnimation);
            } else {
                context
                    .services
                    .TrackersStopSequence(&mut self.frame_trackers_, kCompositorAnimation);
            }
        } else {
            context
                .services
                .TrackersStopSequence(&mut self.frame_trackers_, kCompositorAnimation);
            context
                .services
                .TrackersStopSequence(&mut self.frame_trackers_, kCompositorRasterAnimation);
            context
                .services
                .TrackersStopSequence(&mut self.frame_trackers_, kCompositorAnimation);
        }
        if tick_result.needs_next_frame
            && context
                .services
                .MutatorHasViewTransition(&self.mutator_host_)
        {
            context
                .services
                .TrackersStartSequence(&mut self.frame_trackers_, kSETCompositorAnimation);
        } else {
            context
                .services
                .TrackersStopSequence(&mut self.frame_trackers_, kSETCompositorAnimation);
        }
        tick_result.animated
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5361-5371.
    pub fn UpdateAnimationState(
        &mut self,
        start_ready_animations: bool,
        context: &mut HostImplContext<'_>,
    ) {
        let has_active_animations =
            self.WithLiveAnimation(context, |animation, owner, events, target| {
                animation.MutatorUpdateAnimationState(owner, start_ready_animations, events, target)
            });
        if has_active_animations {
            self.SetNeedsOneBeginImplFrame(context);
        }
        if !context
            .services
            .MutatorEventsIsEmpty(self.mutator_events_.as_deref().unwrap())
        {
            self.SetNeedsCommit(context);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5373-5387.
    pub fn ActivateAnimations(&mut self, context: &mut HostImplContext<'_>) {
        let activated = self.WithLiveAnimation(context, |animation, owner, events, target| {
            animation.MutatorActivateAnimations(owner, events, target)
        });
        if activated {
            self.active_tree_
                .as_mut()
                .unwrap()
                .set_needs_update_draw_properties();
            self.SetNeedsOneBeginImplFrame(context);
        }
        if !context
            .services
            .MutatorEventsIsEmpty(self.mutator_events_.as_deref().unwrap())
        {
            self.SetNeedsCommit(context);
        }
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5389-5408.
    pub fn RegisterScrollbarAnimationController(
        &mut self,
        scroll_element_id: ElementId,
        scrollbar_opacity: f32,
        context: &mut HostImplContext<'_>,
    ) {
        RegisterScrollbarControllerForHost(
            &self.settings_,
            self.active_tree_.as_deref_mut().unwrap(),
            &mut self.scrollbar_animation_controllers_,
            &self.flashed_scrollbars_,
            &self.previously_visible_scrollable_elements_,
            self.delegate_,
            &mut self.events_metrics_manager_,
            &self.latency_info_swap_promise_monitor_,
            scroll_element_id,
            scrollbar_opacity,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5410-5416.
    pub fn DidRegisterScrollbarLayer(
        &mut self,
        scroll_element_id: ElementId,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
        context: &mut HostImplContext<'_>,
    ) {
        let owner = self.AsWeakPtr();
        NotifyRegisteredScrollbarForHost(
            self.input_delegate_.as_deref_mut(),
            self.mutator_host_.as_mut(),
            owner,
            scroll_element_id,
            orientation,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5418-5431.
    pub fn DidUnregisterScrollbarLayer(
        &mut self,
        scroll_element_id: ElementId,
        orientation: crate::cc::input::scrollbar::ScrollbarOrientation,
        context: &mut HostImplContext<'_>,
    ) {
        RemoveUnregisteredScrollbarStateForHost(
            self.active_tree_.as_deref().unwrap(),
            &mut self.scrollbar_animation_controllers_,
            &mut self.flashed_scrollbars_,
            &mut self.previously_visible_scrollable_elements_,
            &mut self.accumulated_scroll_deltas_by_element_id_,
            scroll_element_id,
        );
        let owner = self.AsWeakPtr();
        NotifyUnregisteredScrollbarForHost(
            self.input_delegate_.as_deref_mut(),
            self.mutator_host_.as_mut(),
            owner,
            scroll_element_id,
            orientation,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5433-5464.
    // Rust splits the source non-owning result into a stable map identity and
    // a final borrow; both const lookup and mutable facade use this same flow.
    pub fn ScrollbarAnimationControllerElementId(
        &self,
        scroll_element_id: ElementId,
    ) -> Option<ElementId> {
        ScrollbarControllerElementIdForTree(
            self.active_tree_.as_ref().unwrap().as_ref(),
            &self.scrollbar_animation_controllers_,
            scroll_element_id,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5433-5464 (pointer resolution).
    pub fn ScrollbarAnimationControllerForElementId(
        &self,
        id: ElementId,
    ) -> Option<&ScrollbarAnimationController> {
        self.ScrollbarAnimationControllerElementId(id)
            .and_then(|key| {
                self.scrollbar_animation_controllers_
                    .get(&key)
                    .unwrap()
                    .as_deref()
            })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5466-5472.
    pub fn OnPageScaleUpdated(&mut self, context: &mut HostImplContext<'_>) {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_deref_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        OnPageScaleUpdatedForHost(
            &self.settings_,
            &mut self.scrollbar_animation_controllers_,
            &mut self.flashed_scrollbars_,
            &mut client,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5474-5478.
    pub fn PostDelayedScrollbarAnimationTask(
        &mut self,
        task: compositor_input::scrollbar_animation::ScrollbarAnimationTask,
        delay: TimeDelta,
        context: &mut HostImplContext<'_>,
    ) {
        context
            .services
            .PostDelayedAnimationTaskOnImplThread(self.delegate_, task, delay);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5480-5483.
    pub fn SetNeedsAnimateForScrollbarAnimation(&mut self, context: &mut HostImplContext<'_>) {
        context.services.TraceScrollbarNeedsAnimate();
        self.SetNeedsOneBeginImplFrame(context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5485-5487.
    pub fn SetNeedsRedrawForScrollbarAnimation(&mut self, context: &mut HostImplContext<'_>) {
        self.SetNeedsRedraw(true, false, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5489-5491.
    pub fn ScrollbarsFor(&self, id: ElementId) -> ScrollbarSet {
        self.active_tree_.as_ref().unwrap().ScrollbarsFor(id)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5493-5495.
    pub fn IsFluentOverlayScrollbar(&self) -> bool {
        self.settings_.enable_fluent_overlay_scrollbar
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5497-5508.
    pub fn AddVideoFrameController(
        &mut self,
        controller: HostImplVideoFrameControllerId,
        context: &mut HostImplContext<'_>,
    ) {
        let was_empty = self.video_frame_controllers_.is_empty();
        self.video_frame_controllers_.insert(controller);
        if self
            .current_begin_frame_tracker_
            .DangerousMethodHasStarted()
            && !self
                .current_begin_frame_tracker_
                .DangerousMethodHasFinished()
        {
            context.services.VideoFrameControllerOnBeginFrame(
                controller,
                self.current_begin_frame_tracker_.Current(),
            );
        }
        if was_empty {
            context
                .services
                .SetVideoNeedsBeginFrames(self.delegate_, true);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5510-5516.
    pub fn RemoveVideoFrameController(
        &mut self,
        controller: HostImplVideoFrameControllerId,
        context: &mut HostImplContext<'_>,
    ) {
        self.video_frame_controllers_.remove(&controller);
        if self.video_frame_controllers_.is_empty() {
            context
                .services
                .SetVideoNeedsBeginFrames(self.delegate_, false);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5518-5520.
    pub fn GetTreePriority(
        &self,
        context: &mut HostImplContext<'_>,
    ) -> compositor_scheduler::services::TreePriority {
        context
            .services
            .GlobalTileStateTreePriority(&self.global_tile_state_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5522-5526.
    pub fn CurrentBeginFrameArgs(&self) -> &compositor_scheduler::begin_frame::BeginFrameArgs {
        self.current_begin_frame_tracker_
            .DangerousMethodCurrentOrLast()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5528-5530.
    pub fn CurrentBeginFrameInterval(&self) -> TimeDelta {
        self.current_begin_frame_tracker_.Interval()
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5532-5538.
    pub fn AsValueWithFrame(
        &mut self,
        frame: Option<&FrameData>,
        context: &mut HostImplContext<'_>,
    ) -> Box<crate::runtime::host::TraceValue> {
        let mut state = context.services.NewHostTraceValue();
        self.AsValueWithFrameInto(frame, &mut state, context);
        state
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5540-5582.
    pub fn AsValueWithFrameInto(
        &mut self,
        frame: Option<&FrameData>,
        state: &mut crate::runtime::host::TraceValue,
        context: &mut HostImplContext<'_>,
    ) {
        use layerize_commit::geometry::TracedValue;
        if self.pending_tree_.is_some() {
            state.BeginDictionary("activation_state");
            self.ActivationStateAsValueInto(state, context);
            state.EndDictionary();
        }
        let viewport = self
            .active_tree_
            .as_ref()
            .unwrap()
            .GetDeviceViewportWithExternal(self.external_viewport_);
        let size = Size::new(viewport.width, viewport.height);
        crate::cc::base::math_util::MathUtil::AddToTracedValue(
            "device_viewport_size",
            &size,
            state,
        );
        let mut prioritized_tiles = Vec::new();
        self.WithActiveTree(context, |tree, c| {
            tree.GetAllPrioritizedTilesForTracing(&mut prioritized_tiles, c)
        });
        if self.pending_tree_.is_some() {
            self.WithPendingTree(context, |tree, c| {
                tree.GetAllPrioritizedTilesForTracing(&mut prioritized_tiles, c)
            });
        }
        state.BeginArray("active_tiles");
        for tile in &prioritized_tiles {
            state.BeginDictionaryUnnamed();
            crate::runtime::host_types::TracePrioritizedTile(
                tile,
                [
                    self.active_tree_.as_deref(),
                    self.pending_tree_.as_deref(),
                    self.recycle_tree_.as_deref(),
                ],
                state,
                context.services,
            );
            state.EndDictionary();
        }
        state.EndArray();
        state.BeginDictionary("tile_manager_basic_state");
        context
            .services
            .TileManagerBasicStateAsValueInto(&self.tile_manager_, state);
        state.EndDictionary();
        state.BeginDictionary("active_tree");
        self.WithActiveTree(context, |tree, c| tree.AsValueInto(state, c));
        state.EndDictionary();
        if self.pending_tree_.is_some() {
            state.BeginDictionary("pending_tree");
            self.WithPendingTree(context, |tree, c| tree.AsValueInto(state, c));
            state.EndDictionary();
        }
        if let Some(frame) = frame {
            state.BeginDictionary("frame");
            frame.AsValueInto(
                &mut HostFrameTraceValue(state),
                &HostFrameTraceServices(context.services),
            );
            state.EndDictionary();
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5584-5590.
    pub fn ActivationStateAsValueInto(
        &self,
        state: &mut crate::runtime::host::TraceValue,
        context: &mut HostImplContext<'_>,
    ) {
        use layerize_commit::geometry::TracedValue;
        context
            .services
            .TraceSetHostIdRef(self.owner_id_, state, "lthi");
        state.BeginDictionary("tile_manager");
        context
            .services
            .TileManagerBasicStateAsValueInto(&self.tile_manager_, state);
        state.EndDictionary();
    }
    // Integrated by ctor owner: Source: cc/trees/layer_tree_host_impl.cc:5592-5609.
}

use layerize_commit::geometry;
use layerize_commit::geometry::PointF;
use compositor_input::input_types::InputLayerId;
use compositor_input::scrollbar_controller_boundary::ScrollbarLayerAccess;
use crate::cc::input::{
    scrollbar::{ScrollbarOrientation, ScrollbarPart},
    scrollbar_animation_controller::ScrollbarAnimationControllerClient,
};

/// Borrow-only live client. The map and controllers are separately borrowed;
/// no child stores this object or any route back to its canonical owner.
struct HostImplScrollbarClient<'a, 'c> {
    active_tree: &'a mut LayerTreeImpl,
    settings: &'a LayerTreeSettings,
    delegate: HostImplDelegateId,
    events: &'a mut crate::runtime::host_owners::EventsMetricsManager,
    latency_monitors: &'a BTreeSet<HostImplLatencyMonitorId>,
    context: &'a mut HostImplContext<'c>,
}
impl HostImplScrollbarClient<'_, '_> {
    fn Validate(&self, layer: &InputLayerId) {
        assert_eq!(
            self.active_tree.id, layer.tree,
            "scrollbar belongs to another resident tree"
        );
        let resident = self
            .active_tree
            .LayerById(layer.id)
            .expect("resident scrollbar layer");
        assert!(
            crate::runtime::layer::CompositorLayer::AsScrollbarLayer(resident).is_some(),
            "source scrollbar layer cast"
        );
    }
}
impl ScrollbarLayerAccess for HostImplScrollbarClient<'_, '_> {
    type Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>;
    fn Scrollbar_orientation(&mut self, layer: &InputLayerId) -> ScrollbarOrientation {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_orientation(self.active_tree, layer)
    }
    fn Scrollbar_scroll_element_id(&mut self, layer: &InputLayerId) -> ElementId {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_scroll_element_id(self.active_tree, layer)
    }
    fn Scrollbar_OverlayScrollbarOpacity(&mut self, layer: &InputLayerId) -> f32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_OverlayScrollbarOpacity(self.active_tree, layer)
    }
    fn Scrollbar_UsesAuraOverlayAnimator(&mut self, layer: &InputLayerId) -> bool {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_UsesAuraOverlayAnimator(self.active_tree, layer)
    }
    fn Scrollbar_has_find_in_page_tickmarks(&mut self, layer: &InputLayerId) -> bool {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_has_find_in_page_tickmarks(self.active_tree, layer)
    }
    fn Scrollbar_JumpOnTrackClick(&mut self, layer: &InputLayerId) -> bool {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_JumpOnTrackClick(self.active_tree, layer)
    }
    fn Scrollbar_current_pos(&mut self, layer: &InputLayerId) -> f32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_current_pos(self.active_tree, layer)
    }
    fn Scrollbar_scroll_layer_length(&mut self, layer: &InputLayerId) -> f32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_scroll_layer_length(self.active_tree, layer)
    }
    fn Scrollbar_ComputeThumbQuadRect(&mut self, layer: &InputLayerId) -> Rect {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ComputeThumbQuadRect(self.active_tree, layer)
    }
    fn Scrollbar_SupportsDragSnapBack(&mut self, layer: &InputLayerId) -> bool {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_SupportsDragSnapBack(self.active_tree, layer)
    }
    fn Scrollbar_ForwardTrackRect(&mut self, layer: &InputLayerId) -> Rect {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ForwardTrackRect(self.active_tree, layer)
    }
    fn Scrollbar_BackTrackRect(&mut self, layer: &InputLayerId) -> Rect {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_BackTrackRect(self.active_tree, layer)
    }
    fn Scrollbar_BackButtonRect(&mut self, layer: &InputLayerId) -> Rect {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_BackButtonRect(self.active_tree, layer)
    }
    fn Scrollbar_ForwardButtonRect(&mut self, layer: &InputLayerId) -> Rect {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ForwardButtonRect(self.active_tree, layer)
    }
    fn Scrollbar_ThumbThickness(&mut self, layer: &InputLayerId) -> i32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ThumbThickness(self.active_tree, layer)
    }
    fn Scrollbar_ThumbLength(&mut self, layer: &InputLayerId) -> i32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ThumbLength(self.active_tree, layer)
    }
    fn Scrollbar_TrackLength(&mut self, layer: &InputLayerId) -> f32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_TrackLength(self.active_tree, layer)
    }
    fn Scrollbar_ScreenSpaceTransform(&mut self, layer: &InputLayerId) -> Self::Transform {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ScreenSpaceTransform(self.active_tree, layer)
    }
    fn Scrollbar_IdentifyScrollbarPart(
        &mut self,
        layer: &InputLayerId,
        position: PointF,
    ) -> ScrollbarPart {
        self.Validate(layer);
        self.context.services.Layer_Scrollbar_IdentifyScrollbarPart(
            self.active_tree,
            layer,
            position,
        )
    }
    fn Scrollbar_is_overlay_scrollbar(&mut self, layer: &InputLayerId) -> bool {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_is_overlay_scrollbar(self.active_tree, layer)
    }
    fn Scrollbar_bounds(&mut self, layer: &InputLayerId) -> geometry::Size {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_bounds(self.active_tree, layer)
    }
    fn Scrollbar_device_scale_factor(&mut self, layer: &InputLayerId) -> f32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_device_scale_factor(self.active_tree, layer)
    }
    fn Scrollbar_ComputeHitTestableExpandedThumbQuadRect(&mut self, layer: &InputLayerId) -> Rect {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_ComputeHitTestableExpandedThumbQuadRect(self.active_tree, layer)
    }
    fn Scrollbar_thumb_thickness_scale_factor(&mut self, layer: &InputLayerId) -> f32 {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_thumb_thickness_scale_factor(self.active_tree, layer)
    }
    fn Scrollbar_SetThumbThicknessScaleFactor(&mut self, layer: &InputLayerId, scale: f32) {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_SetThumbThicknessScaleFactor(self.active_tree, layer, scale)
    }
    fn Scrollbar_CanScrollOrientation(&mut self, layer: &InputLayerId) -> bool {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_CanScrollOrientation(self.active_tree, layer)
    }
    fn Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
        &mut self,
        layer: &InputLayerId,
        opacity: f32,
        fade_out_animation: bool,
    ) {
        self.Validate(layer);
        self.context
            .services
            .Layer_Scrollbar_SetOverlayScrollbarLayerOpacityAnimated(
                self.active_tree,
                layer,
                opacity,
                fade_out_animation,
            )
    }
}
impl ScrollbarAnimationControllerClient for HostImplScrollbarClient<'_, '_> {
    // Source forwarding: cc/trees/layer_tree_host_impl.cc:5474-5478.
    fn PostDelayedScrollbarAnimationTask(
        &mut self,
        task: compositor_input::scrollbar_animation::ScrollbarAnimationTask,
        delay: TimeDelta,
    ) {
        self.context
            .services
            .PostDelayedAnimationTaskOnImplThread(self.delegate, task, delay);
    }
    // Source forwarding: cc/trees/layer_tree_host_impl.cc:5485-5487.
    fn SetNeedsRedrawForScrollbarAnimation(&mut self) {
        let promises = RequestRedrawForHost(
            self.settings,
            self.delegate,
            self.latency_monitors,
            self.events,
            true,
            false,
            self.context,
        );
        QueuePinnedLatencyPromisesOnActiveTree(self.active_tree, promises);
    }
    // Source forwarding: cc/trees/layer_tree_host_impl.cc:5480-5483.
    fn SetNeedsAnimateForScrollbarAnimation(&mut self) {
        self.context.services.TraceScrollbarNeedsAnimate();
        let promises = RequestBeginImplFrameForHost(
            self.delegate,
            self.latency_monitors,
            self.events,
            self.context,
        );
        QueuePinnedLatencyPromisesOnActiveTree(self.active_tree, promises);
    }
    // Source forwarding: cc/trees/layer_tree_host_impl.cc:4534-4539.
    fn DidChangeScrollbarVisibility(&mut self) {
        RequestCommitForHost(
            self.settings,
            self.delegate,
            (|| crate::runtime::input::BeginMainFrameReason::kOther)(),
            self.context,
        );
    }
    // Source forwarding: cc/trees/layer_tree_host_impl.cc:5489-5491.
    fn ScrollbarsFor(&mut self, id: ElementId) -> Vec<InputLayerId> {
        self.active_tree
            .ScrollbarsFor(id)
            .iter()
            .map(|layer| InputLayerId {
                tree: self.active_tree.id,
                id: layer.layer_id,
            })
            .collect()
    }
    // Source forwarding: cc/trees/layer_tree_host_impl.cc:5493-5495.
    fn IsFluentOverlayScrollbar(&mut self) -> bool {
        self.settings.enable_fluent_overlay_scrollbar
    }
    fn animation_controller_id(&self, element: ElementId) -> u64 {
        element.GetInternalValue()
    }
}

impl LayerTreeHostImpl {
    fn WithScrollbarAnimationClient<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &LayerTreeSettings,
            &mut dyn ScrollbarAnimationControllerClient<
                Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            >,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        callback(&self.settings_, &mut client)
    }
    fn WithScrollbarAnimationControllers<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
            &mut dyn ScrollbarAnimationControllerClient<
                Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            >,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        callback(&mut self.scrollbar_animation_controllers_, &mut client)
    }
    fn WithScrollbarAnimationController<SkRegion>(
        &mut self,
        element: ElementId,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            Option<&mut ScrollbarAnimationController>,
            &mut dyn ScrollbarAnimationControllerClient<
                Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            >,
        ) -> SkRegion,
    ) -> SkRegion {
        let key = self.ScrollbarAnimationControllerElementId(element);
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        let controller = key
            .and_then(|key| self.scrollbar_animation_controllers_.get_mut(&key))
            .and_then(Option::as_deref_mut);
        callback(controller, &mut client)
    }
    fn WithScrollbarFlashControllers<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
            &mut HashSet<ElementId>,
            &mut BTreeSet<ElementId>,
            &mut dyn ScrollbarAnimationControllerClient<
                Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            >,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        callback(
            &mut self.scrollbar_animation_controllers_,
            &mut self.flashed_scrollbars_,
            &mut self.previously_visible_scrollable_elements_,
            &mut client,
        )
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:5951-5956.
// Rust borrow split: one native body, shared by the owner and child clients.
fn NotifyLatencyMonitorsForHost(
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    context: &mut HostImplContext<'_>,
) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
    NotifyLatencyMonitorsWithPictureServices(monitors, &mut HostFullPictureRedraw(context.services))
}

fn QueuePinnedLatencyPromisesOnActiveTree(
    active: &mut LayerTreeImpl,
    promises: Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
) {
    for promise in promises {
        active.QueuePinnedSwapPromiseFromActiveHost(promise);
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:3954-3958.
fn RequestCommitForHost(
    settings: &LayerTreeSettings,
    delegate: HostImplDelegateId,
    reason: crate::runtime::input::BeginMainFrameReason,
    context: &mut HostImplContext<'_>,
) {
    if !settings.trees_in_viz_in_viz_process {
        context
            .services
            .DelegateSetNeedsCommitOnImplThread(delegate, reason);
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:4268-4272.
fn RequestBeginImplFrameForHost(
    delegate: HostImplDelegateId,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    context: &mut HostImplContext<'_>,
) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
    let promises = NotifyLatencyMonitorsForHost(monitors, context);
    context.services.SaveActiveEventMetrics(events);
    context
        .services
        .DelegateSetNeedsOneBeginImplFrameOnImplThread(delegate);
    promises
}

// Source: cc/trees/layer_tree_host_impl.cc:4274-4290.
fn RequestRedrawForHost(
    settings: &LayerTreeSettings,
    delegate: HostImplDelegateId,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    animation_only: bool,
    skip_if_inside_draw: bool,
    context: &mut HostImplContext<'_>,
) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
    RequestRedrawWithPictureServices(
        settings,
        delegate,
        monitors,
        events,
        animation_only,
        skip_if_inside_draw,
        &mut HostFullPictureRedraw(context.services),
    )
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:3980-3985.
    pub fn IsPinchGestureActive(&self) -> bool {
        if self.input_delegate_.is_none() {
            return false;
        }
        self.GetInputHandler().pinch_gesture_active()
    }
}

use crate::cc::trees::layer_tree_impl::services::ElementListType;
use crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallback;
use crate::cc::trees::{
    layer_tree_impl::LayerTreeContext, property_animation_state::PropertyAnimationState,
    target_property::PropertyToElementIdMap,
};
impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:5979-5990.
    pub fn IsElementInPropertyTrees(
        &self,
        element_id: ElementId,
        list_type: ElementListType,
    ) -> bool {
        if list_type == ElementListType::ACTIVE {
            return self
                .active_tree_
                .as_ref()
                .is_some_and(|t| t.IsElementInPropertyTree(element_id));
        }
        self.pending_tree_
            .as_ref()
            .is_some_and(|t| t.IsElementInPropertyTree(element_id))
            || self
                .recycle_tree_
                .as_ref()
                .is_some_and(|t| t.IsElementInPropertyTree(element_id))
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5992. Source hook has an empty body.
    pub fn SetMutatorsNeedCommit(&mut self) {}
    // Source: cc/trees/layer_tree_host_impl.cc:5994. Source hook has an empty body.
    pub fn SetMutatorsNeedRebuildPropertyTrees(&mut self) {}
    // Source: cc/trees/layer_tree_host_impl.cc:5996-6012.
    // Rust splits the resident tree from its live owner before this source helper.
    fn SetTreeLayerScrollOffsetMutated(
        element_id: ElementId,
        tree: Option<&mut LayerTreeImpl>,
        scroll_offset: &PointF,
        context: &mut LayerTreeContext<'_>,
    ) {
        let Some(tree) = tree else {
            return;
        };
        let property_trees = tree.property_trees();
        let Some(scroll_node) = property_trees
            .scroll_tree()
            .FindNodeFromElementId(element_id)
        else {
            return;
        };
        let node_id = scroll_node.id;
        tree.OnScrollOffsetAnimated(element_id, node_id, scroll_offset, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6014-6028.
    pub fn SetElementFilterMutated(
        &mut self,
        element_id: ElementId,
        list_type: ElementListType,
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        context: &mut HostImplContext<'_>,
    ) {
        if list_type == ElementListType::ACTIVE {
            self.WithActiveTree(context, |tree, c| {
                tree.SetFilterMutated(element_id, filters, c)
            });
        } else {
            if self.pending_tree_.is_some() {
                self.WithPendingTree(context, |tree, c| {
                    tree.SetFilterMutated(element_id, filters, c)
                });
            }
            if self.recycle_tree_.is_some() {
                self.WithRecycleTree(context, |tree, c| {
                    tree.SetFilterMutated(element_id, filters, c)
                });
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6030-6035.
    pub fn OnCustomPropertyMutated(
        &mut self,
        property_key: crate::runtime::paint::WorkletPropertyKey,
        property_value: crate::runtime::paint::WorkletPropertyValue,
    ) {
        self.paint_worklet_tracker_
            .OnCustomPropertyMutated(property_key, property_value);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6037-6041.
    pub fn RunsOnCurrentThread(&self, context: &mut HostImplContext<'_>) -> bool {
        !context.services.HasImplThread(self.task_runner_provider_)
            || context.services.IsImplThread(self.task_runner_provider_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6043-6057.
    pub fn SetElementBackdropFilterMutated(
        &mut self,
        element_id: ElementId,
        list_type: ElementListType,
        filters: &paint_artifact::cc::paint::filter_operations::FilterOperations,
        context: &mut HostImplContext<'_>,
    ) {
        if list_type == ElementListType::ACTIVE {
            self.WithActiveTree(context, |tree, c| {
                tree.SetBackdropFilterMutated(element_id, filters, c)
            });
        } else {
            if self.pending_tree_.is_some() {
                self.WithPendingTree(context, |tree, c| {
                    tree.SetBackdropFilterMutated(element_id, filters, c)
                });
            }
            if self.recycle_tree_.is_some() {
                self.WithRecycleTree(context, |tree, c| {
                    tree.SetBackdropFilterMutated(element_id, filters, c)
                });
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6059-6072.
    pub fn SetElementOpacityMutated(
        &mut self,
        element_id: ElementId,
        list_type: ElementListType,
        opacity: f32,
        context: &mut HostImplContext<'_>,
    ) {
        if list_type == ElementListType::ACTIVE {
            self.WithActiveTree(context, |tree, c| {
                tree.SetOpacityMutated(element_id, opacity, c)
            });
        } else {
            if self.pending_tree_.is_some() {
                self.WithPendingTree(context, |tree, c| {
                    tree.SetOpacityMutated(element_id, opacity, c)
                });
            }
            if self.recycle_tree_.is_some() {
                self.WithRecycleTree(context, |tree, c| {
                    tree.SetOpacityMutated(element_id, opacity, c)
                });
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6074-6088.
    pub fn SetElementTransformMutated(
        &mut self,
        element_id: ElementId,
        list_type: ElementListType,
        transform: &layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
        context: &mut HostImplContext<'_>,
    ) {
        if list_type == ElementListType::ACTIVE {
            self.WithActiveTree(context, |tree, c| {
                tree.SetTransformMutated(element_id, transform, c)
            });
        } else {
            if self.pending_tree_.is_some() {
                self.WithPendingTree(context, |tree, c| {
                    tree.SetTransformMutated(element_id, transform, c)
                });
            }
            if self.recycle_tree_.is_some() {
                self.WithRecycleTree(context, |tree, c| {
                    tree.SetTransformMutated(element_id, transform, c)
                });
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6090-6101.
    pub fn SetElementScrollOffsetMutated(
        &mut self,
        element_id: ElementId,
        list_type: ElementListType,
        offset: &PointF,
        context: &mut HostImplContext<'_>,
    ) {
        if list_type == ElementListType::ACTIVE {
            if self.active_tree_.is_some() {
                self.WithActiveTree(context, |tree, c| {
                    Self::SetTreeLayerScrollOffsetMutated(element_id, Some(tree), offset, c)
                });
            }
            self.ShowScrollbarsForImplScroll(element_id, context);
        } else {
            if self.pending_tree_.is_some() {
                self.WithPendingTree(context, |tree, c| {
                    Self::SetTreeLayerScrollOffsetMutated(element_id, Some(tree), offset, c)
                });
            }
            if self.recycle_tree_.is_some() {
                self.WithRecycleTree(context, |tree, c| {
                    Self::SetTreeLayerScrollOffsetMutated(element_id, Some(tree), offset, c)
                });
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6103-6114.
    pub fn ElementIsAnimatingChanged(
        &mut self,
        map: &PropertyToElementIdMap,
        list_type: ElementListType,
        mask: &PropertyAnimationState,
        state: &PropertyAnimationState,
    ) {
        let tree = if list_type == ElementListType::ACTIVE {
            self.active_tree_.as_mut()
        } else {
            self.pending_tree_.as_mut()
        };
        if let Some(tree) = tree {
            if tree
                .property_trees_mut()
                .ElementIsAnimatingChanged(map, mask, state, false)
            {
                tree.set_needs_update_draw_properties();
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6116-6125.
    pub fn MaximumScaleChanged(
        &mut self,
        element_id: ElementId,
        list_type: ElementListType,
        scale: f32,
    ) {
        if let Some(tree) = if list_type == ElementListType::ACTIVE {
            self.active_tree_.as_mut()
        } else {
            self.pending_tree_.as_mut()
        } {
            tree.property_trees_mut()
                .MaximumAnimationScaleChanged(element_id, scale);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6127-6131.
    pub fn ScrollOffsetAnimationFinished(
        &mut self,
        element_id: ElementId,
        context: &mut HostImplContext<'_>,
    ) {
        self.ScrollOffsetAnimationFinishedWithReentry(element_id, None, context);
    }
    fn ScrollOffsetAnimationFinishedWithReentry(
        &mut self,
        element_id: ElementId,
        mut selected: Option<&mut dyn layerize_commit::mutator_host::ScrollAnimationReentry>,
        context: &mut HostImplContext<'_>,
    ) {
        if self.input_delegate_.is_some() {
            self.WithInputHandlerAndAnimation(
                context,
                selected.as_mut().map(|receiver| {
                    &mut **receiver
                        as &mut dyn layerize_commit::mutator_host::ScrollAnimationReentry
                }),
                |delegate, host| {
                    delegate
                        .unwrap()
                        .ScrollOffsetAnimationFinished(host, element_id)
                },
            );
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6133-6138.
    pub fn ElasticOverscrollAnimationFinished(
        &mut self,
        id: ElementId,
        context: &mut HostImplContext<'_>,
    ) {
        if self.input_delegate_.is_some() {
            self.WithInputHandler(context, |delegate, host| {
                delegate
                    .unwrap()
                    .ElasticOverscrollAnimationFinished(host, id)
            });
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6140-6153.
    pub fn NotifyAnimationWorkletStateChange(
        &mut self,
        state: AnimationWorkletMutationState,
        tree_type: ElementListType,
        context: &mut HostImplContext<'_>,
    ) {
        context
            .services
            .NotifyAnimationWorkletStateChange(self.delegate_, state, tree_type);
        if state != AnimationWorkletMutationState::CANCELED {
            self.SetNeedsOneBeginImplFrame(context);
            if state == AnimationWorkletMutationState::COMPLETED_WITH_UPDATE
                && tree_type == ElementListType::ACTIVE
            {
                self.SetNeedsRedraw(false, false, context);
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6194-6206.
    pub fn ShowScrollbarsForImplScroll(
        &mut self,
        element_id: ElementId,
        context: &mut HostImplContext<'_>,
    ) {
        if element_id == ElementId::default()
            || !self.MaybeFlashAllScrollbars(element_id, true, context)
        {
            return;
        }
        self.WithScrollbarAnimationController(element_id, context, |controller, client| {
            if let Some(controller) = controller {
                controller.DidScrollUpdate(client);
            }
        });
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6208-6215.
    pub fn NotifyDidPresentCompositorFrameOnImplThread(
        &mut self,
        _frame_token: u32,
        callbacks: Vec<SuccessfulCallback>,
        details: &crate::runtime::metadata::FrameTimingDetails,
        context: &mut HostImplContext<'_>,
    ) {
        for callback in callbacks {
            match callback {
                SuccessfulCallback::External(callback) => callback(details.PresentationTimestamp()),
                SuccessfulCallback::FirstScroll { target, payload } => {
                    if target.IsValid() {
                        let current = self.AsWeakPtr();
                        assert_eq!(target.owner, current.owner);
                        assert!(target.alive.ptr_eq(&current.alive));
                        self.OnFirstScrollPresented(
                            payload,
                            details.PresentationTimestamp(),
                            context,
                        );
                    }
                }
            }
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6217-6220.
    pub fn AllocateLocalSurfaceId(&mut self) {
        debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
        self.child_local_surface_id_allocator_.GenerateId();
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6222-6225.
    pub fn RequestBeginFrameForAnimatedImages(&mut self, context: &mut HostImplContext<'_>) {
        let promises = RequestBeginFrameForAnimatedImagesForHost(
            &self.settings_,
            self.delegate_,
            &self.latency_info_swap_promise_monitor_,
            &mut self.events_metrics_manager_,
            context,
        );
        self.QueuePinnedLatencyPromises(promises, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6227-6235.
    pub fn RequestInvalidationForAnimatedImages(&mut self, context: &mut HostImplContext<'_>) {
        RequestInvalidationForAnimatedImagesForHost(
            &self.settings_,
            &self.impl_thread_phase_,
            self.delegate_,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6237-6239.
    pub fn IsInSynchronousComposite(&self, context: &mut HostImplContext<'_>) -> bool {
        context.services.IsInSynchronousComposite(self.delegate_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6241-6243.
    pub fn IsReadyToActivate(&self, context: &mut HostImplContext<'_>) -> bool {
        context.services.IsReadyToActivate(self.delegate_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6245-6248.
    pub fn RequestImplSideInvalidationForRerasterTiling(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) {
        let needs_first_draw_on_activation = true;
        context
            .services
            .SetNeedsImplSideInvalidation(self.delegate_, needs_first_draw_on_activation);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6250-6255.
    pub fn RequestImplSideInvalidationForRasterInducingScroll(
        &mut self,
        id: ElementId,
        context: &mut HostImplContext<'_>,
    ) {
        self.pending_invalidation_raster_inducing_scrolls_
            .insert(id);
        context
            .services
            .SetNeedsImplSideInvalidation(self.delegate_, true);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6261-6294.
    pub fn ApplyFirstScrollTracking(
        &mut self,
        latency: &impl HostScrollLatency,
        frame_token: u32,
        context: &mut HostImplContext<'_>,
    ) {
        let mut creation_timestamp = TimeTicks::default();
        if !latency.FindLatency(
            HostScrollLatencyComponent::FirstScrollUpdateOriginal,
            &mut creation_timestamp,
        ) && !latency.FindLatency(
            HostScrollLatencyComponent::ScrollUpdateOriginal,
            &mut creation_timestamp,
        ) {
            return;
        }
        let mut callbacks: Vec<SuccessfulCallback> = Vec::new();
        let source_frame_number = self.active_tree_.as_ref().unwrap().source_frame_number();
        let payload = FirstScrollTrackingPayload {
            source_frame_number,
            event_creation: creation_timestamp,
        };
        callbacks.push(
            context
                .services
                .RouteFirstScrollCallback(self.AsWeakPtr(), payload),
        );
        self.presentation_time_callbacks_
            .RegisterCompositorThreadSuccessfulCallbacks(frame_token, callbacks);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6279-6288.
    // Native continuation of the weak callback route, called synchronously on
    // the same compositor sequence after the root validates the target identity.
    pub fn OnFirstScrollPresented(
        &mut self,
        payload: FirstScrollTrackingPayload,
        presentation_timestamp: TimeTicks,
        context: &mut HostImplContext<'_>,
    ) {
        self.DidObserveScrollDelay(
            payload.source_frame_number,
            presentation_timestamp - payload.event_creation,
            payload.event_creation,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6307-6322.
    pub fn MaybeFlashAllScrollbars(
        &mut self,
        tracking: ElementId,
        did_scroll: bool,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_deref_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        MaybeFlashAllScrollbarsForHost(
            &self.settings_,
            &mut self.scrollbar_animation_controllers_,
            &mut self.flashed_scrollbars_,
            tracking,
            did_scroll,
            &mut client,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6324-6333.
    pub fn FlashAllScrollbars(&mut self, did_scroll: bool, context: &mut HostImplContext<'_>) {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_deref_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        FlashAllScrollbarsForHost(
            &self.settings_,
            &mut self.scrollbar_animation_controllers_,
            did_scroll,
            &mut client,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6335-6338.
    pub fn EraseFlashedScrollbars(&mut self) {
        EraseFlashedScrollbarsForHost(&self.settings_, &mut self.flashed_scrollbars_);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6340-6363.
    pub fn MaybeFlashAllScrollbarsOnce(
        &mut self,
        tracking: ElementId,
        did_scroll: bool,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_deref_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        MaybeFlashAllScrollbarsOnceForHost(
            &self.settings_,
            &mut self.scrollbar_animation_controllers_,
            &mut self.flashed_scrollbars_,
            tracking,
            did_scroll,
            &mut client,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6365-6438.
    pub fn MaybeFlashEnteredViewportScrollbars(
        &mut self,
        element_id: ElementId,
        scroll_delta: &Vector2dF,
        context: &mut HostImplContext<'_>,
    ) {
        self.WithInputRuntime(context, |host| {
            host.MaybeFlashEnteredViewportScrollbars(element_id, scroll_delta)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6440-6450.
    pub fn SetUnboundedFrameSink(
        &mut self,
        sink: Option<Box<crate::runtime::frame_sink::FrameSink>>,
        local_id: &compositor_values::surface_id::LocalSurfaceId,
        context: &mut HostImplContext<'_>,
    ) {
        debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
        if self.unbounded_frame_sink_handler_.is_none() {
            // Source: cc/trees/unbounded_frame_sink_handler.cc:17-21. The
            // source ctor owner query is kept at this live owner call site.
            debug_assert!(self.settings_.enable_unbounded_element);
            let client = context.services.UnboundedClientIdentity(self.owner_id_);
            self.unbounded_frame_sink_handler_ =
                Some(Box::new(UnboundedFrameSinkHandler::new(client)));
        }
        self.unbounded_frame_sink_handler_
            .as_mut()
            .unwrap()
            .SetFrameSink(sink, local_id);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6452-6463.
    pub fn SetUnboundedFrameSinkId(
        &mut self,
        frame_sink_id: &crate::runtime::types::FrameSinkId,
        local_id: &compositor_values::surface_id::LocalSurfaceId,
        context: &mut HostImplContext<'_>,
    ) {
        debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
        assert!(context.services.SettingsFeatures().TreesInViz());
        assert!(self
            .settings_
            .TreesInVizInClientProcess(context.services.SettingsFeatures()));
        self.unbounded_frame_sink_id_ = *frame_sink_id;
        self.unbounded_local_surface_id_ = local_id.clone();
        if let Some(layer_context) = self.layer_context_.as_mut() {
            layer_context.SetUnboundedFrameSinkId(frame_sink_id, local_id);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6465-6479.
    pub fn DismissUnboundedFrameSink(&mut self, context: &mut HostImplContext<'_>) {
        debug_assert!(
            context.services.IsImplThread(self.task_runner_provider_)
                || !context.services.HasImplThread(self.task_runner_provider_)
        );
        if self
            .settings_
            .TreesInVizInClientProcess(context.services.SettingsFeatures())
        {
            self.unbounded_frame_sink_id_ = context.services.InvalidFrameSinkId();
            self.unbounded_local_surface_id_ = Default::default();
            if let Some(layer_context) = self.layer_context_.as_mut() {
                layer_context.DismissUnboundedFrameSink();
            }
            return;
        }
        if let Some(handler) = self.unbounded_frame_sink_handler_.as_mut() {
            handler.DismissFrameSink();
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6481-6494.
    pub fn SetUnboundedLocalSurfaceId(
        &mut self,
        local_id: &compositor_values::surface_id::LocalSurfaceId,
        context: &mut HostImplContext<'_>,
    ) {
        debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
        if self
            .settings_
            .TreesInVizInClientProcess(context.services.SettingsFeatures())
        {
            self.unbounded_local_surface_id_ = local_id.clone();
            if let Some(layer_context) = self.layer_context_.as_mut() {
                layer_context.SetUnboundedLocalSurfaceId(local_id);
            }
            return;
        }
        if let Some(handler) = self.unbounded_frame_sink_handler_.as_mut() {
            handler.SetLocalSurfaceId(local_id);
        }
    }
}

use layerize_commit::property_types::PropertyTrace;

use compositor_layers::cc::trees::draw_property_utils::draw_property::DrawTransform;
use layerize_commit::geometry::RRectF;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Transform;
use crate::cc::{
    base::region::Region, scheduler::scheduler::FrameSkippedReason,
    trees::damage_tracker::DamageTracker,
};
impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:3493-3514.
    pub fn RequestedMSAASampleCount(&self, context: &mut HostImplContext<'_>) -> i32 {
        RequestedMSAASampleCountForHost(
            &self.settings_,
            || context.services.IsLowEndDevice(),
            || {
                if let Some(tree) = self.pending_tree_.as_ref() {
                    tree.device_scale_factor()
                } else {
                    self.active_tree_.as_ref().unwrap().device_scale_factor()
                }
            },
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3516-3580.
    pub fn UpdateRasterCapabilities(&mut self, context: &mut HostImplContext<'_>) {
        let sink = self
            .layer_tree_frame_sink_
            .expect("CHECK(layer_tree_frame_sink_)");
        self.raster_caps_ = RasterCapabilities::default();
        let context_provider = context.services.FrameSinkContextProvider(sink);
        let worker_context_provider = context.services.FrameSinkWorkerContextProvider(sink);
        assert_eq!(
            worker_context_provider.is_some(),
            context_provider.is_some()
        );
        let Some(worker) = worker_context_provider else {
            self.raster_caps_.max_texture_size = self.settings_.max_render_buffer_bounds_for_sw;
            self.raster_caps_.tile_format = SinglePlaneFormat::BGRA_8888;
            self.raster_caps_.ui_rgba_format = SinglePlaneFormat::BGRA_8888;
            return;
        };
        let scoped_lock = context.services.LockRasterContext(worker);
        self.raster_caps_.max_texture_size = scoped_lock.max_texture_size();
        self.raster_caps_.ui_rgba_format = scoped_lock.BestSupportedTextureFormat();
        self.raster_caps_.tile_overlay_candidate = self.settings_.use_gpu_memory_buffer_resources
            && scoped_lock.supports_scanout_shared_images();
        let is_graphite_enabled = scoped_lock
            .FeatureStatus(HostGpuFeatureType::GPU_FEATURE_TYPE_SKIA_GRAPHITE)
            == HostGpuFeatureStatus::kGpuFeatureStatusEnabled;
        let use_rgba_4444 = self.settings_.prefer_rgba_4444 && !is_graphite_enabled;
        if self.settings_.gpu_rasterization_disabled
            || scoped_lock
                .FeatureStatus(HostGpuFeatureType::GPU_FEATURE_TYPE_GPU_TILE_RASTERIZATION)
                != HostGpuFeatureStatus::kGpuFeatureStatusEnabled
        {
            self.raster_caps_.tile_format = if use_rgba_4444 {
                SinglePlaneFormat::RGBA_4444
            } else {
                scoped_lock.BestSupportedTextureFormat()
            };
            return;
        }
        self.raster_caps_.use_gpu_rasterization = true;
        self.raster_caps_.can_use_msaa =
            !scoped_lock.msaa_is_slow() && !scoped_lock.avoid_stencil_buffers();
        self.raster_caps_.tile_format = if use_rgba_4444 {
            SinglePlaneFormat::RGBA_4444
        } else {
            scoped_lock.BestSupportedRenderbufferFormat()
        };
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3582-3586.
    pub fn GetImageDecodeCache(
        &self,
    ) -> Option<&<crate::runtime::host_owners::ImageDecodeFactory as HostImplImageDecodeFactory>::ImageDecodeCache> {
        self.image_decode_cache_holder_
            .as_ref()
            .map(|holder| holder.image_decode_cache())
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3588-3594.
    pub fn next_frame_token(&self, context: &mut HostImplContext<'_>) -> u32 {
        if self.settings_.trees_in_viz_in_viz_process {
            debug_assert_ne!(self.next_frame_token_from_client_, 0);
            return self.next_frame_token_from_client_;
        }
        context.services.FrameTokenValue(&self.next_frame_token_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3596-3603.
    pub fn RegisterMainThreadPresentationTimeCallbackForTesting(
        &mut self,
        frame_token: u32,
        callback: crate::cc::trees::presentation_time_callback_buffer::callback::Callback<crate::runtime::metadata::PresentationFeedback>,
    ) {
        let mut as_vector = Vec::new();
        as_vector.push(callback);
        self.presentation_time_callbacks_
            .RegisterMainThreadCallbacks(frame_token, as_vector);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3605-3615.
    pub fn RegisterMainThreadSuccessfulPresentationTimeCallbackForTesting(
        &mut self,
        frame_token: u32,
        callback: crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallbackWithDetails<
            crate::runtime::metadata::FrameTimingDetails,
        >,
    ) {
        let mut as_vector = Vec::new();
        as_vector.push(callback);
        self.presentation_time_callbacks_
            .RegisterMainThreadSuccessfulCallbacks(frame_token, as_vector);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3617-3625.
    pub fn RegisterCompositorThreadSuccessfulPresentationTimeCallbackForTesting(
        &mut self,
        frame_token: u32,
        callback: crate::cc::trees::presentation_time_callback_buffer::callback::SuccessfulCallback,
    ) {
        let mut as_vector = Vec::new();
        as_vector.push(callback);
        self.presentation_time_callbacks_
            .RegisterCompositorThreadSuccessfulCallbacks(frame_token, as_vector);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3627-3719.
    pub fn WillBeginImplFrame(
        &mut self,
        args: &BeginFrameArgs,
        context: &mut HostImplContext<'_>,
    ) -> bool {
        if !self.settings_.single_thread_proxy_scheduler {
            let waiting = self.WithInputHandler(context, |input, host| {
                input.is_some_and(|input| {
                    input.IsCurrentlyScrolling(host) && !input.HasQueuedInput()
                })
            });
            context
                .services
                .DelegateSetWaitingForScrollEvent(self.delegate_, waiting);
        }
        self.frame_max_scroll_delta_ = 0.0;
        self.begin_frame_time_delta_ = if self.current_begin_frame_tracker_.HasLast() {
            args.frame_time - self.current_begin_frame_tracker_.Last().frame_time
        } else {
            TimeDelta::default()
        };
        self.impl_thread_phase_ = ImplThreadPhase::INSIDE_IMPL_FRAME;
        let now = context.services.MonotonicTimeNow();
        self.current_begin_frame_tracker_
            .Start(args, now, context.services.BeginFrameTrace());
        context
            .services
            .TrackersNotifyBeginImplFrame(&mut self.frame_trackers_, args);
        context.services.ReportingSetNeedsRasterPropertiesAnimated(
            self.compositor_frame_reporting_controller_
                .as_deref_mut()
                .unwrap(),
            self.paint_worklet_tracker_
                .HasInputPropertiesAnimatedOnImpl(),
        );
        if !self.settings_.is_layer_tree_for_ui {
            context.services.DevtoolsDidBeginFrame(
                self.id_,
                args.frame_time,
                args.frame_id.sequence_number,
            );
        }
        if !self.settings_.using_synchronous_renderer_compositor {
            let upcoming_lsid = if let Some(tree) = self.pending_tree_.as_ref() {
                tree.local_surface_id_from_parent()
            } else {
                self.active_tree_
                    .as_ref()
                    .unwrap()
                    .local_surface_id_from_parent()
            };
            if context
                .services
                .LocalSurfaceIdIsNewerThan(&self.target_local_surface_id_, upcoming_lsid)
            {
                return false;
            }
        }
        if self.is_likely_to_require_a_draw_ {
            self.SetNeedsRedraw(true, false, context);
        }
        self.WithInputHandler(context, |input, host| {
            if let Some(input) = input {
                input.WillBeginImplFrame(host, args);
            }
        });
        if !self.settings_.trees_in_viz_in_viz_process
            || self
                .settings_
                .TreeAnimationsInVizInVizProcess(context.services.SettingsFeatures())
        {
            self.Animate(context);
        }
        if self.image_animation_controller_.is_some() {
            assert!(!self.settings_.trees_in_viz_in_viz_process);
            self.WithImageAnimationController(context, |controller, client| {
                controller.unwrap().WillBeginImplFrame(args, client)
            });
        }
        for controller in &self.video_frame_controllers_ {
            context
                .services
                .VideoFrameControllerOnBeginFrame(*controller, args);
        }
        let recent_frame_had_no_damage =
            self.consecutive_frame_with_damage_count_ < self.settings_.damaged_frame_limit;
        if self.settings_.enable_early_damage_check
            && recent_frame_had_no_damage
            && self.CanDraw(context)
        {
            let ok = self.WithActiveTree(context, |tree, c| {
                tree.UpdateDrawProperties(true, true, None, c)
            });
            debug_assert!(ok);
            self.WithActiveTreeDamage(context, |damage| {
                DamageTracker::UpdateDamageTracking(damage)
            });
            let has_damage = self.HasDamage(context);
            if !has_damage {
                self.UpdateAnimationState(true, context);
            }
            return has_damage;
        }
        true
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3721-3728.
    pub fn DidFinishImplFrame(
        &mut self,
        args: &BeginFrameArgs,
        context: &mut HostImplContext<'_>,
    ) {
        context.services.TrackersNotifyFrameEnd(
            &mut self.frame_trackers_,
            self.current_begin_frame_tracker_.Current(),
            args,
        );
        self.impl_thread_phase_ = ImplThreadPhase::IDLE;
        let now = context.services.MonotonicTimeNow();
        self.current_begin_frame_tracker_
            .Finish(now, context.services.BeginFrameTrace());
        if let Some(input) = self.input_delegate_.as_mut() {
            input.DidFinishImplFrame();
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3730-3760.
    pub fn DidNotProduceFrame(
        &mut self,
        ack: &crate::runtime::frame::BeginFrameAck,
        reason: FrameSkippedReason,
        context: &mut HostImplContext<'_>,
    ) {
        let reason_name = match reason {
            FrameSkippedReason::kRecoverLatency => "kRecoverLatency",
            FrameSkippedReason::kNoDamage => "kNoDamage",
            FrameSkippedReason::kWaitingOnMain => "kWaitingOnMain",
            FrameSkippedReason::kDrawThrottled => "kDrawThrottled",
        };
        context.services.TraceDidNotProduceFrame(ack, reason_name);
        if let Some(sink) = self.layer_tree_frame_sink_ {
            context
                .services
                .FrameSinkDidNotProduceFrame(sink, ack, reason);
        }
        if reason == FrameSkippedReason::kNoDamage {
            context
                .services
                .DropSavedEventMetricsForNoFrameUpdate(&mut self.events_metrics_manager_);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3762-3764.
    pub fn DidChangeBeginFrameSourcePaused(
        &mut self,
        paused: bool,
        context: &mut HostImplContext<'_>,
    ) {
        context
            .services
            .DidChangeBeginFrameSourcePaused(self.delegate_, paused);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3766-3771.
    pub fn OnBeginImplFrameDeadline(&mut self, context: &mut HostImplContext<'_>) {
        if self.input_delegate_.is_none() {
            return;
        }
        self.WithInputHandler(context, |input, host| {
            input.unwrap().OnBeginImplFrameDeadline(host)
        });
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3773-3778.
    pub fn SynchronouslyInitializeAllTiles(&mut self, context: &mut HostImplContext<'_>) {
        crate::runtime::host_types::FlushResidentTileImageTasks(&mut self.tile_manager_, context);
        context.services.SynchronousTaskGraphRunnerRunUntilIdle(
            self.single_thread_synchronous_task_graph_runner_
                .as_deref_mut()
                .unwrap(),
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3820-3930.
    pub fn BuildHitTestData(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) -> Option<HostHitTestRegionList> {
        context.services.TraceBuildHitTestData();
        use HostHitTestFlags::*;
        let mut hit_test_region_list = HostHitTestRegionList::default();
        hit_test_region_list.flags = kHitTestMine | kHitTestMouse | kHitTestTouch;
        hit_test_region_list.bounds =
            self.WithActiveTree(context, |tree, c| tree.GetDeviceViewport(c));
        hit_test_region_list.transform = self.DrawTransform().clone();
        let tree = self.active_tree_.as_ref().unwrap();
        let mut overlapping_region = Region::<crate::runtime::skia::SkRegion>::default();
        let mut adapter = HostHitTestListAdapter {
            tree,
            context,
            overlapping_region: &mut overlapping_region,
            output: &mut hit_test_region_list,
            device_scale_factor: tree.device_scale_factor(),
        };
        compositor_input::hit_test_list::BuildHitTestRegions(
            &mut adapter,
            tree.rbegin(),
            kAssumeOverlapThreshold,
        );
        Some(hit_test_region_list)
    }
}

struct HostHitTestListAdapter<'a, 'c> {
    tree: &'a LayerTreeImpl,
    context: &'a mut HostImplContext<'c>,
    overlapping_region: &'a mut Region<crate::runtime::skia::SkRegion>,
    output: &'a mut HostHitTestRegionList,
    device_scale_factor: f32,
}

impl<'layer> compositor_input::hit_test_list::HitTestListContext<&'layer crate::runtime::layer::CompositorLayer>
    for HostHitTestListAdapter<'_, '_>
{
    fn surface_layer_state(
        &self,
        layer: &'layer crate::runtime::layer::CompositorLayer,
    ) -> Option<compositor_input::hit_test_list::SurfaceLayerState> {
        layer.AsHitTestSurfaceLayer().map(|surface| {
            compositor_input::hit_test_list::SurfaceLayerState {
                has_pointer_events_none: surface.has_pointer_events_none(),
                surface_hit_testable: surface.surface_hit_testable(),
                surface_range_valid: surface.surface_range_is_valid(),
            }
        })
    }

    fn layer_hit_testable(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        layer.HitTestable(self.tree.property_trees())
    }

    fn layer_draws_content(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        HostImplHitTestLayer::draws_content(layer)
    }

    fn add_layer_to_overlapping_region(&mut self, layer: &'layer crate::runtime::layer::CompositorLayer) {
        self.overlapping_region
            .Union(&MathUtil::MapEnclosingClippedRect(
                &crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(layer, self.tree.property_trees()),
                Rect::new(
                    0,
                    0,
                    layer.bounds(self.tree.property_trees()).width(),
                    layer.bounds(self.tree.property_trees()).height(),
                ),
            ));
    }

    fn overlaps_accumulated_region(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        self.overlapping_region
            .Intersects(&MathUtil::MapEnclosingClippedRect(
                &crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(layer, self.tree.property_trees()),
                Rect::new(
                    0,
                    0,
                    layer.bounds(self.tree.property_trees()).width(),
                    layer.bounds(self.tree.property_trees()).height(),
                ),
            ))
    }

    fn full_content_rect(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> Rect {
        self.context.services.ScaleToEnclosingRect(
            Rect::new(
                0,
                0,
                layer.bounds(self.tree.property_trees()).width(),
                layer.bounds(self.tree.property_trees()).height(),
            ),
            self.device_scale_factor,
        )
    }

    fn visible_content_rect(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> Rect {
        self.context
            .services
            .ScaleToEnclosingRect(layer.visible_layer_rect(), self.device_scale_factor)
    }

    fn layer_is_clipped(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        layer.is_clipped()
    }

    fn hit_test_may_be_affected_by_mask(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        self.tree
            .property_trees()
            .effect_tree()
            .HitTestMayBeAffectedByMask(layer.effect_tree_index())
    }

    fn screen_transform_preserves_2d_axis_alignment(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(layer, self.tree.property_trees())
            .Preserves2dAxisAlignment()
    }

    fn clipped_hit_test_region_is_rectangle(&self, layer: &'layer crate::runtime::layer::CompositorLayer) -> bool {
        self.tree
            .property_trees()
            .ClippedHitTestRegionIsRectangle(layer.effect_tree_index())
    }

    fn emit_surface_region(
        &mut self,
        layer: &'layer crate::runtime::layer::CompositorLayer,
        plan: compositor_input::hit_test_list::HitTestRegionPlan,
    ) {
        use HostHitTestFlags::*;
        let surface = layer
            .AsHitTestSurfaceLayer()
            .expect("surface-layer plan must resolve the same resident subtype");
        let mut flags = GetFlagsForSurfaceLayer(surface);
        let mut async_reasons = kNotAsyncHitTest;
        if plan.ignore {
            flags |= kHitTestIgnore;
        }
        if plan.ask {
            flags |= kHitTestAsk;
        }
        if plan.overlapped_region {
            async_reasons |= kOverlappedRegion;
        }
        if plan.irregular_clip {
            async_reasons |= kIrregularClip;
        }
        self.output.regions.push(HostHitTestRegion::default());
        PopulateHitTestRegion(
            self.output.regions.last_mut().unwrap(),
            layer,
            flags,
            async_reasons,
            RRectF {
                rect: RectF::new(
                    plan.content_rect.x as f32,
                    plan.content_rect.y as f32,
                    plan.content_rect.width as f32,
                    plan.content_rect.height as f32,
                ),
                ..Default::default()
            },
            surface.surface_range_end(),
            self.device_scale_factor,
            self.tree.property_trees(),
        );
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:3780-3790.
fn GetFlagsForSurfaceLayer(layer: &dyn HostHitTestSurfaceLayer) -> u32 {
    use HostHitTestFlags::*;
    let mut flags = kHitTestMouse | kHitTestTouch;
    if layer.surface_range_is_valid() {
        flags |= kHitTestChildSurface;
    } else {
        flags |= kHitTestMine;
    }
    flags
}
// Source: cc/trees/layer_tree_host_impl.cc:3792-3818.
fn PopulateHitTestRegion(
    hit_test_region: &mut HostHitTestRegion,
    layer: &crate::runtime::layer::CompositorLayer,
    flags: u32,
    async_hit_test_reasons: u32,
    rect: RRectF,
    surface_id: &crate::runtime::types::SurfaceId,
    device_scale_factor: f32,
    trees: &crate::cc::trees::layer_tree_impl::services::PropertyTreesFor,
) {
    hit_test_region.frame_sink_id = surface_id.frame_sink_id();
    hit_test_region.flags = flags;
    hit_test_region.async_hit_test_reasons = async_hit_test_reasons;
    debug_assert_eq!(
        async_hit_test_reasons != 0,
        flags & HostHitTestFlags::kHitTestAsk != 0
    );
    hit_test_region.rect = rect;
    let mut surface_to_root_transform = crate::runtime::layer::CompositorLayer::ScreenSpaceTransform(layer, trees);
    surface_to_root_transform.Scale(1.0 / device_scale_factor, 1.0 / device_scale_factor);
    surface_to_root_transform.Flatten();
    hit_test_region.transform = surface_to_root_transform.InverseOrIdentity();
}
/// Borrowed source ImageAnimationController::Delegate. The controller owns its
/// animation state; this client only lends the actual owner fields/services.
struct HostImplImageAnimationClient<'a, 'c> {
    active_tree: &'a mut LayerTreeImpl,
    settings: &'a LayerTreeSettings,
    phase: &'a ImplThreadPhase,
    delegate: HostImplDelegateId,
    monitors: &'a BTreeSet<HostImplLatencyMonitorId>,
    events: &'a mut crate::runtime::host_owners::EventsMetricsManager,
    context: &'a mut HostImplContext<'c>,
}
impl compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationClient
    for HostImplImageAnimationClient<'_, '_>
{
    fn MonotonicTimeNow(&self) -> TimeTicks {
        self.context.services.MonotonicTimeNow()
    }
    fn RequestBeginFrameForAnimatedImages(&mut self) {
        let promises = RequestBeginFrameForAnimatedImagesForHost(
            self.settings,
            self.delegate,
            self.monitors,
            self.events,
            self.context,
        );
        QueuePinnedLatencyPromisesOnActiveTree(self.active_tree, promises);
    }
    fn RequestInvalidationForAnimatedImages(&mut self) {
        RequestInvalidationForAnimatedImagesForHost(
            self.settings,
            self.phase,
            self.delegate,
            self.context,
        );
    }
    fn TraceEnabled(&self, event: &'static str) -> bool {
        self.context.services.ImageAnimationTraceEnabled(event)
    }
    fn Trace(
        &mut self,
        event: &'static str,
        value: compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTraceValue<'_>,
    ) {
        self.context.services.ImageAnimationTrace(event, value);
    }
}
impl LayerTreeHostImpl {
    pub fn WithImageAnimationController<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            Option<&mut ImageAnimationController>,
            &mut dyn compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationClient,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut client = HostImplImageAnimationClient {
            active_tree: self
                .active_tree_
                .as_deref_mut()
                .expect("source active tree"),
            settings: &self.settings_,
            phase: &self.impl_thread_phase_,
            delegate: self.delegate_,
            monitors: &self.latency_info_swap_promise_monitor_,
            events: &mut self.events_metrics_manager_,
            context,
        };
        callback(self.image_animation_controller_.as_deref_mut(), &mut client)
    }
    fn WithScrollbarOpacityTrees<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
            &mut dyn HostImplScrollbarOpacityClient,
            &mut LayerTreeImpl,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut client = HostImplScrollbarClient {
            active_tree: self.active_tree_.as_mut().unwrap(),
            settings: &self.settings_,
            delegate: self.delegate_,
            events: &mut self.events_metrics_manager_,
            latency_monitors: &self.latency_info_swap_promise_monitor_,
            context,
        };
        callback(
            &self.scrollbar_animation_controllers_,
            &mut client,
            self.pending_tree_.as_deref_mut().unwrap(),
        )
    }
}
/// Narrow live view required by source PushScrollbarOpacitiesFromActiveToPending.
pub trait HostImplScrollbarOpacityClient:
    ScrollbarAnimationControllerClient<Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>
{
    fn ActivePropertyTrees(&self) -> &crate::cc::trees::layer_tree_impl::services::PropertyTreesFor;
    fn Scrollbar_element_id(
        &mut self,
        layer: &compositor_input::input_types::InputLayerId,
    ) -> ElementId;
}
impl HostImplScrollbarOpacityClient for HostImplScrollbarClient<'_, '_> {
    fn ActivePropertyTrees(&self) -> &crate::cc::trees::layer_tree_impl::services::PropertyTreesFor {
        self.active_tree.property_trees()
    }
    fn Scrollbar_element_id(
        &mut self,
        layer: &compositor_input::input_types::InputLayerId,
    ) -> ElementId {
        assert_eq!(layer.tree, self.active_tree.id);
        self.active_tree
            .LayerById(layer.id)
            .expect("resident scrollbar layer")
            .element_id()
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:6222-6225.
// Single canonical body, shared across the explicit owner/child-client borrows.
fn RequestBeginFrameForAnimatedImagesForHost(
    settings: &LayerTreeSettings,
    delegate: HostImplDelegateId,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    context: &mut HostImplContext<'_>,
) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
    assert!(!settings.trees_in_viz_in_viz_process);
    RequestBeginImplFrameForHost(delegate, monitors, events, context)
}

// Source: cc/trees/layer_tree_host_impl.cc:6227-6235.
fn RequestInvalidationForAnimatedImagesForHost(
    settings: &LayerTreeSettings,
    phase: &ImplThreadPhase,
    delegate: HostImplDelegateId,
    context: &mut HostImplContext<'_>,
) {
    assert!(!settings.trees_in_viz_in_viz_process);
    assert_eq!(*phase, ImplThreadPhase::INSIDE_IMPL_FRAME);
    let needs_first_draw_on_activation = true;
    context
        .services
        .SetNeedsImplSideInvalidation(delegate, needs_first_draw_on_activation);
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:3582-3586.
    pub fn GetImageDecodeCacheMutable(
        &mut self,
    ) -> Option<&mut <crate::runtime::host_owners::ImageDecodeFactory as HostImplImageDecodeFactory>::ImageDecodeCache> {
        self.image_decode_cache_holder_
            .as_mut()
            .map(|holder| holder.image_decode_cache_mut())
    }
}

// Integrated HostImpl source chunks B/C/G.
mod prepare_to_draw;

mod draw_layers;

mod compositor_deltas;

// Source: cc/trees/layer_tree_host_impl.h:948-1412.
// Rust borrow split: these are references to the unique owner fields, never a
// state snapshot. The eight separately borrowed children are held by Parts.
pub struct HostImplRuntimeCore<'a> {
    pub weak_factory_: &'a mut Arc<()>,
    pub unbounded_local_surface_id_: &'a mut compositor_values::surface_id::LocalSurfaceId,
    pub unbounded_frame_sink_id_:
        &'a mut crate::runtime::types::FrameSinkId,
    pub unbounded_frame_sink_handler_: &'a mut Option<Box<UnboundedFrameSinkHandler<crate::CompositorHostTypes>>>,
    pub dump_compositor_frame_end_: &'a mut u32,
    pub dump_compositor_frame_begin_: &'a mut u32,
    pub dump_compositor_frame_: &'a mut bool,
    pub tracked_element_rects_from_client_: &'a mut layerize_commit::viz_metadata::TrackedElementRects,
    pub is_handling_interaction_from_client_: &'a mut bool,
    pub send_frame_token_to_embedder_: &'a mut bool,
    pub previously_visible_scrollable_elements_: &'a mut BTreeSet<ElementId>,
    pub new_local_surface_id_expected_: &'a mut bool,
    pub last_draw_active_tree_begin_frame_args_: &'a mut BeginFrameArgs,
    pub view_transition_content_rects_:
        &'a mut HashMap<u32, HostViewTransitionElementResourceRects>,
    pub pending_invalidation_raster_inducing_scrolls_: &'a mut BTreeSet<ElementId>,
    pub begin_frame_time_delta_: &'a mut TimeDelta,
    pub frame_max_scroll_delta_: &'a mut f32,
    pub top_controls_visible_height_: &'a mut f32,
    pub screenshot_destination_: &'a mut UnguessableToken,
    pub downsample_metrics_: &'a mut bool,
    pub throttle_decider_: &'a mut ThrottleDecider,
    pub contains_srgb_cache_: &'a mut crate::runtime::host_owners::ColorSpaceCache,
    pub has_observed_first_scroll_delay_: &'a mut bool,
    pub has_non_fling_input_since_last_frame_: &'a mut bool,
    pub has_input_resetter_:
        &'a mut Arc<crate::cc::base::delayed_unique_notifier::DelayedUniqueNotifier>,
    pub has_input_for_frame_interval_: &'a mut bool,
    pub events_metrics_manager_: &'a mut crate::runtime::host_owners::EventsMetricsManager,
    pub lag_tracking_manager_: &'a mut crate::runtime::host_owners::AverageLagTrackingManager,
    pub paint_worklet_tracker_: &'a mut AnimatedPaintWorkletTracker,
    #[cfg(debug_assertions)]
    pub doing_sync_draw_: &'a mut bool,
    pub pending_tree_fully_painted_: &'a mut bool,
    pub paint_worklet_painter_: &'a mut Option<Box<crate::runtime::host_owners::PaintWorkletLayerPainter>>,
    pub frame_trackers_: &'a mut crate::runtime::host_metrics::FrameSequenceTrackers,
    pub compositor_frame_reporting_controller_:
        &'a mut Option<Box<crate::runtime::host_metrics::ReportingController>>,
    pub frame_sorter_: &'a mut crate::runtime::host_owners::FrameSorter,
    pub presentation_time_callbacks_: &'a mut PresentationTimeCallbackBuffer<
        crate::runtime::metadata::PresentationFeedback,
        crate::runtime::metadata::FrameTimingDetails,
        crate::runtime::host_owners::SequenceChecker,
    >,
    pub last_vertical_scroll_direction_: &'a mut VerticalScrollDirection,
    pub current_local_surface_id_from_client_: &'a mut compositor_values::surface_id::LocalSurfaceId,
    pub child_local_surface_id_allocator_: &'a mut crate::runtime::host_owners::ChildLocalSurfaceIdAllocator,
    pub evicted_local_surface_id_: &'a mut compositor_values::surface_id::LocalSurfaceId,
    pub target_local_surface_id_: &'a mut compositor_values::surface_id::LocalSurfaceId,
    pub last_draw_render_frame_metadata_: &'a mut Option<RenderFrameMetadata<crate::CompositorHostTypes>>,
    pub last_draw_referenced_surfaces_: &'a mut BTreeSet<compositor_values::surface_id::SurfaceRange>,
    pub last_draw_local_surface_id_: &'a mut compositor_values::surface_id::LocalSurfaceId,
    pub next_frame_token_from_client_: &'a mut u32,
    pub next_frame_token_: &'a mut crate::runtime::metadata::FrameTokenGenerator,
    pub render_frame_metadata_observer_: &'a mut Option<Box<crate::runtime::host_owners::RenderFrameMetadataObserver>>,
    pub impl_thread_phase_: &'a mut ImplThreadPhase,
    pub completed_image_decode_requests_: &'a mut Vec<(i32, bool)>,
    pub may_throttle_if_undrawn_frames_: &'a mut bool,
    pub prefers_reduced_motion_: &'a mut bool,
    pub is_viewport_mobile_optimized_: &'a mut bool,
    pub visual_device_viewport_size_: &'a mut Size,
    pub consecutive_frame_with_damage_count_: &'a mut i32,
    pub prioritize_new_content_due_to_checkerboarding_: &'a mut bool,
    pub has_valid_layer_tree_frame_sink_: &'a mut bool,
    pub is_likely_to_require_a_draw_: &'a mut bool,
    pub requires_high_res_to_draw_: &'a mut bool,
    pub latency_info_swap_promise_monitor_: &'a mut BTreeSet<HostImplLatencyMonitorId>,
    pub id_: &'a mut i32,
    pub task_graph_runner_: &'a mut HostImplTaskGraphRunnerId,
    pub tree_activation_callback_: &'a mut Option<compositor_values::task_runner::RepeatingClosure>,
    pub single_thread_synchronous_task_graph_runner_:
        &'a mut Option<Box<std::sync::Arc<crate::cc::raster::synchronous_task_graph_runner::SynchronousTaskGraphRunner<crate::cc::tiles::tile_manager::RasterCompletion>>>>,
    pub micro_benchmark_controller_:
        &'a mut MicroBenchmarkControllerImpl,
    pub rendering_stats_instrumentation_: &'a mut HostImplRenderingStatsId,
    pub flashed_scrollbars_: &'a mut HashSet<ElementId>,
    pub dark_mode_filter_: &'a mut Option<HostImplDarkModeFilterId>,
    pub video_frame_controllers_: &'a mut BTreeSet<HostImplVideoFrameControllerId>,
    pub mutator_events_: &'a mut Option<Box<crate::runtime::host_owners::MutatorEvents>>,
    pub mutator_host_: &'a mut Box<crate::runtime::input::MutatorHost>,
    pub total_invalidated_area_: &'a mut Option<CheckedU32>,
    pub root_layer_damage_rect_: &'a mut Rect,
    pub viewport_damage_rect_: &'a mut Rect,
    pub resourceless_software_draw_: &'a mut bool,
    pub viewport_rect_for_tile_priority_: &'a mut Rect,
    pub external_viewport_: &'a mut Rect,
    pub external_transform_: &'a mut layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
    pub max_memory_needed_bytes_: &'a mut usize,
    pub debug_rect_history_: &'a mut Option<Box<DebugRectHistory>>,
    pub memory_history_: &'a mut Option<Box<MemoryHistory>>,
    pub page_scale_animation_: &'a mut Option<Box<PageScaleAnimation>>,
    pub tile_manager_: &'a mut crate::cc::tiles::tile_manager::TileManager,
    pub cached_managed_memory_policy_: &'a mut ManagedMemoryPolicy,
    pub visible_: &'a mut bool,
    pub debug_state_: &'a mut LayerTreeDebugState,
    pub tile_priorities_dirty_: &'a mut bool,
    pub swap_promises_for_main_thread_scroll_update_: &'a mut Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
    pub accumulated_scroll_deltas_by_element_id_: &'a mut HashMap<ElementId, Vector2dF>,
    pub scroll_accumulated_this_frame_: &'a mut Vector2dF,
    pub global_tile_state_: &'a mut crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    pub image_decode_cache_holder_:
        &'a mut Option<Box<ImageDecodeCacheHolder<crate::runtime::host_owners::ImageDecodeFactory>>>,
    pub pending_raster_queries_: &'a mut Option<Box<crate::runtime::host_owners::RasterQueryQueue>>,
    pub resource_pool_: &'a mut Option<Box<crate::cc::resources::resource_pool::ResourcePool>>,
    pub raster_buffer_provider_: &'a mut Option<Box<crate::runtime::host_owners::RasterBufferProvider>>,
    pub raster_caps_: &'a mut RasterCapabilities,
    pub worker_context_visibility_: &'a mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    pub compositor_context_visibility_: &'a mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    pub layer_context_: &'a mut Option<Box<crate::runtime::host_owners::LayerContext>>,
    pub layer_tree_frame_sink_: &'a mut Option<HostImplFrameSinkId>,
    pub ui_resource_changes_:
        &'a mut UIResourceChangeMap<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    pub evicted_ui_resources_:
        &'a mut BTreeSet<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    pub deleted_ui_resources_:
        &'a mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    pub ui_resource_map_:
        &'a mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    pub resource_provider_: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
    pub is_synchronous_single_threaded_: &'a mut bool,
    pub settings_: &'a LayerTreeSettings,
    pub current_begin_frame_tracker_: &'a mut BeginFrameTracker,
    pub task_runner_provider_: &'a mut HostImplTaskRunnerProviderId,
    pub scheduling_delegate_: &'a mut HostImplSchedulingDelegateId,
    pub delegate_: &'a mut HostImplDelegateId,
    pub owner_id_: &'a mut LayerTreeHostId,
}

pub struct HostImplRuntimeParts<'a> {
    pub core: HostImplRuntimeCore<'a>,
    pub image_animation_controller_: &'a mut Option<Box<ImageAnimationController>>,
    pub viewport_: &'a mut Option<Box<Viewport>>,
    pub scrollbar_animation_controllers_:
        &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    pub browser_controls_offset_manager_: &'a mut Option<Box<BrowserControlsOffsetManager>>,
    pub recycle_tree_: &'a mut Option<Box<LayerTreeImpl>>,
    pub pending_tree_: &'a mut Option<Box<LayerTreeImpl>>,
    pub active_tree_: &'a mut Option<Box<LayerTreeImpl>>,
    pub input_delegate_: &'a mut Option<Box<crate::cc::input::input_handler::InputHandler>>,
}

impl LayerTreeHostImpl {
    fn BorrowRuntime(&mut self) -> HostImplRuntimeParts<'_> {
        let Self {
            weak_factory_,
            unbounded_local_surface_id_,
            unbounded_frame_sink_id_,
            unbounded_frame_sink_handler_,
            dump_compositor_frame_end_,
            dump_compositor_frame_begin_,
            dump_compositor_frame_,
            tracked_element_rects_from_client_,
            is_handling_interaction_from_client_,
            send_frame_token_to_embedder_,
            previously_visible_scrollable_elements_,
            new_local_surface_id_expected_,
            last_draw_active_tree_begin_frame_args_,
            view_transition_content_rects_,
            pending_invalidation_raster_inducing_scrolls_,
            begin_frame_time_delta_,
            frame_max_scroll_delta_,
            top_controls_visible_height_,
            screenshot_destination_,
            downsample_metrics_,
            throttle_decider_,
            contains_srgb_cache_,
            has_observed_first_scroll_delay_,
            has_non_fling_input_since_last_frame_,
            has_input_resetter_,
            has_input_for_frame_interval_,
            events_metrics_manager_,
            lag_tracking_manager_,
            paint_worklet_tracker_,
            #[cfg(debug_assertions)]
            doing_sync_draw_,
            pending_tree_fully_painted_,
            paint_worklet_painter_,
            frame_trackers_,
            compositor_frame_reporting_controller_,
            frame_sorter_,
            presentation_time_callbacks_,
            last_vertical_scroll_direction_,
            current_local_surface_id_from_client_,
            child_local_surface_id_allocator_,
            evicted_local_surface_id_,
            target_local_surface_id_,
            last_draw_render_frame_metadata_,
            last_draw_referenced_surfaces_,
            last_draw_local_surface_id_,
            next_frame_token_from_client_,
            next_frame_token_,
            render_frame_metadata_observer_,
            image_animation_controller_,
            impl_thread_phase_,
            completed_image_decode_requests_,
            may_throttle_if_undrawn_frames_,
            prefers_reduced_motion_,
            is_viewport_mobile_optimized_,
            visual_device_viewport_size_,
            viewport_,
            consecutive_frame_with_damage_count_,
            prioritize_new_content_due_to_checkerboarding_,
            has_valid_layer_tree_frame_sink_,
            is_likely_to_require_a_draw_,
            requires_high_res_to_draw_,
            latency_info_swap_promise_monitor_,
            id_,
            task_graph_runner_,
            tree_activation_callback_,
            single_thread_synchronous_task_graph_runner_,
            micro_benchmark_controller_,
            rendering_stats_instrumentation_,
            flashed_scrollbars_,
            scrollbar_animation_controllers_,
            dark_mode_filter_,
            video_frame_controllers_,
            mutator_events_,
            mutator_host_,
            total_invalidated_area_,
            root_layer_damage_rect_,
            viewport_damage_rect_,
            resourceless_software_draw_,
            viewport_rect_for_tile_priority_,
            external_viewport_,
            external_transform_,
            max_memory_needed_bytes_,
            debug_rect_history_,
            memory_history_,
            page_scale_animation_,
            browser_controls_offset_manager_,
            tile_manager_,
            cached_managed_memory_policy_,
            visible_,
            debug_state_,
            tile_priorities_dirty_,
            swap_promises_for_main_thread_scroll_update_,
            accumulated_scroll_deltas_by_element_id_,
            scroll_accumulated_this_frame_,
            recycle_tree_,
            pending_tree_,
            active_tree_,
            global_tile_state_,
            image_decode_cache_holder_,
            pending_raster_queries_,
            resource_pool_,
            raster_buffer_provider_,
            raster_caps_,
            worker_context_visibility_,
            compositor_context_visibility_,
            layer_context_,
            layer_tree_frame_sink_,
            ui_resource_changes_,
            evicted_ui_resources_,
            deleted_ui_resources_,
            ui_resource_map_,
            resource_provider_,
            is_synchronous_single_threaded_,
            settings_,
            input_delegate_,
            current_begin_frame_tracker_,
            task_runner_provider_,
            scheduling_delegate_,
            delegate_,
            owner_id_,
        } = self;
        HostImplRuntimeParts {
            core: HostImplRuntimeCore {
                weak_factory_,
                unbounded_local_surface_id_,
                unbounded_frame_sink_id_,
                unbounded_frame_sink_handler_,
                dump_compositor_frame_end_,
                dump_compositor_frame_begin_,
                dump_compositor_frame_,
                tracked_element_rects_from_client_,
                is_handling_interaction_from_client_,
                send_frame_token_to_embedder_,
                previously_visible_scrollable_elements_,
                new_local_surface_id_expected_,
                last_draw_active_tree_begin_frame_args_,
                view_transition_content_rects_,
                pending_invalidation_raster_inducing_scrolls_,
                begin_frame_time_delta_,
                frame_max_scroll_delta_,
                top_controls_visible_height_,
                screenshot_destination_,
                downsample_metrics_,
                throttle_decider_,
                contains_srgb_cache_,
                has_observed_first_scroll_delay_,
                has_non_fling_input_since_last_frame_,
                has_input_resetter_,
                has_input_for_frame_interval_,
                events_metrics_manager_,
                lag_tracking_manager_,
                paint_worklet_tracker_,
                #[cfg(debug_assertions)]
                doing_sync_draw_,
                pending_tree_fully_painted_,
                paint_worklet_painter_,
                frame_trackers_,
                compositor_frame_reporting_controller_,
                frame_sorter_,
                presentation_time_callbacks_,
                last_vertical_scroll_direction_,
                current_local_surface_id_from_client_,
                child_local_surface_id_allocator_,
                evicted_local_surface_id_,
                target_local_surface_id_,
                last_draw_render_frame_metadata_,
                last_draw_referenced_surfaces_,
                last_draw_local_surface_id_,
                next_frame_token_from_client_,
                next_frame_token_,
                render_frame_metadata_observer_,
                impl_thread_phase_,
                completed_image_decode_requests_,
                may_throttle_if_undrawn_frames_,
                prefers_reduced_motion_,
                is_viewport_mobile_optimized_,
                visual_device_viewport_size_,
                consecutive_frame_with_damage_count_,
                prioritize_new_content_due_to_checkerboarding_,
                has_valid_layer_tree_frame_sink_,
                is_likely_to_require_a_draw_,
                requires_high_res_to_draw_,
                latency_info_swap_promise_monitor_,
                id_,
                task_graph_runner_,
                tree_activation_callback_,
                single_thread_synchronous_task_graph_runner_,
                micro_benchmark_controller_,
                rendering_stats_instrumentation_,
                flashed_scrollbars_,
                dark_mode_filter_,
                video_frame_controllers_,
                mutator_events_,
                mutator_host_,
                total_invalidated_area_,
                root_layer_damage_rect_,
                viewport_damage_rect_,
                resourceless_software_draw_,
                viewport_rect_for_tile_priority_,
                external_viewport_,
                external_transform_,
                max_memory_needed_bytes_,
                debug_rect_history_,
                memory_history_,
                page_scale_animation_,
                tile_manager_,
                cached_managed_memory_policy_,
                visible_,
                debug_state_,
                tile_priorities_dirty_,
                swap_promises_for_main_thread_scroll_update_,
                accumulated_scroll_deltas_by_element_id_,
                scroll_accumulated_this_frame_,
                global_tile_state_,
                image_decode_cache_holder_,
                pending_raster_queries_,
                resource_pool_,
                raster_buffer_provider_,
                raster_caps_,
                worker_context_visibility_,
                compositor_context_visibility_,
                layer_context_,
                layer_tree_frame_sink_,
                ui_resource_changes_,
                evicted_ui_resources_,
                deleted_ui_resources_,
                ui_resource_map_,
                resource_provider_,
                is_synchronous_single_threaded_,
                settings_,
                current_begin_frame_tracker_,
                task_runner_provider_,
                scheduling_delegate_,
                delegate_,
                owner_id_,
            },
            image_animation_controller_,
            viewport_,
            scrollbar_animation_controllers_,
            browser_controls_offset_manager_,
            recycle_tree_,
            pending_tree_,
            active_tree_,
            input_delegate_,
        }
    }
}

/// The selected tree is lent to the canonical callback. Reserved records only
/// its resident identity; it is distinct from a native nullptr slot.
pub enum HostImplTreeSlot<'a> {
    Direct(&'a mut LayerTreeImpl),
    Resident(&'a mut Option<Box<LayerTreeImpl>>),
    Reserved(crate::cc::trees::layer_tree_impl::services::LayerTreeId),
}
impl HostImplTreeSlot<'_> {
    pub fn identity(&self) -> Option<crate::cc::trees::layer_tree_impl::services::LayerTreeId> {
        match self {
            Self::Resident(slot) => slot.as_deref().map(|tree| tree.id),
            Self::Reserved(id) => Some(*id),
            Self::Direct(tree) => Some(tree.id),
        }
    }
    pub fn reborrow(&mut self) -> HostImplTreeSlot<'_> {
        match self {
            Self::Resident(slot) => HostImplTreeSlot::Resident(&mut **slot),
            Self::Reserved(id) => HostImplTreeSlot::Reserved(*id),
            Self::Direct(tree) => HostImplTreeSlot::Direct(&mut **tree),
        }
    }
}

/// Per-call live host facade. Native owner state is shared through field borrows;
/// selected receiver trees are deliberately excluded from this facade.
pub struct HostImplTreeHostFacade<'a, 'c> {
    pub core: HostImplRuntimeCore<'a>,
    pub active_tree_: HostImplTreeSlot<'a>,
    pub pending_tree_: HostImplTreeSlot<'a>,
    pub recycle_tree_: HostImplTreeSlot<'a>,
    pub input_delegate_: &'a mut Option<Box<crate::cc::input::input_handler::InputHandler>>,
    pub browser_controls_offset_manager_: HostImplControlsSlot<'a>,
    pub scrollbar_animation_controllers_:
        &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    pub image_animation_controller_: &'a mut Option<Box<ImageAnimationController>>,
    pub context: &'a mut HostImplContext<'c>,
}

/// Actual tree references for input calls. Unlike the TreeHost roles above,
/// every variant allows access to the current resident tree allocation.
pub enum HostImplInputTree<'a> {
    Slot(&'a mut Option<Box<LayerTreeImpl>>),
    Direct(&'a mut LayerTreeImpl),
}
impl HostImplInputTree<'_> {
    pub fn as_ref(&self) -> Option<&LayerTreeImpl> {
        match self {
            Self::Slot(slot) => slot.as_deref(),
            Self::Direct(tree) => Some(tree),
        }
    }
    pub fn as_mut(&mut self) -> Option<&mut LayerTreeImpl> {
        match self {
            Self::Slot(slot) => slot.as_deref_mut(),
            Self::Direct(tree) => Some(tree),
        }
    }
    pub fn is_some(&self) -> bool {
        self.as_ref().is_some()
    }
}

pub struct HostImplInputFacade<'a> {
    pub animation_reentry:
        Option<&'a mut dyn layerize_commit::mutator_host::ScrollAnimationReentry>,
    pub core: HostImplRuntimeCore<'a>,
    pub active_tree_: HostImplInputTree<'a>,
    pub pending_tree_: HostImplInputTree<'a>,
    pub recycle_tree_: HostImplInputTree<'a>,
    pub browser_controls_offset_manager_: HostImplControlsSlot<'a>,
    pub viewport_: HostImplViewportSlot<'a>,
    pub scrollbar_animation_controllers_:
        &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    pub image_animation_controller_: &'a mut Option<Box<ImageAnimationController>>,
    pub context: HostImplContext<'a>,
}

impl LayerTreeHostImpl {
    /// Rust borrow split for the source raw_ptr child-to-owner calls.
    /// The selected resident tree is borrowed independently of its host facade.
    pub fn WithActiveTree<'a, SkRegion>(
        &'a mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &'a mut LayerTreeImpl,
            &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
        ) -> SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            browser_controls_offset_manager_,
            viewport_: _,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let tree = active_tree_
            .as_deref_mut()
            .expect("source resident active tree");
        let identity = tree.id;
        let mut host = HostImplTreeHostFacade {
            core,
            active_tree_: HostImplTreeSlot::Reserved(identity),
            pending_tree_: HostImplTreeSlot::Resident(pending_tree_),
            recycle_tree_: HostImplTreeSlot::Resident(recycle_tree_),
            input_delegate_,
            browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                browser_controls_offset_manager_,
            ),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context,
        };
        let mut child_context =
            crate::cc::trees::layer_tree_impl::LayerTreeContext { host: &mut host };
        callback(tree, &mut child_context)
    }
    /// Rust borrow split for the source raw_ptr child-to-owner calls.
    /// The selected resident tree is borrowed independently of its host facade.
    pub fn WithPendingTree<'a, SkRegion>(
        &'a mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &'a mut LayerTreeImpl,
            &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
        ) -> SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            browser_controls_offset_manager_,
            viewport_: _,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let tree = pending_tree_
            .as_deref_mut()
            .expect("source resident pending tree");
        let identity = tree.id;
        let mut host = HostImplTreeHostFacade {
            core,
            active_tree_: HostImplTreeSlot::Resident(active_tree_),
            pending_tree_: HostImplTreeSlot::Reserved(identity),
            recycle_tree_: HostImplTreeSlot::Resident(recycle_tree_),
            input_delegate_,
            browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                browser_controls_offset_manager_,
            ),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context,
        };
        let mut child_context =
            crate::cc::trees::layer_tree_impl::LayerTreeContext { host: &mut host };
        callback(tree, &mut child_context)
    }
    /// Rust borrow split for the source raw_ptr child-to-owner calls.
    /// The selected resident tree is borrowed independently of its host facade.
    fn WithRecycleTree<'a, SkRegion>(
        &'a mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &'a mut LayerTreeImpl,
            &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
        ) -> SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            browser_controls_offset_manager_,
            viewport_: _,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let tree = recycle_tree_
            .as_deref_mut()
            .expect("source resident recycle tree");
        let identity = tree.id;
        let mut host = HostImplTreeHostFacade {
            core,
            active_tree_: HostImplTreeSlot::Resident(active_tree_),
            pending_tree_: HostImplTreeSlot::Resident(pending_tree_),
            recycle_tree_: HostImplTreeSlot::Reserved(identity),
            input_delegate_,
            browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                browser_controls_offset_manager_,
            ),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context,
        };
        let mut child_context =
            crate::cc::trees::layer_tree_impl::LayerTreeContext { host: &mut host };
        callback(tree, &mut child_context)
    }
    fn WithActiveAndPendingTrees<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &mut LayerTreeImpl,
            &mut LayerTreeImpl,
            &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_>,
        ) -> SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            browser_controls_offset_manager_,
            viewport_: _,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let active = active_tree_.as_deref_mut().expect("source active tree");
        let pending = pending_tree_.as_deref_mut().expect("source pending tree");
        let mut host = HostImplTreeHostFacade {
            core,
            active_tree_: HostImplTreeSlot::Reserved(active.id),
            pending_tree_: HostImplTreeSlot::Reserved(pending.id),
            recycle_tree_: HostImplTreeSlot::Resident(recycle_tree_),
            input_delegate_,
            browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                browser_controls_offset_manager_,
            ),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context,
        };
        let mut child_context =
            crate::cc::trees::layer_tree_impl::LayerTreeContext { host: &mut host };
        callback(active, pending, &mut child_context)
    }
    pub fn WithInputHandler<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(Option<&mut crate::cc::input::input_handler::InputHandler>, &mut HostImplInputFacade<'_>) -> SkRegion,
    ) -> SkRegion {
        self.WithInputHandlerAndAnimation(context, None, callback)
    }
    fn WithInputHandlerAndAnimation<'a, SkRegion>(
        &'a mut self,
        context: &'a mut HostImplContext<'_>,
        selected: Option<&'a mut dyn layerize_commit::mutator_host::ScrollAnimationReentry>,
        callback: impl FnOnce(Option<&mut crate::cc::input::input_handler::InputHandler>, &mut HostImplInputFacade<'_>) -> SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            browser_controls_offset_manager_,
            viewport_,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let mut host = HostImplInputFacade {
            animation_reentry: selected,
            core,
            active_tree_: HostImplInputTree::Slot(active_tree_),
            pending_tree_: HostImplInputTree::Slot(pending_tree_),
            recycle_tree_: HostImplInputTree::Slot(recycle_tree_),
            browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                browser_controls_offset_manager_,
            ),
            viewport_: HostImplViewportSlot::Resident(viewport_),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context: HostImplContext {
                services: &mut *context.services,
            },
        };
        callback(input_delegate_.as_deref_mut(), &mut host)
    }
    fn WithActiveTreeDamage<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(&crate::runtime::draw::DamageContext<'_>) -> SkRegion,
    ) -> SkRegion {
        self.WithActiveTree(context, |tree, c| {
            let damage = crate::runtime::layer_factory::MakeDamageContext(tree, &*c.host);
            callback(&damage)
        })
    }
}

use compositor_draw::unbounded::LocalSurfaceId;
use crate::cc::trees::scroll_node::ScrollNode;
use crate::cc::{
    input::actively_scrolling_type::ActivelyScrollingType,
    trees::{layer_tree_impl::LifecycleState, tree_synchronizer::TreeSynchronizer},
};

/// Resolves the resident HostImpl objects required by the Tree-owned
/// activation state machine.  This adapter contains no activation branching or
/// cross-stage ordering.
struct TreeActivationAdapter<'a, 'services> {
    host: &'a mut LayerTreeHostImpl,
    context: &'a mut HostImplContext<'services>,
}

impl crate::tree_sync::activation::ActivationContext
    for TreeActivationAdapter<'_, '_>
{
    fn trace_source_activation(&mut self) {
        let trace_id = self.host.sync_tree().unwrap().trace_id();
        self.context
            .services
            .TraceActivateSyncTree(&mut || trace_id);
    }

    fn has_pending_tree(&self) -> bool {
        self.host.pending_tree_.is_some()
    }

    fn trace_pending_tree_activated(&mut self) {
        let pending = self.host.pending_tree_.as_ref().unwrap();
        self.context
            .services
            .TracePendingTreeActivated(pending.id, pending.local_surface_id_from_parent());
    }

    fn begin_sync(&mut self) {
        self.host
            .active_tree_
            .as_mut()
            .unwrap()
            .lifecycle()
            .AdvanceTo(LifecycleState::kBeginningSync);
    }

    fn process_pending_ui_resources(&mut self) {
        self.host.WithPendingTree(self.context, |tree, c| {
            tree.ProcessUIResourceRequestQueue(c)
        });
    }

    fn pending_needs_full_tree_sync(&self) -> bool {
        self.host
            .pending_tree_
            .as_ref()
            .unwrap()
            .needs_full_tree_sync()
    }

    fn synchronize_full_tree(&mut self) {
        // Chromium can resolve controller-owned active scrollbars after
        // TreeSynchronizer::SynchronizeTrees because matching LayerImpl
        // pointers remain resident. Rust's ownership transfer also permits a
        // replacement owner for the same logical scrollbar; once the old
        // list is detached its controller lookup can no longer resolve that
        // pointer. Preserve compositor-only opacity while the old active
        // owner is still addressable. The canonical post-sync call remains
        // below and covers the ordinary/reused-owner path.
        self.host
            .PushScrollbarOpacitiesFromActiveToPending(self.context);
        self.host
            .WithActiveAndPendingTrees(self.context, |active, pending, c| {
                TreeSynchronizer::SynchronizeTreesFromPending(pending, active, c);
                active.set_needs_full_tree_sync(true);
            });
    }

    fn push_scrollbar_opacities(&mut self) {
        self.host
            .PushScrollbarOpacitiesFromActiveToPending(self.context);
    }

    fn push_property_trees(&mut self) {
        self.host
            .WithActiveAndPendingTrees(self.context, |active, pending, c| {
                pending.PushPropertyTreesTo(active, c)
            });
    }

    fn mark_property_trees_synced(&mut self) {
        self.host
            .active_tree_
            .as_mut()
            .unwrap()
            .lifecycle()
            .AdvanceTo(LifecycleState::kSyncedPropertyTrees);
    }

    fn push_layer_properties(&mut self) {
        self.host
            .WithActiveAndPendingTrees(self.context, |active, pending, c| {
                TreeSynchronizer::PushLayerPropertiesFromPending(pending, active, c);
            });
    }

    fn mark_layer_properties_synced(&mut self) {
        self.host
            .active_tree_
            .as_mut()
            .unwrap()
            .lifecycle()
            .AdvanceTo(LifecycleState::kSyncedLayerProperties);
    }

    fn push_tree_properties(&mut self) {
        self.host
            .WithActiveAndPendingTrees(self.context, |active, pending, c| {
                pending.PushPropertiesTo(active, c)
            });
    }

    fn reset_pending_change_tracking(&mut self) {
        if !self.host.pending_tree_.as_ref().unwrap().LayerListIsEmpty() {
            self.host
                .pending_tree_
                .as_mut()
                .unwrap()
                .property_trees_mut()
                .ResetAllChangeTracking();
        }
    }

    fn finish_sync(&mut self) {
        self.host
            .active_tree_
            .as_mut()
            .unwrap()
            .lifecycle()
            .AdvanceTo(LifecycleState::kNotSyncing);
    }

    fn recycle_pending_tree(&mut self) {
        debug_assert!(self.host.recycle_tree_.is_none());
        std::mem::swap(&mut self.host.pending_tree_, &mut self.host.recycle_tree_);
    }

    fn promote_scroll_timelines(&mut self) {
        self.context
            .services
            .PromoteScrollTimelinesPendingToActive(&mut self.host.mutator_host_);
    }

    fn activate_animations(&mut self) {
        self.host.ActivateAnimations(self.context);
    }

    fn activate_image_state(&mut self) {
        self.host.ActivateStateForImages(self.context);
    }

    fn process_active_ui_resources(&mut self) {
        self.host.WithActiveTree(self.context, |tree, c| {
            tree.ProcessUIResourceRequestQueue(c)
        });
    }

    fn update_viewport_container_sizes(&mut self) {
        self.host
            .WithActiveTree(self.context, |tree, c| tree.UpdateViewportContainerSizes(c));
    }

    fn clamp_viewport_scroll_offsets(&mut self) {
        self.host.WithActiveTree(self.context, |tree, c| {
            if let Some(inner) = tree.InnerViewportScrollNode().map(|node| node.id) {
                tree.ClampScrollNodeToMaxScrollOffset(inner, c);
                debug_assert!(tree.OuterViewportScrollNode().is_some());
                let outer = tree.OuterViewportScrollNode().unwrap().id;
                tree.ClampScrollNodeToMaxScrollOffset(outer, c);
            }
        });
    }

    fn active_tree_did_become_active(&mut self) {
        self.host
            .WithActiveTree(self.context, |tree, c| tree.DidBecomeActive(c));
    }

    fn renew_tree_priority(&mut self) {
        self.host.RenewTreePriority(self.context);
    }

    fn active_tree_has_picture_layers(&self) -> bool {
        self.host
            .active_tree_
            .as_ref()
            .unwrap()
            .picture_layers()
            .next()
            .is_some()
    }

    fn mark_tile_priorities_modified(&mut self) {
        self.host.DidModifyTilePriorities(false, self.context);
    }

    fn update_screenshot_destination(&mut self) {
        let screenshot_token = self
            .host
            .active_tree_
            .as_mut()
            .unwrap()
            .TakeScreenshotDestinationToken();
        if self.host.GetCurrentLocalSurfaceId(self.context).is_valid() {
            self.host.screenshot_destination_ = screenshot_token;
        } else if !screenshot_token.is_empty() {
            self.context.services.InvalidPreviousSurfaceScreenshot();
        }
    }

    fn update_child_local_surface_id(&mut self) {
        self.host.UpdateChildLocalSurfaceId(self.context);
    }

    fn notify_can_draw_state_changed(&mut self) {
        let can_draw = self.host.CanDraw(self.context);
        self.context
            .services
            .OnCanDrawStateChanged(self.host.delegate_, can_draw);
    }

    fn delegate_did_activate(&mut self) {
        self.context
            .services
            .DelegateDidActivateSyncTree(self.host.delegate_);
    }

    fn run_tree_activation_callback(&mut self) {
        if let Some(callback) = self.host.tree_activation_callback_.as_ref() {
            self.context.services.RunTreeActivationCallback(callback);
        }
    }

    fn start_pending_page_scale_animation(&mut self) -> bool {
        let pending = self
            .host
            .active_tree_
            .as_mut()
            .unwrap()
            .TakePendingPageScaleAnimation();
        let Some(animation) = pending else {
            return false;
        };
        self.host.StartPageScaleAnimation(
            animation.target_offset,
            animation.use_anchor,
            animation.scale,
            animation.duration,
            self.context,
        );
        true
    }

    fn notify_input_tree_activated(&mut self) {
        self.host.WithInputHandler(self.context, |input, host| {
            if let Some(input) = input {
                input.DidActivatePendingTree(host);
            }
        });
    }

    fn should_flush_display_tree(&self) -> bool {
        self.host.layer_context_.is_some()
            && !self.host.visible_
            && self
                .host
                .settings_
                .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
    }

    fn flush_display_tree(&mut self) {
        self.host.FlushDisplayTree(self.context);
    }

    fn verbose_log_activated_tree(&mut self) {
        self.context
            .services
            .VerboseLogActivatedTree(self.host.active_tree_.as_ref().unwrap());
    }
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:3932-3944.
    pub fn DidLoseLayerTreeFrameSink(&mut self, context: &mut HostImplContext<'_>) {
        if !self.has_valid_layer_tree_frame_sink_ {
            return;
        }
        self.has_valid_layer_tree_frame_sink_ = false;
        context
            .services
            .DelegateDidLoseLayerTreeFrameSink(self.delegate_);
        context
            .services
            .LagTrackingClear(&mut self.lag_tracking_manager_);
        context
            .services
            .FrameSorterReset(&mut self.frame_sorter_, false);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3946-3948.
    pub fn OnlyExpandTopControlsAtPageTop(&self) -> bool {
        self.active_tree_
            .as_ref()
            .unwrap()
            .only_expand_top_controls_at_page_top()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3950-3952.
    pub fn HaveRootScrollNode(&self) -> bool {
        self.InnerViewportScrollNode().is_some()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3954-3958.
    // Existing owner SetNeedsCommit/SetNeedsCommitWithReason share the source body.
    // Source: cc/trees/layer_tree_host_impl.cc:3960-3962.
    pub fn CurrentFrameInterval(&self) -> TimeDelta {
        self.CurrentBeginFrameInterval()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3964-3966.
    pub fn InnerViewportScrollNode(&self) -> Option<&ScrollNode> {
        self.active_tree_
            .as_ref()
            .unwrap()
            .InnerViewportScrollNode()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3968-3970.
    pub fn OuterViewportScrollNode(&self) -> Option<&ScrollNode> {
        self.active_tree_
            .as_ref()
            .unwrap()
            .OuterViewportScrollNode()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3972-3974.
    pub fn CurrentlyScrollingNodeMutable(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) -> Option<&mut ScrollNode> {
        self.WithActiveTree(context, |tree, c| tree.CurrentlyScrollingNodeMutable(c))
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3976-3978.
    pub fn CurrentlyScrollingNode(&self) -> Option<&ScrollNode> {
        self.active_tree_.as_ref().unwrap().CurrentlyScrollingNode()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3980-3985.
    // IsPinchGestureActive is already implemented by the canonical owner.
    // Source: cc/trees/layer_tree_host_impl.cc:3987-3992.
    pub fn GetActivelyScrollingType(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) -> ActivelyScrollingType {
        if self.input_delegate_.is_none() {
            return ActivelyScrollingType::kNone;
        }
        self.WithInputHandler(context, |input, host| {
            input.unwrap().GetActivelyScrollingType(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3994-4005.
    pub fn IsHandlingInteraction(&mut self, context: &mut HostImplContext<'_>) -> bool {
        if self.settings_.trees_in_viz_in_viz_process {
            return self.is_handling_interaction_from_client_;
        }
        if self.input_delegate_.is_some() {
            return self.GetActivelyScrollingType(context) != ActivelyScrollingType::kNone
                || self
                    .input_delegate_
                    .as_ref()
                    .unwrap()
                    .IsHandlingTouchSequence();
        }
        false
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4007-4009.
    pub fn IsCurrentScrollMainRepainted(&mut self, context: &mut HostImplContext<'_>) -> bool {
        if self.input_delegate_.is_none() {
            return false;
        }
        self.WithInputHandler(context, |input, host| {
            input.unwrap().IsCurrentScrollMainRepainted(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4011-4016.
    pub fn SetExternalPinchGestureActive(&mut self, active: bool) {
        debug_assert!(self.input_delegate_.is_some() || !active);
        if let Some(input) = self.input_delegate_.as_mut() {
            input.set_external_pinch_gesture_active(active);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4018-4049.
    pub fn PushScrollbarOpacitiesFromActiveToPending(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) {
        if self.active_tree_.is_none() {
            return;
        }
        self.WithScrollbarOpacityTrees(context, |controllers, client, pending| {
            use crate::tree_sync::scrollbar_opacity_sync::ScrollbarOpacityCandidate;
            // The once-with projection is consumed inside the Tree package's
            // trace interval, so controller traversal and node lookups are
            // attributed to Tree while resident ownership stays in the facade.
            let candidates = std::iter::once_with(|| {
                let mut candidates = Vec::new();
                for controller in controllers.values() {
                    for scrollbar in controller.as_ref().unwrap().Scrollbars(client) {
                        let element_id = client.Scrollbar_element_id(&scrollbar);
                        let Some(source) = client
                            .ActivePropertyTrees()
                            .effect_tree()
                            .FindNodeFromElementId(element_id)
                        else {
                            candidates.push(ScrollbarOpacityCandidate::MissingSource);
                            continue;
                        };
                        let source_opacity = source.opacity;
                        let Some(target) = pending
                            .property_trees()
                            .effect_tree()
                            .FindNodeFromElementId(element_id)
                        else {
                            candidates.push(ScrollbarOpacityCandidate::MissingTarget);
                            continue;
                        };
                        candidates.push(ScrollbarOpacityCandidate::Present {
                            element_id,
                            source_opacity,
                            target_opacity: target.opacity,
                        });
                    }
                }
                candidates
            })
            .flatten();
            let plan =
                crate::tree_sync::scrollbar_opacity_sync::PlanScrollbarOpacitySync(candidates);
            for update in plan.updates {
                let target = pending
                    .property_trees_mut()
                    .effect_tree_mutable()
                    .MutableFindNodeFromElementId(update.element_id)
                    .expect("planned pending effect node");
                target.opacity = update.opacity;
                pending
                    .property_trees_mut()
                    .effect_tree_mutable()
                    .set_needs_update(true);
            }
        });
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4051-4197.
    pub fn ActivateSyncTree(&mut self, context: &mut HostImplContext<'_>) {
        crate::tree_sync::activation::ActivateSyncTree(&mut TreeActivationAdapter {
            host: self,
            context,
        });
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4199-4204.
    pub fn ActivateStateForImages(&mut self, context: &mut HostImplContext<'_>) {
        assert!(!self.settings_.trees_in_viz_in_viz_process);
        assert!(self.image_animation_controller_.is_some());
        self.WithImageAnimationController(context, |controller, client| {
            controller.unwrap().DidActivate(client)
        });
        crate::runtime::host_types::ResidentTileDidActivate(&mut self.tile_manager_, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4206-4266.
    pub fn SetVisible(&mut self, visible: bool, context: &mut HostImplContext<'_>) {
        debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
        if self.visible_ == visible {
            return;
        }
        self.visible_ = visible;
        if !self.visible_ {
            context
                .services
                .FrameSorterReset(&mut self.frame_sorter_, false);
            drop(self.active_tree_.as_mut().unwrap().TakeEventsMetrics());
            drop(
                self.active_tree_
                    .as_mut()
                    .unwrap()
                    .TakeRasterEventsMetrics(),
            );
            context
                .services
                .TakeSavedEventsMetrics(&mut self.events_metrics_manager_);
            if let Some(pending) = self.pending_tree_.as_mut() {
                drop(pending.TakeEventsMetrics());
                drop(pending.TakeRasterEventsMetrics());
            }
        }
        context.services.ReportingSetVisible(
            self.compositor_frame_reporting_controller_
                .as_deref_mut()
                .unwrap(),
            self.visible_,
        );
        DidVisibilityChange(context.services, self.owner_id_.0, self.visible_);
        if !self.settings_.trees_in_viz_in_viz_process {
            let policy = self.ActualManagedMemoryPolicy(context);
            self.UpdateTileManagerMemoryPolicy(policy, context);
        }
        if self.visible_ {
            self.SetRequiresHighResToDraw();
            if !self.active_tree_.as_ref().unwrap().LayerListIsEmpty() {
                self.SetFullViewportDamage(context);
                self.SetNeedsRedraw(false, false, context);
            }
        } else if !self.settings_.trees_in_viz_in_viz_process {
            self.EvictAllUIResources(context);
            self.PrepareTiles(context);
            crate::runtime::host_types::UnlockResidentTileImages(&mut self.tile_manager_, context);
        }
        if self.layer_context_.is_some() {
            if self
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures())
                && !visible
            {
                self.FlushDisplayTree(context);
            }
            context
                .services
                .LayerContextSetVisible(self.layer_context_.as_deref_mut().unwrap(), visible);
        }
        self.active_tree_.as_mut().unwrap().SetVisible(visible);
        context
            .services
            .ResourceProviderSetVisible(self.resource_provider_.as_deref_mut().unwrap(), visible);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4268-4272,4274-4290,4292-4305.
    // SetNeedsOneBeginImplFrame, SetNeedsRedraw, ActualManagedMemoryPolicy are
    // already integrated by scheduler, including their exact source decisions.
    // Source: cc/trees/layer_tree_host_impl.cc:4307-4317.
    pub fn ReleaseTreeResources(&mut self, context: &mut HostImplContext<'_>) {
        self.WithActiveTree(context, |tree, c| tree.ReleaseResources(c));
        if self.pending_tree_.is_some() {
            self.WithPendingTree(context, |tree, c| tree.ReleaseResources(c));
        }
        if self.recycle_tree_.is_some() {
            self.WithRecycleTree(context, |tree, c| tree.ReleaseResources(c));
        }
        self.EvictAllUIResources(context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4319-4335.
    pub fn ReleaseTileResources(&mut self, context: &mut HostImplContext<'_>) {
        if self.settings_.trees_in_viz_in_viz_process {
            return;
        }
        self.WithActiveTree(context, |tree, c| tree.ReleaseTileResources(c));
        if self.pending_tree_.is_some() {
            self.WithPendingTree(context, |tree, c| tree.ReleaseTileResources(c));
        }
        if self.recycle_tree_.is_some() {
            self.WithRecycleTree(context, |tree, c| tree.ReleaseTileResources(c));
        }
        self.active_tree_
            .as_mut()
            .unwrap()
            .set_needs_update_draw_properties();
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4337-4349.
    pub fn RecreateTileResources(&mut self, context: &mut HostImplContext<'_>) {
        if self.settings_.trees_in_viz_in_viz_process {
            return;
        }
        self.WithActiveTree(context, |tree, c| tree.RecreateTileResources(c));
        if self.pending_tree_.is_some() {
            self.WithPendingTree(context, |tree, c| tree.RecreateTileResources(c));
        }
        if self.recycle_tree_.is_some() {
            self.WithRecycleTree(context, |tree, c| tree.RecreateTileResources(c));
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4351-4382.
    pub fn CreateTileManagerResources(&mut self, context: &mut HostImplContext<'_>) {
        debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
        let sink = self.layer_tree_frame_sink_.unwrap();
        let worker = context.services.FrameSinkWorkerContextProvider(sink);
        let provider = context.services.ImageDecodeContextProvider(worker);
        self.image_decode_cache_holder_ = Some(Box::new(ImageDecodeCacheHolder::new(
            context.services.ImageDecodeFactory(),
            &self.raster_caps_,
            provider,
            self.settings_.decoded_image_working_set_budget_bytes,
            context
                .services
                .ImageDecodeDarkModeFilter(self.dark_mode_filter_),
        )));
        if self.raster_caps_.use_gpu_rasterization {
            let worker = context
                .services
                .FrameSinkWorkerContextProvider(sink)
                .unwrap();
            self.pending_raster_queries_ = Some(context.services.CreateRasterQueryQueue(worker));
        }
        self.raster_buffer_provider_ = Some(self.CreateRasterBufferProvider(context));
        if self.is_synchronous_single_threaded_ {
            debug_assert!(self.single_thread_synchronous_task_graph_runner_.is_none());
            self.single_thread_synchronous_task_graph_runner_ =
                Some(context.services.CreateSynchronousTaskGraphRunner());
        }
        crate::cc::trees::layer_tree_host_impl::ConfigureCpuTileManagerResources(self, context);
        crate::runtime::host_types::SetResidentCheckerDisabled(
            &mut self.tile_manager_,
            self.settings_.only_checker_images_with_gpu_raster
                && !self.raster_caps_.use_gpu_rasterization,
            context,
        );
        let policy = self.ActualManagedMemoryPolicy(context);
        self.UpdateTileManagerMemoryPolicy(policy, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4384-4430.
    pub fn CreateRasterBufferProvider(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider> {
        debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
        #[cfg(debug_assertions)]
        debug_assert_ne!(self.GetTaskRunner(context).0, 0);
        let sink = self.layer_tree_frame_sink_.unwrap();
        let compositor = context.services.FrameSinkContextProvider(sink);
        let Some(compositor) = compositor else {
            let interface = context.services.FrameSinkSharedImageInterface(sink);
            return context
                .services
                .CreateZeroCopyRasterBufferProvider(interface, true);
        };
        let worker = context.services.FrameSinkWorkerContextProvider(sink);
        if self.raster_caps_.use_gpu_rasterization {
            debug_assert!(worker.is_some());
            let worker = worker.unwrap();
            let interface = context.services.ContextProviderSharedImageInterface(worker);
            return context.services.CreateGpuRasterBufferProvider(
                interface,
                compositor,
                worker,
                self.raster_caps_.tile_overlay_candidate,
                self.settings_.max_gpu_raster_tile_size,
                self.pending_raster_queries_.as_deref(),
            );
        }
        let mut use_zero_copy = self.settings_.use_zero_copy;
        if !use_zero_copy && worker.is_none() {
            context.services.MissingWorkerContextForcingZeroCopy();
            use_zero_copy = true;
        }
        if use_zero_copy {
            let interface = context
                .services
                .ContextProviderSharedImageInterface(compositor);
            return context
                .services
                .CreateZeroCopyRasterBufferProvider(interface, false);
        }
        let worker = worker.unwrap();
        let interface = context.services.ContextProviderSharedImageInterface(worker);
        let task_runner = self.GetTaskRunner(context);
        context.services.CreateOneCopyRasterBufferProvider(
            interface,
            task_runner,
            compositor,
            worker,
            self.settings_.use_partial_raster,
            self.settings_.max_staging_buffer_usage_in_bytes,
            self.raster_caps_.tile_overlay_candidate,
        )
    }
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:530-535.
    pub fn DidMouseEnterNonViewportScroller(
        &mut self,
        element_id: ElementId,
        context: &mut HostImplContext<'_>,
    ) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidMouseEnterNonViewportScroller(
                host, element_id,
            )
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:537-541.
    pub fn DidMouseLeave(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::DidMouseLeave(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:548-556.
    pub fn UpdateBrowserControlsState(
        &mut self,
        constraints: crate::cc::input::browser_controls_state::BrowserControlsState,
        current: crate::cc::input::browser_controls_state::BrowserControlsState,
        animate: bool,
        offset_tag_modifications:Option<&crate::cc::input::browser_controls_offset_tag_modifications::BrowserControlsOffsetTagModifications>,
        context: &mut HostImplContext<'_>,
    ) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::UpdateBrowserControlsState(
                host,
                constraints,
                current,
                animate,
                offset_tag_modifications,
            )
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:843-845.
    pub fn Animate(&mut self, context: &mut HostImplContext<'_>) {
        self.AnimateInternal(context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:847-875.
    fn AnimateInternal(&mut self, context: &mut HostImplContext<'_>) {
        debug_assert!(context.services.IsImplThread(self.task_runner_provider_));
        let monotonic_time = self.CurrentBeginFrameArgs().frame_time;
        let mut did_animate = false;
        // TODO(bokan): This should return did_animate, see the source TODO in
        // ElasticOverscrollController::Animate, crbug.com/551138.
        self.WithInputHandler(context, |input, runtime| {
            if let Some(input) = input {
                input.TickAnimations(runtime, monotonic_time);
            }
        });
        did_animate |= self.AnimatePageScale(monotonic_time, context);
        did_animate |= self.AnimateLayers(monotonic_time, true, context);
        did_animate |= self.AnimateScrollbars(monotonic_time, context);
        did_animate |= self.AnimateBrowserControls(monotonic_time, context);
        if did_animate {
            if self.input_delegate_.is_some() {
                self.WithInputHandler(context, |input, host| {
                    input.unwrap().RootLayerStateMayHaveChanged(host)
                });
            }
            self.SetNeedsRedraw(true, false, context);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:877-903.
    pub fn PrepareTiles(&mut self, context: &mut HostImplContext<'_>) -> bool {
        context
            .services
            .TraceHostImplAEvent("LayerTreeHostImpl::PrepareTiles");
        debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
        if self.active_tree_.is_some() {
            self.tile_priorities_dirty_ |=
                self.WithActiveTree(context, |tree, c| tree.UpdateTiles(c));
        }
        if self.pending_tree_.is_some() {
            self.tile_priorities_dirty_ |=
                self.WithPendingTree(context, |tree, c| tree.UpdateTiles(c));
        }
        if !self.tile_priorities_dirty_ {
            return false;
        }
        if let Some(active) = self.active_tree_.as_ref() {
            let viewport = active.GetDeviceViewportWithExternal(self.external_viewport_);
            self.global_tile_state_
                .set_viewport_size(Size::new(viewport.width, viewport.height));
        }
        let did_prepare_tiles = crate::runtime::host_types::PrepareResidentTiles(self, context);
        if did_prepare_tiles {
            self.tile_priorities_dirty_ = false;
        }
        if let Some(sync) = self.sync_tree() {
            let source_frame = sync.source_frame_number();
            crate::runtime::host_types::SetResidentTileSyncFrame(&mut self.tile_manager_, source_frame, context);
        }
        context.services.DelegateDidPrepareTiles(self.delegate_);
        did_prepare_tiles
    }
    // Source: cc/trees/layer_tree_host_impl.cc:905-941.
    pub fn StartPageScaleAnimation(
        &mut self,
        target_offset: Point,
        anchor_point: bool,
        page_scale: f32,
        duration: TimeDelta,
        context: &mut HostImplContext<'_>,
    ) {
        StartPageScaleAnimationForHost(
            self.active_tree_.as_mut().unwrap(),
            &mut self.page_scale_animation_,
            &self.settings_,
            self.delegate_,
            &self.latency_info_swap_promise_monitor_,
            &mut self.events_metrics_manager_,
            target_offset,
            anchor_point,
            page_scale,
            duration,
            context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:943-945.
    pub fn SetNeedsAnimateInput(&mut self, context: &mut HostImplContext<'_>) {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::SetNeedsAnimateInput(host)
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:947-951.
    pub fn CreateLatencyInfoSwapPromiseMonitor(
        &mut self,
        latency: Option<&mut crate::runtime::input::LatencyInfo>,
        context: &mut HostImplContext<'_>,
    ) -> Option<Box<dyn crate::runtime::input::LatencyInfoSwapPromiseMonitor>> {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::CreateLatencyInfoSwapPromiseMonitor(
                host, latency,
            )
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:953-957.
    pub fn GetScopedEventMetricsMonitor(
        &mut self,
        done_callback: crate::runtime::input::EventMetricsDoneCallback,
        context: &mut HostImplContext<'_>,
    ) -> Option<Box<dyn crate::runtime::input::EventMetricsScopedMonitor>> {
        self.WithInputRuntime(context, |host| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::GetScopedEventMetricsMonitor(
                host,
                done_callback,
            )
        })
    }
}

impl HostImplRuntimeCore<'_> {
    pub fn reborrow(&mut self) -> HostImplRuntimeCore<'_> {
        HostImplRuntimeCore {
            weak_factory_: &mut *self.weak_factory_,
            unbounded_local_surface_id_: &mut *self.unbounded_local_surface_id_,
            unbounded_frame_sink_id_: &mut *self.unbounded_frame_sink_id_,
            unbounded_frame_sink_handler_: &mut *self.unbounded_frame_sink_handler_,
            dump_compositor_frame_end_: &mut *self.dump_compositor_frame_end_,
            dump_compositor_frame_begin_: &mut *self.dump_compositor_frame_begin_,
            dump_compositor_frame_: &mut *self.dump_compositor_frame_,
            tracked_element_rects_from_client_: &mut *self.tracked_element_rects_from_client_,
            is_handling_interaction_from_client_: &mut *self.is_handling_interaction_from_client_,
            send_frame_token_to_embedder_: &mut *self.send_frame_token_to_embedder_,
            previously_visible_scrollable_elements_: &mut *self
                .previously_visible_scrollable_elements_,
            new_local_surface_id_expected_: &mut *self.new_local_surface_id_expected_,
            last_draw_active_tree_begin_frame_args_: &mut *self
                .last_draw_active_tree_begin_frame_args_,
            view_transition_content_rects_: &mut *self.view_transition_content_rects_,
            pending_invalidation_raster_inducing_scrolls_: &mut *self
                .pending_invalidation_raster_inducing_scrolls_,
            begin_frame_time_delta_: &mut *self.begin_frame_time_delta_,
            frame_max_scroll_delta_: &mut *self.frame_max_scroll_delta_,
            top_controls_visible_height_: &mut *self.top_controls_visible_height_,
            screenshot_destination_: &mut *self.screenshot_destination_,
            downsample_metrics_: &mut *self.downsample_metrics_,
            throttle_decider_: &mut *self.throttle_decider_,
            contains_srgb_cache_: &mut *self.contains_srgb_cache_,
            has_observed_first_scroll_delay_: &mut *self.has_observed_first_scroll_delay_,
            has_non_fling_input_since_last_frame_: &mut *self.has_non_fling_input_since_last_frame_,
            has_input_resetter_: &mut *self.has_input_resetter_,
            has_input_for_frame_interval_: &mut *self.has_input_for_frame_interval_,
            events_metrics_manager_: &mut *self.events_metrics_manager_,
            lag_tracking_manager_: &mut *self.lag_tracking_manager_,
            paint_worklet_tracker_: &mut *self.paint_worklet_tracker_,
            #[cfg(debug_assertions)]
            doing_sync_draw_: &mut *self.doing_sync_draw_,
            pending_tree_fully_painted_: &mut *self.pending_tree_fully_painted_,
            paint_worklet_painter_: &mut *self.paint_worklet_painter_,
            frame_trackers_: &mut *self.frame_trackers_,
            compositor_frame_reporting_controller_: &mut *self
                .compositor_frame_reporting_controller_,
            frame_sorter_: &mut *self.frame_sorter_,
            presentation_time_callbacks_: &mut *self.presentation_time_callbacks_,
            last_vertical_scroll_direction_: &mut *self.last_vertical_scroll_direction_,
            current_local_surface_id_from_client_: &mut *self.current_local_surface_id_from_client_,
            child_local_surface_id_allocator_: &mut *self.child_local_surface_id_allocator_,
            evicted_local_surface_id_: &mut *self.evicted_local_surface_id_,
            target_local_surface_id_: &mut *self.target_local_surface_id_,
            last_draw_render_frame_metadata_: &mut *self.last_draw_render_frame_metadata_,
            last_draw_referenced_surfaces_: &mut *self.last_draw_referenced_surfaces_,
            last_draw_local_surface_id_: &mut *self.last_draw_local_surface_id_,
            next_frame_token_from_client_: &mut *self.next_frame_token_from_client_,
            next_frame_token_: &mut *self.next_frame_token_,
            render_frame_metadata_observer_: &mut *self.render_frame_metadata_observer_,
            impl_thread_phase_: &mut *self.impl_thread_phase_,
            completed_image_decode_requests_: &mut *self.completed_image_decode_requests_,
            may_throttle_if_undrawn_frames_: &mut *self.may_throttle_if_undrawn_frames_,
            prefers_reduced_motion_: &mut *self.prefers_reduced_motion_,
            is_viewport_mobile_optimized_: &mut *self.is_viewport_mobile_optimized_,
            visual_device_viewport_size_: &mut *self.visual_device_viewport_size_,
            consecutive_frame_with_damage_count_: &mut *self.consecutive_frame_with_damage_count_,
            prioritize_new_content_due_to_checkerboarding_: &mut *self
                .prioritize_new_content_due_to_checkerboarding_,
            has_valid_layer_tree_frame_sink_: &mut *self.has_valid_layer_tree_frame_sink_,
            is_likely_to_require_a_draw_: &mut *self.is_likely_to_require_a_draw_,
            requires_high_res_to_draw_: &mut *self.requires_high_res_to_draw_,
            latency_info_swap_promise_monitor_: &mut *self.latency_info_swap_promise_monitor_,
            id_: &mut *self.id_,
            task_graph_runner_: &mut *self.task_graph_runner_,
            tree_activation_callback_: &mut *self.tree_activation_callback_,
            single_thread_synchronous_task_graph_runner_: &mut *self
                .single_thread_synchronous_task_graph_runner_,
            micro_benchmark_controller_: &mut *self.micro_benchmark_controller_,
            rendering_stats_instrumentation_: &mut *self.rendering_stats_instrumentation_,
            flashed_scrollbars_: &mut *self.flashed_scrollbars_,
            dark_mode_filter_: &mut *self.dark_mode_filter_,
            video_frame_controllers_: &mut *self.video_frame_controllers_,
            mutator_events_: &mut *self.mutator_events_,
            mutator_host_: &mut *self.mutator_host_,
            total_invalidated_area_: &mut *self.total_invalidated_area_,
            root_layer_damage_rect_: &mut *self.root_layer_damage_rect_,
            viewport_damage_rect_: &mut *self.viewport_damage_rect_,
            resourceless_software_draw_: &mut *self.resourceless_software_draw_,
            viewport_rect_for_tile_priority_: &mut *self.viewport_rect_for_tile_priority_,
            external_viewport_: &mut *self.external_viewport_,
            external_transform_: &mut *self.external_transform_,
            max_memory_needed_bytes_: &mut *self.max_memory_needed_bytes_,
            debug_rect_history_: &mut *self.debug_rect_history_,
            memory_history_: &mut *self.memory_history_,
            page_scale_animation_: &mut *self.page_scale_animation_,
            tile_manager_: &mut *self.tile_manager_,
            cached_managed_memory_policy_: &mut *self.cached_managed_memory_policy_,
            visible_: &mut *self.visible_,
            debug_state_: &mut *self.debug_state_,
            tile_priorities_dirty_: &mut *self.tile_priorities_dirty_,
            swap_promises_for_main_thread_scroll_update_: &mut *self
                .swap_promises_for_main_thread_scroll_update_,
            accumulated_scroll_deltas_by_element_id_: &mut *self
                .accumulated_scroll_deltas_by_element_id_,
            scroll_accumulated_this_frame_: &mut *self.scroll_accumulated_this_frame_,
            global_tile_state_: &mut *self.global_tile_state_,
            image_decode_cache_holder_: &mut *self.image_decode_cache_holder_,
            pending_raster_queries_: &mut *self.pending_raster_queries_,
            resource_pool_: &mut *self.resource_pool_,
            raster_buffer_provider_: &mut *self.raster_buffer_provider_,
            raster_caps_: &mut *self.raster_caps_,
            worker_context_visibility_: &mut *self.worker_context_visibility_,
            compositor_context_visibility_: &mut *self.compositor_context_visibility_,
            layer_context_: &mut *self.layer_context_,
            layer_tree_frame_sink_: &mut *self.layer_tree_frame_sink_,
            ui_resource_changes_: &mut *self.ui_resource_changes_,
            evicted_ui_resources_: &mut *self.evicted_ui_resources_,
            deleted_ui_resources_: &mut *self.deleted_ui_resources_,
            ui_resource_map_: &mut *self.ui_resource_map_,
            resource_provider_: &mut *self.resource_provider_,
            is_synchronous_single_threaded_: &mut *self.is_synchronous_single_threaded_,
            settings_: self.settings_,
            current_begin_frame_tracker_: &mut *self.current_begin_frame_tracker_,
            task_runner_provider_: &mut *self.task_runner_provider_,
            scheduling_delegate_: &mut *self.scheduling_delegate_,
            delegate_: &mut *self.delegate_,
            owner_id_: &mut *self.owner_id_,
        }
    }
}

/// A native manager can be owned by the resident slot or explicitly lent back
/// by its current callback. Both variants expose the same live object.
pub enum HostImplControlsSlot<'a> {
    Resident(&'a mut Option<Box<BrowserControlsOffsetManager>>),
    Direct(&'a mut BrowserControlsOffsetManager),
}
impl HostImplControlsSlot<'_> {
    pub fn as_ref(&self) -> Option<&BrowserControlsOffsetManager> {
        match self {
            Self::Resident(slot) => slot.as_deref(),
            Self::Direct(manager) => Some(manager),
        }
    }
    pub fn as_mut(&mut self) -> Option<&mut BrowserControlsOffsetManager> {
        match self {
            Self::Resident(slot) => slot.as_deref_mut(),
            Self::Direct(manager) => Some(manager),
        }
    }
    pub fn reborrow(&mut self) -> HostImplControlsSlot<'_> {
        match self {
            Self::Resident(slot) => HostImplControlsSlot::Resident(&mut **slot),
            Self::Direct(manager) => HostImplControlsSlot::Direct(&mut **manager),
        }
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:3946-3952,3960-3962,4708-4727,4730-4769.
// Rust borrow split: manager callbacks lend the current manager explicitly;
// this client owns only references to its resident siblings and external services.
pub struct HostImplBrowserControlsClient<'a, 'c> {
    pub core: HostImplRuntimeCore<'a>,
    pub active_tree_: HostImplInputTree<'a>,
    pub pending_tree_: HostImplInputTree<'a>,
    pub recycle_tree_: HostImplInputTree<'a>,
    pub scrollbar_animation_controllers_:
        &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    pub image_animation_controller_: &'a mut Option<Box<ImageAnimationController>>,
    pub context: &'a mut HostImplContext<'c>,
}
impl HostImplBrowserControlsClient<'_, '_> {
    fn WithTreeAndManager<SkRegion>(
        &mut self,
        pending: bool,
        manager: &mut BrowserControlsOffsetManager,
        callback: impl FnOnce(&mut LayerTreeImpl, &mut HostImplMutationFacade<'_, '_>) -> SkRegion,
    ) -> SkRegion {
        let (tree, active, pending) = if pending {
            let tree = self.pending_tree_.as_mut().expect("source pending tree");
            let id = tree.id;
            (
                tree,
                self.active_tree_.as_host_slot(),
                HostImplTreeSlot::Reserved(id),
            )
        } else {
            let tree = self.active_tree_.as_mut().expect("source active tree");
            let id = tree.id;
            (
                tree,
                HostImplTreeSlot::Reserved(id),
                self.pending_tree_.as_host_slot(),
            )
        };
        let mut host = HostImplMutationFacade {
            core: self.core.reborrow(),
            active_tree_: active,
            pending_tree_: pending,
            recycle_tree_: self.recycle_tree_.as_host_slot(),
            browser_controls_offset_manager_: HostImplControlsSlot::Direct(manager),
            scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
            image_animation_controller_: &mut *self.image_animation_controller_,
            context: &mut *self.context,
        };
        callback(tree, &mut host)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4708-4717.
    fn DidChangePosition(&mut self, manager: &mut BrowserControlsOffsetManager) {
        self.WithTreeAndManager(false, manager, |tree, c| {
            tree.UpdateViewportContainerSizesWithHost(c)
        });
        if self.pending_tree_.is_some() {
            self.WithTreeAndManager(true, manager, |tree, c| {
                tree.UpdateViewportContainerSizesWithHost(c)
            });
        }
        let redraw_promises = RequestRedrawForHost(
            self.core.settings_,
            *self.core.delegate_,
            self.core.latency_info_swap_promise_monitor_,
            self.core.events_metrics_manager_,
            false,
            false,
            self.context,
        );
        let begin_promises = RequestBeginImplFrameForHost(
            *self.core.delegate_,
            self.core.latency_info_swap_promise_monitor_,
            self.core.events_metrics_manager_,
            self.context,
        );
        let active = self.active_tree_.as_mut().expect("source active tree");
        QueuePinnedLatencyPromisesOnActiveTree(active, redraw_promises);
        QueuePinnedLatencyPromisesOnActiveTree(active, begin_promises);
        SetFullViewportDamageForTree(
            self.active_tree_.as_ref().unwrap(),
            *self.core.external_viewport_,
            self.core.viewport_damage_rect_,
        );
    }
}
impl compositor_input::browser_controls::BrowserControlsReadEnvironment
    for HostImplBrowserControlsClient<'_, '_>
{
    type BeginMainFrameReason =
        crate::runtime::input::BeginMainFrameReason;
    fn OtherBeginMainFrameReason(&self) -> Self::BeginMainFrameReason {
        (|| crate::runtime::input::BeginMainFrameReason::kOther)()
    }
    fn FeatureEnabled(
        &self,
        feature: compositor_input::browser_controls::BrowserControlsFeature,
    ) -> bool {
        self.context.services.BrowserControlsFeatureEnabled(feature)
    }
    fn MonotonicTimeNow(&self) -> TimeTicks {
        self.context.services.MonotonicTimeNow()
    }
}
impl compositor_input::browser_controls::BrowserControlsEnvironment
    for HostImplBrowserControlsClient<'_, '_>
{
    fn EmitDiagnostic(
        &mut self,
        event: compositor_input::browser_controls::BrowserControlsDiagnostic,
    ) {
        self.context.services.EmitBrowserControlsDiagnostic(event);
    }
}

pub struct HostImplBrowserControlsReadClient<'a, 'c> {
    pub active_tree: &'a LayerTreeImpl,
    pub frame_tracker: &'a BeginFrameTracker,
    pub services: &'a (dyn HostImplServices + 'c),
}
impl compositor_input::browser_controls::BrowserControlsReadEnvironment
    for HostImplBrowserControlsReadClient<'_, '_>
{
    type BeginMainFrameReason =
        crate::runtime::input::BeginMainFrameReason;
    fn OtherBeginMainFrameReason(&self) -> Self::BeginMainFrameReason {
        (|| crate::runtime::input::BeginMainFrameReason::kOther)()
    }
    fn FeatureEnabled(
        &self,
        feature: compositor_input::browser_controls::BrowserControlsFeature,
    ) -> bool {
        self.services.BrowserControlsFeatureEnabled(feature)
    }
    fn MonotonicTimeNow(&self) -> TimeTicks {
        self.services.MonotonicTimeNow()
    }
}
impl BrowserControlsOffsetManagerQueries
    for HostImplBrowserControlsReadClient<'_, '_>
{
    fn TopControlsHeight(&self) -> f32 {
        self.active_tree.top_controls_height()
    }
    fn TopControlsMinHeight(&self) -> f32 {
        self.active_tree.top_controls_min_height()
    }
    fn BottomControlsHeight(&self) -> f32 {
        self.active_tree.bottom_controls_height()
    }
    fn BottomControlsMinHeight(&self) -> f32 {
        self.active_tree.bottom_controls_min_height()
    }
    fn CurrentTopControlsShownRatio(&self) -> f32 {
        self.active_tree.top_controls_shown_ratio().Current(true)
    }
    fn CurrentBottomControlsShownRatio(&self) -> f32 {
        self.active_tree.bottom_controls_shown_ratio().Current(true)
    }
    fn ViewportScrollOffset(&self) -> PointF {
        ViewportTotalScrollOffsetForTree(self.active_tree)
    }
    fn MaxViewportScrollOffsetY(&self) -> f32 {
        ViewportMaxUserReachableScrollOffsetYForTree(self.active_tree)
    }
    fn OnlyExpandTopControlsAtPageTop(&self) -> bool {
        self.active_tree.only_expand_top_controls_at_page_top()
    }
    fn HaveRootScrollNode(&self) -> bool {
        self.active_tree.InnerViewportScrollNode().is_some()
    }
    fn CurrentFrameInterval(&self) -> TimeDelta {
        self.frame_tracker.Interval()
    }
    fn DeviceScaleFactor(&self) -> f32 {
        self.active_tree.device_scale_factor()
    }
}
impl HostImplBrowserControlsClient<'_, '_> {
    fn ReadClient(&self) -> HostImplBrowserControlsReadClient<'_, '_> {
        HostImplBrowserControlsReadClient {
            active_tree: self.active_tree_.as_ref().unwrap(),
            frame_tracker: self.core.current_begin_frame_tracker_,
            services: &*self.context.services,
        }
    }
}
impl BrowserControlsOffsetManagerQueries
    for HostImplBrowserControlsClient<'_, '_>
{
    fn TopControlsHeight(&self) -> f32 {
        self.ReadClient().TopControlsHeight()
    }
    fn TopControlsMinHeight(&self) -> f32 {
        self.ReadClient().TopControlsMinHeight()
    }
    fn BottomControlsHeight(&self) -> f32 {
        self.ReadClient().BottomControlsHeight()
    }
    fn BottomControlsMinHeight(&self) -> f32 {
        self.ReadClient().BottomControlsMinHeight()
    }
    fn CurrentTopControlsShownRatio(&self) -> f32 {
        self.ReadClient().CurrentTopControlsShownRatio()
    }
    fn CurrentBottomControlsShownRatio(&self) -> f32 {
        self.ReadClient().CurrentBottomControlsShownRatio()
    }
    fn ViewportScrollOffset(&self) -> PointF {
        self.ReadClient().ViewportScrollOffset()
    }
    fn MaxViewportScrollOffsetY(&self) -> f32 {
        self.ReadClient().MaxViewportScrollOffsetY()
    }
    fn OnlyExpandTopControlsAtPageTop(&self) -> bool {
        self.ReadClient().OnlyExpandTopControlsAtPageTop()
    }
    fn HaveRootScrollNode(&self) -> bool {
        self.ReadClient().HaveRootScrollNode()
    }
    fn CurrentFrameInterval(&self) -> TimeDelta {
        self.ReadClient().CurrentFrameInterval()
    }
    fn DeviceScaleFactor(&self) -> f32 {
        self.ReadClient().DeviceScaleFactor()
    }
}
impl BrowserControlsOffsetManagerClient
    for HostImplBrowserControlsClient<'_, '_>
{
    fn SetCurrentBrowserControlsShownRatio(
        &mut self,
        top_ratio: f32,
        bottom_ratio: f32,
        manager: &mut BrowserControlsOffsetManager,
    ) {
        let changed = self
            .active_tree_
            .as_mut()
            .unwrap()
            .SetCurrentBrowserControlsShownRatioWithRanges(
                top_ratio,
                bottom_ratio,
                || manager.TopControlsShownRatioRange(),
                || manager.BottomControlsShownRatioRange(),
            );
        if changed {
            self.DidChangePosition(manager);
        }
    }
    fn DidChangeBrowserControlsPosition(&mut self, manager: &mut BrowserControlsOffsetManager) {
        self.DidChangePosition(manager);
    }
    fn SetNeedsCommit(&mut self, reason: Self::BeginMainFrameReason) {
        RequestCommitForHost(
            self.core.settings_,
            *self.core.delegate_,
            reason,
            self.context,
        );
    }
}

impl LayerTreeHostImpl {
    pub fn WithBrowserControls<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback:impl FnOnce(&mut BrowserControlsOffsetManager,&mut dyn crate::cc::input::browser_controls_offset_manager_client::BrowserControlsOffsetManagerClient<BeginMainFrameReason=crate::runtime::input::BeginMainFrameReason>)->SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_: _,
            browser_controls_offset_manager_,
            viewport_: _,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let manager = browser_controls_offset_manager_
            .as_deref_mut()
            .expect("source browser controls manager");
        let mut client = HostImplBrowserControlsClient {
            core,
            active_tree_: HostImplInputTree::Slot(active_tree_),
            pending_tree_: HostImplInputTree::Slot(pending_tree_),
            recycle_tree_: HostImplInputTree::Slot(recycle_tree_),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context,
        };
        callback(manager, &mut client)
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:5228-5237.
// Canonical source body shared by direct owner and browser-controls callback.
fn SetFullViewportDamageForTree(
    tree: &LayerTreeImpl,
    external: Rect,
    damage: &mut Rect,
) {
    SetFullViewportDamageForViewport(tree.internal_device_viewport(), external, damage);
}

pub enum HostImplViewportSlot<'a> {
    Resident(&'a mut Option<Box<Viewport>>),
    Direct(&'a mut Viewport),
}
impl HostImplViewportSlot<'_> {
    pub fn as_ref(&self) -> Option<&Viewport> {
        match self {
            Self::Resident(slot) => slot.as_deref(),
            Self::Direct(viewport) => Some(viewport),
        }
    }
    pub fn as_mut(&mut self) -> Option<&mut Viewport> {
        match self {
            Self::Resident(slot) => slot.as_deref_mut(),
            Self::Direct(viewport) => Some(viewport),
        }
    }
}
impl HostImplInputTree<'_> {
    pub fn reborrow(&mut self) -> HostImplInputTree<'_> {
        match self {
            Self::Slot(slot) => HostImplInputTree::Slot(&mut **slot),
            Self::Direct(tree) => HostImplInputTree::Direct(&mut **tree),
        }
    }
}

// Source: cc/layers/viewport.h:109-138; cc/trees/layer_tree_host_impl.h:525-527.
// Rust live-borrow routing. Viewport and InputHandler are excluded; a source
// callback explicitly lends the current Viewport for its nested short call.
pub struct HostImplViewportRuntime<'a, 'c> {
    pub animation_reentry:
        Option<&'a mut dyn layerize_commit::mutator_host::ScrollAnimationReentry>,
    pub core: HostImplRuntimeCore<'a>,
    pub active_tree_: HostImplInputTree<'a>,
    pub pending_tree_: HostImplInputTree<'a>,
    pub recycle_tree_: HostImplInputTree<'a>,
    pub browser_controls_offset_manager_: HostImplControlsSlot<'a>,
    pub scrollbar_animation_controllers_:
        &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    pub image_animation_controller_: &'a mut Option<Box<ImageAnimationController>>,
    pub input_view: Option<crate::cc::input::input_handler::InputHandlerView<'a>>,
    pub context: &'a mut HostImplContext<'c>,
}
impl HostImplViewportRuntime<'_, '_> {
    fn WithInputHost<SkRegion>(
        &mut self,
        viewport: &mut Viewport,
        callback: impl FnOnce(
            &mut HostImplInputFacade<'_>,
            Option<&crate::cc::input::input_handler::InputHandlerView<'_>>,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut host = HostImplInputFacade {
            animation_reentry: self.animation_reentry.as_mut().map(|receiver| {
                &mut **receiver as &mut dyn layerize_commit::mutator_host::ScrollAnimationReentry
            }),
            core: self.core.reborrow(),
            active_tree_: self.active_tree_.reborrow(),
            pending_tree_: self.pending_tree_.reborrow(),
            recycle_tree_: self.recycle_tree_.reborrow(),
            browser_controls_offset_manager_: self.browser_controls_offset_manager_.reborrow(),
            viewport_: HostImplViewportSlot::Direct(viewport),
            scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
            image_animation_controller_: &mut *self.image_animation_controller_,
            context: HostImplContext {
                services: &mut *self.context.services,
            },
        };
        callback(&mut host, self.input_view.as_ref())
    }
}
fn ViewportScrollNodeForTree(
    tree: &LayerTreeImpl,
    node_id: i32,
) -> compositor_input::viewport::ViewportScrollNode {
    let node = tree.property_trees().scroll_tree().Node(node_id);
    compositor_input::viewport::ViewportScrollNode {
        id: node.id,
        element_id: node.element_id,
        container_bounds: node.container_bounds,
        scrolls_inner_viewport: node.scrolls_inner_viewport,
        scrolls_outer_viewport: node.scrolls_outer_viewport,
        user_scrollable_vertical: node.user_scrollable_vertical,
    }
}
fn ViewportTotalScrollOffsetForTree(tree: &LayerTreeImpl) -> PointF {
    let properties = tree.property_trees();
    let scroll = properties.scroll_tree();
    let inner = tree
        .InnerViewportScrollNode()
        .map(|node| scroll.current_scroll_offset(node.element_id, properties.state()));
    let outer = tree
        .OuterViewportScrollNode()
        .map(|node| scroll.current_scroll_offset(node.element_id, properties.state()));
    Viewport::TotalScrollOffsetFromOffsets(inner, outer)
}
fn ViewportMaxUserReachableScrollOffsetYForTree(tree: &LayerTreeImpl) -> f32 {
    let properties = tree.property_trees();
    let (scroll, transforms, state) = properties.scroll_tree_read_context();
    let inner = tree.InnerViewportScrollNode().expect("inner viewport node");
    let inner_max_y = scroll.MaxScrollOffset(inner.id, transforms, state).y();
    let outer = tree.OuterViewportScrollNode().map(|node| {
        (
            node.user_scrollable_vertical,
            scroll.MaxScrollOffset(node.id, transforms, state).y(),
            scroll.current_scroll_offset(node.element_id, state).y(),
        )
    });
    Viewport::MaxUserReachableTotalScrollOffsetYFromOffsets(inner_max_y, outer)
}
impl compositor_input::viewport::ViewportRuntime
    for HostImplViewportRuntime<'_, '_>
{
    fn ActiveTreeId(&self) -> LayerTreeId {
        self.active_tree_.as_ref().expect("source active tree").id
    }
    fn ScrollNode(
        &self,
        id: &compositor_input::input_types::InputScrollNodeId,
    ) -> compositor_input::viewport::ViewportScrollNode {
        let tree = self.active_tree_.as_ref().unwrap();
        assert_eq!(tree.id, id.tree);
        ViewportScrollNodeForTree(tree, id.index)
    }
    fn InnerScrollNode(&self) -> Option<compositor_input::viewport::ViewportScrollNode> {
        let tree = self.active_tree_.as_ref().unwrap();
        tree.InnerViewportScrollNode()
            .map(|node| ViewportScrollNodeForTree(tree, node.id))
    }
    fn OuterScrollNode(&self) -> Option<compositor_input::viewport::ViewportScrollNode> {
        let tree = self.active_tree_.as_ref().unwrap();
        tree.OuterViewportScrollNode()
            .map(|node| ViewportScrollNodeForTree(tree, node.id))
    }
    fn CurrentPageScaleFactor(&self) -> f32 {
        self.active_tree_
            .as_ref()
            .unwrap()
            .current_page_scale_factor_for_tree(true)
    }
    fn PageScaleFactorForScroll(&self) -> f32 {
        self.active_tree_
            .as_ref()
            .unwrap()
            .page_scale_factor_for_scroll_for_tree(true, self.core.settings_.is_for_scalable_page)
    }
    fn MinPageScaleFactor(&self) -> f32 {
        self.active_tree_.as_ref().unwrap().min_page_scale_factor()
    }
    fn CurrentScrollOffset(&self, element: ElementId) -> PointF {
        let tree = self.active_tree_.as_ref().unwrap();
        tree.property_trees()
            .scroll_tree()
            .current_scroll_offset(element, tree.property_trees().state())
    }
    fn MaxScrollOffset(&self, node_id: i32) -> PointF {
        let tree = self.active_tree_.as_ref().unwrap();
        let (scroll, transforms, state) = tree.property_trees().scroll_tree_read_context();
        scroll.MaxScrollOffset(node_id, transforms, state)
    }
    fn CurrentlyScrollingNodeId(&self) -> Option<i32> {
        self.active_tree_
            .as_ref()
            .unwrap()
            .property_trees()
            .scroll_tree()
            .CurrentlyScrollingNode()
            .map(|node| node.id)
    }
    fn FindSnapPosition(
        &self,
        node_id: i32,
        current_position: PointF,
    ) -> Option<compositor_input::scroll_snap_data::SnapPositionData> {
        let tree = self.active_tree_.as_ref().unwrap();
        tree.property_trees()
            .scroll_tree()
            .Node(node_id)
            .snap_container_data
            .as_ref()
            .map(|data| {
                data.FindSnapPosition(
                    &*<dyn compositor_input::snap_selection_strategy::SnapSelectionStrategy>::CreateForTargetElement(
                        current_position,
                    ),
                )
            })
    }
    fn ScrollNodeBy(&mut self, id: i32, delta: &Vector2dF, viewport: &mut Viewport) -> Vector2dF {
        self.WithInputHost(viewport, |host, _| host.ScrollNodeByForViewport(id, delta))
    }
    fn ClampScrollNodeToMaxScrollOffset(&mut self, id: i32, viewport: &mut Viewport) -> Vector2dF {
        self.WithInputHost(viewport, |host, _| host.ClampScrollNodeForViewport(id))
    }
    fn SetPageScaleOnActiveTree(&mut self, scale: f32, viewport: &mut Viewport) {
        self.WithInputHost(viewport, |host, _| host.SetPageScaleForViewport(scale));
    }
    fn ScrollSingleNode(
        &mut self,
        node: compositor_input::input_types::InputScrollNodeId,
        delta: Vector2dF,
        point: Point,
        direct: bool,
        viewport: &mut Viewport,
    ) -> Vector2dF {
        self.WithInputHost(viewport, |host, view| {
            view.expect("source GetInputHandler")
                .ScrollSingleNode(host, &node, delta, point, direct)
        })
    }
    fn CanConsumeDelta(
        &mut self,
        state: &crate::cc::input::scroll_state::ScrollState,
        node: compositor_input::input_types::InputScrollNodeId,
        viewport: &mut Viewport,
    ) -> bool {
        self.WithInputHost(viewport, |host, view| {
            view.expect("source GetInputHandler")
                .CanConsumeDelta(host, state, &node)
        })
    }
    fn ComputeScrollDelta(
        &mut self,
        node: compositor_input::input_types::InputScrollNodeId,
        delta: Vector2dF,
        viewport: &mut Viewport,
    ) -> Vector2dF {
        self.WithInputHost(viewport, |host, view| {
            view.expect("source GetInputHandler")
                .ComputeScrollDelta(host, &node, delta, None)
        })
    }
    fn ScrollAnimationCreate(
        &mut self,
        node: compositor_input::input_types::InputScrollNodeId,
        delta: Vector2dF,
        delay: TimeDelta,
        viewport: &mut Viewport,
    ) {
        self.WithInputHost(viewport, |host, _| {
            crate::cc::trees::layer_tree_host_impl::HostImplInputFacade::ScrollAnimationCreate(
                host, &node, &delta, delay,
            );
        });
    }
    fn ScrollBrowserControls(&mut self, delta: &Vector2dF, inertial: bool) -> Vector2dF {
        let manager = self
            .browser_controls_offset_manager_
            .as_mut()
            .expect("source browser controls manager");
        let mut client = HostImplBrowserControlsClient {
            core: self.core.reborrow(),
            active_tree_: self.active_tree_.reborrow(),
            pending_tree_: self.pending_tree_.reborrow(),
            recycle_tree_: self.recycle_tree_.reborrow(),
            scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
            image_animation_controller_: &mut *self.image_animation_controller_,
            context: &mut *self.context,
        };
        manager.ScrollBy(&mut client, delta, inertial)
    }
    fn ScrollbarsFor(&mut self, id: ElementId) -> Vec<InputLayerId> {
        let tree = self.active_tree_.as_ref().unwrap();
        tree.ScrollbarsFor(id)
            .iter()
            .map(|handle| InputLayerId {
                tree: tree.id,
                id: handle.layer_id,
            })
            .collect()
    }
    fn ScrollbarOrientation(&mut self, layer: &InputLayerId) -> ScrollbarOrientation {
        let tree = self.active_tree_.as_mut().unwrap();
        assert_eq!(layer.tree, tree.id);
        self.context
            .services
            .Layer_Scrollbar_orientation(tree, layer)
    }
    fn ScrollbarBounds(&mut self, layer: &InputLayerId) -> Size {
        let tree = self.active_tree_.as_mut().unwrap();
        assert_eq!(layer.tree, tree.id);
        self.context.services.Layer_Scrollbar_bounds(tree, layer)
    }
    fn StartPageScaleAnimation(
        &mut self,
        target: Point,
        use_anchor: bool,
        scale: f32,
        duration: TimeDelta,
    ) {
        StartPageScaleAnimationForHost(
            self.active_tree_.as_mut().unwrap(),
            self.core.page_scale_animation_,
            self.core.settings_,
            *self.core.delegate_,
            self.core.latency_info_swap_promise_monitor_,
            self.core.events_metrics_manager_,
            target,
            use_anchor,
            scale,
            duration,
            self.context,
        );
    }
}
impl LayerTreeHostImpl {
    fn WithViewport<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(&mut Viewport, &mut compositor_input::viewport::ViewportContext<'_>) -> SkRegion,
    ) -> SkRegion {
        let HostImplRuntimeParts {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            browser_controls_offset_manager_,
            viewport_,
            scrollbar_animation_controllers_,
            image_animation_controller_,
        } = self.BorrowRuntime();
        let view = input_delegate_.as_ref().map(|input| input.View());
        let viewport = viewport_.as_deref_mut().expect("source viewport");
        let mut runtime = HostImplViewportRuntime {
            animation_reentry: None,
            core,
            active_tree_: HostImplInputTree::Slot(active_tree_),
            pending_tree_: HostImplInputTree::Slot(pending_tree_),
            recycle_tree_: HostImplInputTree::Slot(recycle_tree_),
            browser_controls_offset_manager_: HostImplControlsSlot::Resident(
                browser_controls_offset_manager_,
            ),
            scrollbar_animation_controllers_,
            image_animation_controller_,
            input_view: view,
            context,
        };
        let mut c = compositor_input::viewport::ViewportContext {
            runtime: &mut runtime,
        };
        callback(viewport, &mut c)
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:905-941.
// Single canonical body shared by the owner and viewport's temporary client.
fn StartPageScaleAnimationForHost(
    active: &mut LayerTreeImpl,
    animation: &mut Option<Box<PageScaleAnimation>>,
    settings: &LayerTreeSettings,
    delegate: HostImplDelegateId,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    target_offset: Point,
    anchor_point: bool,
    page_scale: f32,
    duration: TimeDelta,
    context: &mut HostImplContext<'_>,
) {
    if active.InnerViewportScrollNode().is_none() {
        return;
    }
    let scroll_total = active.TotalScrollOffset();
    let scrollable_size = active.ScrollableSize();
    let bounds = active.InnerViewportScrollNode().unwrap().container_bounds;
    let viewport_size =
        layerize_commit::geometry::SizeF::new(bounds.width() as f32, bounds.height() as f32);
    if viewport_size.IsEmpty() {
        return;
    }
    // TODO(miletus): Pass in ScrollOffset.
    *animation = Some(PageScaleAnimation::Create(
        &scroll_total,
        active.current_page_scale_factor_for_tree(true),
        &viewport_size,
        &scrollable_size,
    ));
    if anchor_point {
        let anchor = PointF::new(target_offset.x() as f32, target_offset.y() as f32);
        animation
            .as_mut()
            .unwrap()
            .ZoomWithAnchor(&anchor, page_scale, duration.InSecondsF());
    } else {
        let scaled_target_offset = PointF::new(target_offset.x() as f32, target_offset.y() as f32);
        animation.as_mut().unwrap().ZoomTo(
            &scaled_target_offset,
            page_scale,
            duration.InSecondsF(),
        );
    }
    let promises = RequestBeginImplFrameForHost(delegate, monitors, events, context);
    QueuePinnedLatencyPromisesOnActiveTree(active, promises);
    RequestCommitForHost(settings, delegate, (|| crate::runtime::input::BeginMainFrameReason::kOther)(), context);
    context.services.DelegateRenewTreePriority(delegate);
}

use crate::cc::input::browser_controls_offset_manager_client::{
    BrowserControlsOffsetManagerClient, BrowserControlsOffsetManagerQueries,
};

// Source: cc/trees/layer_tree_host_impl.cc:5611-5836,5898-5919,5925-5934.
// A short borrow of only the source UI-resource owner fields. The active tree
// is a readonly native receiver used by CanDraw; no host/tree state is copied.
struct HostImplUIResourceState<'a> {
    settings_: &'a LayerTreeSettings,
    owner_id_: &'a LayerTreeHostId,
    weak_factory_: &'a std::sync::Arc<()>,
    delegate_: &'a HostImplDelegateId,
    has_valid_layer_tree_frame_sink_: &'a bool,
    layer_tree_frame_sink_: &'a Option<HostImplFrameSinkId>,
    raster_caps_: &'a RasterCapabilities,
    resource_provider_: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
    ui_resource_changes_:
        &'a mut UIResourceChangeMap<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    evicted_ui_resources_: &'a mut BTreeSet<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    deleted_ui_resources_:
        &'a mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    ui_resource_map_:
        &'a mut HashMap<crate::cc::trees::layer_tree_impl::services::UIResourceId, UIResourceData>,
    active_tree_: Option<&'a LayerTreeImpl>,
    external_viewport_: &'a Rect,
    evicted_local_surface_id_: &'a compositor_values::surface_id::LocalSurfaceId,
    resourceless_software_draw_: &'a bool,
}
impl<'a> HostImplUIResourceState<'a> {
    fn new(
        core: &'a mut HostImplRuntimeCore<'_>,
        active_tree: Option<&'a LayerTreeImpl>,
    ) -> Self {
        Self {
            settings_: core.settings_,
            owner_id_: core.owner_id_,
            weak_factory_: core.weak_factory_,
            delegate_: core.delegate_,
            has_valid_layer_tree_frame_sink_: core.has_valid_layer_tree_frame_sink_,
            layer_tree_frame_sink_: core.layer_tree_frame_sink_,
            raster_caps_: core.raster_caps_,
            resource_provider_: core.resource_provider_,
            ui_resource_changes_: core.ui_resource_changes_,
            evicted_ui_resources_: core.evicted_ui_resources_,
            deleted_ui_resources_: core.deleted_ui_resources_,
            ui_resource_map_: core.ui_resource_map_,
            active_tree_: active_tree,
            external_viewport_: core.external_viewport_,
            evicted_local_surface_id_: core.evicted_local_surface_id_,
            resourceless_software_draw_: core.resourceless_software_draw_,
        }
    }
    fn ResourceIdForUIResource(
        &self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId {
        self.ui_resource_map_.get(&uid).map_or(
            crate::cc::trees::layer_tree_impl::services::ResourceId::default(),
            |data| data.resource_id_for_export,
        )
    }
    fn CanDraw(&self, context: &HostImplContext<'_>) -> bool {
        CanDrawForHost(
            self.layer_tree_frame_sink_,
            self.resourceless_software_draw_,
            self.active_tree_,
            self.evicted_local_surface_id_,
            self.external_viewport_,
            self.evicted_ui_resources_,
            context.services,
        )
    }

    // Source: cc/trees/layer_tree_host_impl.cc:5611-5805.
    fn CreateUIResource(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        bitmap: &crate::runtime::host_resources::UIBitmap,
        context: &mut HostImplContext<'_>,
    ) {
        context
            .services
            .TraceUIResourceEvent("LayerTreeHostImpl::CreateUIResource");
        debug_assert!(!self.settings_.trees_in_viz_in_viz_process);
        debug_assert!(uid.0 > 0);
        let mut id = self.ResourceIdForUIResource(uid);
        if id != crate::cc::trees::layer_tree_impl::services::ResourceId::default() {
            self.DeleteUIResource(uid, context);
        }
        if !*self.has_valid_layer_tree_frame_sink_ {
            self.evicted_ui_resources_.insert(uid);
            return;
        }
        let format = match bitmap.GetFormat() {
            HostUIBitmapFormat::RGBA8 => self.raster_caps_.ui_rgba_format,
            HostUIBitmapFormat::ETC1 => SinglePlaneFormat::ETC1,
        };
        let source_size = bitmap.GetSize();
        let mut upload_size = bitmap.GetSize();
        let mut scaled = false;
        let color_space = context.services.SRGBColorSpace();
        if source_size.width() > self.raster_caps_.max_texture_size
            || source_size.height() > self.raster_caps_.max_texture_size
        {
            scaled = true;
            let edge = std::cmp::max(source_size.width(), source_size.height());
            let scale = (self.raster_caps_.max_texture_size - 1) as f32 / edge as f32;
            debug_assert!(scale < 1.0);
            upload_size = context.services.ScaleToCeiledSize(source_size, scale);
        }
        let mut client_shared_image: Option<crate::runtime::resources::RasterSharedImage> = None;
        let mut shared_image_usage = HostUISharedImageUsage::DISPLAY_READ;
        let mut shared_mapping: Option<crate::runtime::host_resources::SharedMapping> = None;
        let sink = self
            .layer_tree_frame_sink_
            .expect("source nonnull frame sink");
        // Source: cc/trees/layer_tree_host_impl.cc:5665-5689.
        if context.services.UIResourceContextProviderExists(sink) {
            let supports_scanout = context.services.UIResourceSupportsScanoutSharedImages(sink);
            let overlay_candidate = self.settings_.use_gpu_memory_buffer_resources
                && supports_scanout
                && context.services.CanCreateNativeBufferForFormat(format);
            if overlay_candidate {
                shared_image_usage |= HostUISharedImageUsage::SCANOUT;
            }
        } else {
            debug_assert_eq!(bitmap.GetFormat(), HostUIBitmapFormat::RGBA8);
            shared_image_usage = HostUISharedImageUsage::CPU_WRITE_ONLY;
            assert!(context.services.UIResourceSharedImageInterfaceExists(sink));
            client_shared_image = context
                .services
                .CreateUIResourceSharedImageForSoftwareCompositor(
                    sink,
                    format,
                    upload_size,
                    &color_space,
                    shared_image_usage,
                    "LayerTreeHostUIResourceSoftware",
                );
            assert!(client_shared_image.is_some());
            shared_mapping = Some(
                context
                    .services
                    .MapUIResourceSharedImage(client_shared_image.as_ref().unwrap()),
            );
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5691-5712.
        if !scaled {
            if context.services.UIResourceContextProviderExists(sink) {
                client_shared_image = context.services.CreateUIResourceSharedImage(
                    sink,
                    format,
                    upload_size,
                    &color_space,
                    shared_image_usage,
                    "LayerTreeHostUIResourceBitmap",
                    bitmap.GetPixels(),
                );
                assert!(client_shared_image.is_some());
            } else {
                debug_assert_eq!(bitmap.GetFormat(), HostUIBitmapFormat::RGBA8);
                let src_info = context.services.MakeN32Premul(source_size);
                let dst_info = context.services.MakeN32Premul(upload_size);
                let row_bytes = dst_info.minRowBytes();
                let mut surface = context
                    .services
                    .WrapUIResourcePixels(
                        dst_info,
                        shared_mapping.as_mut().unwrap().GetMemoryForPlane(0),
                        row_bytes,
                    )
                    .expect("source WrapPixels surface");
                surface.getCanvas().writePixels(
                    &src_info,
                    bitmap.GetPixels(),
                    bitmap.row_bytes(),
                    0,
                    0,
                );
            }
        } else {
            // Source: cc/trees/layer_tree_host_impl.cc:5713-5766.
            debug_assert_eq!(bitmap.GetFormat(), HostUIBitmapFormat::RGBA8);
            let canvas_scale_x = upload_size.width() as f32 / source_size.width() as f32;
            let canvas_scale_y = upload_size.height() as f32 / source_size.height() as f32;
            let info = context.services.MakeN32Premul(source_size);
            let mut source_bitmap = context.services.NewUIResourceSourceBitmap();
            source_bitmap.setInfo(info, bitmap.row_bytes());
            source_bitmap.setPixels(bitmap.GetPixels());
            let mut scaled_surface;
            if context.services.UIResourceContextProviderExists(sink) {
                let info = context.services.MakeN32Premul(upload_size);
                scaled_surface = context
                    .services
                    .RasterUIResourceSurface(info)
                    .expect("CHECK scaled_surface: OOM");
            } else {
                let dst_info = context.services.MakeN32Premul(upload_size);
                let row_bytes = dst_info.minRowBytes();
                scaled_surface = context
                    .services
                    .WrapUIResourcePixels(
                        dst_info,
                        shared_mapping.as_mut().unwrap().GetMemoryForPlane(0),
                        row_bytes,
                    )
                    .expect("CHECK scaled_surface: invalid parameters");
            }
            let scaled_canvas = scaled_surface.getCanvas();
            scaled_canvas.scale(canvas_scale_x, canvas_scale_y);
            scaled_canvas.clearTransparent();
            scaled_canvas.drawImage(&source_bitmap.asImage(), 0.0, 0.0);
            if context.services.UIResourceContextProviderExists(sink) {
                let pixmap = scaled_surface.peekPixels();
                client_shared_image = context.services.CreateUIResourceSharedImage(
                    sink,
                    format,
                    upload_size,
                    &color_space,
                    shared_image_usage,
                    "LayerTreeHostUIResourceScaledBitmap",
                    pixmap.pixels,
                );
                assert!(client_shared_image.is_some());
            }
        }
        // Source: cc/trees/layer_tree_host_impl.cc:5768-5805.
        let sync_token = client_shared_image.as_ref().unwrap().creation_sync_token();
        let transferable = context
            .services
            .MakeUITransferableResource(client_shared_image.as_ref().unwrap().clone(), sync_token);
        id = self
            .resource_provider_
            .as_mut()
            .expect("source resource_provider")
            .ImportResource(
                transferable,
                HostUIResourceReleaseTask::new(*self.owner_id_, uid, &self.weak_factory_),
            );
        let mut data = UIResourceData::default();
        data.opaque = bitmap.GetOpaque();
        data.shared_image = client_shared_image.take();
        data.resource_id_for_export = id;
        data.size = upload_size;
        let target = self.ui_resource_map_.entry(uid).or_default();
        AssignMoveUIResourceData(target, &mut data);
        self.MarkUIResourceNotEvicted(uid, context);
        if self
            .settings_
            .TreesInVizInClientProcess(context.services.SettingsFeatures())
        {
            self.ui_resource_changes_
                .entry(uid)
                .or_default()
                .resource_created = true;
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5807-5836.
    fn DeleteUIResource(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        context: &mut HostImplContext<'_>,
    ) {
        context
            .services
            .TraceUIResourceEvent("LayerTreeHostImpl::DeleteUIResource");
        if let Some(data) = self.ui_resource_map_.get_mut(&uid) {
            let id = data.resource_id_for_export;
            let target = self.deleted_ui_resources_.entry(uid).or_default();
            AssignMoveUIResourceData(target, data);
            self.ui_resource_map_.remove(&uid);
            let mut client = UIResourceReleaseClient {
                owner: *self.owner_id_,
                deleted: self.deleted_ui_resources_,
            };
            self.resource_provider_
                .as_mut()
                .unwrap()
                .RemoveImportedResource(id, &mut client);
            if self
                .settings_
                .TreesInVizInClientProcess(context.services.SettingsFeatures())
            {
                let change = self.ui_resource_changes_.entry(uid).or_default();
                if change.resource_created {
                    change.resource_created = false;
                } else {
                    change.resource_deleted = true;
                }
            }
        }
        self.MarkUIResourceNotEvicted(uid, context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5925-5934.
    fn MarkUIResourceNotEvicted(
        &mut self,
        uid: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        context: &mut HostImplContext<'_>,
    ) {
        if !self.evicted_ui_resources_.contains(&uid) {
            return;
        }
        self.evicted_ui_resources_.remove(&uid);
        if self.evicted_ui_resources_.is_empty() {
            let can_draw = self.CanDraw(context);
            context
                .services
                .OnCanDrawStateChanged(*self.delegate_, can_draw);
        }
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:801-842. Both direct owner and child
// UI-resource callbacks execute this one source body with live field borrows.
fn CanDrawForHost(
    sink: &Option<HostImplFrameSinkId>,
    resourceless: &bool,
    active: Option<&LayerTreeImpl>,
    evicted_surface: &compositor_values::surface_id::LocalSurfaceId,
    external: &Rect,
    evicted_ui: &BTreeSet<crate::cc::trees::layer_tree_impl::services::UIResourceId>,
    services: &dyn HostImplServices,
) -> bool {
    use compositor_draw::unbounded::LocalSurfaceId;
    if sink.is_none() {
        services.TraceCanDrawReason("LayerTreeHostImpl::CanDraw no LayerTreeFrameSink");
        return false;
    }
    if *resourceless {
        return true;
    }
    if active.unwrap().LayerListIsEmpty() {
        services.TraceCanDrawReason("LayerTreeHostImpl::CanDraw no root layer");
        return false;
    }
    if evicted_surface.is_valid() {
        services.TraceCanDrawReason(
            "LayerTreeHostImpl::CanDraw viz::Surface evicted and not recreated",
        );
        return false;
    }
    if active
        .unwrap()
        .GetDeviceViewportWithExternal(*external)
        .IsEmpty()
    {
        services.TraceCanDrawReason("LayerTreeHostImpl::CanDraw empty viewport");
        return false;
    }
    if !evicted_ui.is_empty() {
        services
            .TraceCanDrawReason("LayerTreeHostImpl::CanDraw UI resources evicted not recreated");
        return false;
    }
    true
}

pub struct HostImplScrollbarRegistrationClient<'a, 'c> {
    pub owner: HostImplWeak,
    pub mutator: &'a mut crate::runtime::input::MutatorHost,
    pub context: &'a mut HostImplContext<'c>,
}
impl compositor_input::scrollbar_controller_boundary::ScrollbarRegistrationHost
    for HostImplScrollbarRegistrationClient<'_, '_>
{
    fn PostDelayedAutoscrollTask(
        &mut self,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
        delay: TimeDelta,
    ) {
        self.context
            .services
            .PostDelayedAutoscrollTask(self.owner.clone(), task, delay);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5025-5027.
    fn ScrollAnimationAbort(&mut self, id: ElementId) {
        self.context
            .services
            .MutatorScrollAnimationAbort(self.mutator, id);
    }
}

// Native source bodies extracted once for direct owner and temporary child
// facades. Owner replacements are listed in /tmp/tree_host_owner_reuse.md.

// Source: cc/trees/layer_tree_host_impl.cc:3492-3514.
fn RequestedMSAASampleCountForHost(
    settings: &LayerTreeSettings,
    is_low_end: impl FnOnce() -> bool,
    device_scale: impl FnOnce() -> f32,
) -> i32 {
    if settings.gpu_rasterization_msaa_sample_count == -1 {
        if is_low_end() {
            return 4;
        }
        let device_scale_factor = device_scale();
        return if device_scale_factor >= 2.0 { 4 } else { 8 };
    }
    settings.gpu_rasterization_msaa_sample_count
}
// Source: cc/trees/layer_tree_host_impl.cc:2009-2024.
fn RasterMSAASampleCountForHost(
    list: &impl HostDisplayItemList,
    caps: &RasterCapabilities,
    settings: &LayerTreeSettings,
    is_low_end: impl FnOnce() -> bool,
    device_scale: impl FnOnce() -> f32,
) -> i32 {
    if list.num_slow_paths_up_to_min_for_MSAA() < kMinNumberOfSlowPathsForMSAA {
        return 0;
    }
    if !caps.can_use_msaa {
        return 0;
    }
    if list.has_non_aa_paint() {
        return 0;
    }
    RequestedMSAASampleCountForHost(settings, is_low_end, device_scale)
}
// Source: cc/trees/layer_tree_host_impl.cc:1947-1968.
fn TargetColorParamsForHost(
    sink: Option<HostImplFrameSinkId>,
    usage: ContentColorUsage,
    services: &(impl HostColorContextServices + ?Sized),
    display_spaces: impl FnOnce() -> compositor_values::display_color_spaces::RasterDisplayColorSpaces,
) -> HostTargetColorParams<crate::runtime::resources::RasterColorSpace> {
    let mut params = HostTargetColorParams::default();
    if sink.is_none() || services.FrameSinkContextProvider(sink.unwrap()).is_none() {
        return params;
    }
    let display_cs = display_spaces();
    let raster_color_space = display_cs.GetRasterAndCompositeColorSpace(usage);
    if raster_color_space.IsValid() {
        params.color_space = raster_color_space;
    }
    if params.color_space.IsHDR() {
        params.hdr_headroom = Some(display_cs.GetHdrHeadroom());
    }
    params
}
// Source: cc/trees/layer_tree_host_impl.cc:5433-5464.
fn ScrollbarControllerElementIdForTree(
    tree: &dyn crate::cc::trees::layer_tree_impl::services::ScrollbarControllerTree,
    controllers: &HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    element: ElementId,
) -> Option<ElementId> {
    if let Some(inner) = tree.InnerViewportScrollNode() {
        debug_assert!(tree.OuterViewportScrollNode().is_some());
        if element == inner.element_id
            || element == tree.OuterViewportScrollNode().unwrap().element_id
        {
            if controllers.contains_key(&inner.element_id) {
                return Some(inner.element_id);
            }
            let outer = tree.OuterViewportScrollNode().unwrap().element_id;
            if controllers.contains_key(&outer) {
                return Some(outer);
            }
            return None;
        }
    }
    if !controllers.contains_key(&element) {
        return None;
    }
    Some(element)
}
// Source: cc/trees/layer_tree_host_impl.cc:1865-1878.
fn DidModifyTilePrioritiesForHost(
    settings: &LayerTreeSettings,
    dirty: &mut bool,
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    delegate: HostImplDelegateId,
    pending_update_tiles: bool,
    context: &mut HostImplContext<'_>,
) {
    if settings.trees_in_viz_in_viz_process {
        return;
    }
    if !pending_update_tiles {
        *dirty = true;
        crate::runtime::host_types::ResidentTilePrioritiesModified(manager);
    }
    context
        .services
        .DelegateSetNeedsPrepareTilesOnImplThread(delegate);
}
// Source: cc/trees/layer_tree_host_impl.cc:1587-1590.
fn DidAnimateScrollOffsetForHost(
    settings: &LayerTreeSettings,
    delegate: HostImplDelegateId,
    context: &mut HostImplContext<'_>,
) {
    let reason = context.services.BeginMainFrameReasonScroll();
    RequestCommitForHost(settings, delegate, reason, context);
    context.services.DelegateRenewTreePriority(delegate);
}
// Source: cc/trees/layer_tree_host_impl.cc:4520-4532.
fn ClearCachesForHost(
    settings: &LayerTreeSettings,
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    holder: &mut Option<Box<ImageDecodeCacheHolder<crate::runtime::host_owners::ImageDecodeFactory>>>,
    images: &mut Option<Box<ImageAnimationController>>,
    context: &mut HostImplContext<'_>,
) {
    crate::runtime::host_types::ClearResidentCheckerImages(manager, true, context);
    if let Some(holder) = holder.as_mut() {
        HostImplImageDecodeCache::ClearCache(holder.image_decode_cache_mut());
    }
    if let Some(controller) = images.as_mut() {
        assert!(!settings.trees_in_viz_in_viz_process);
        controller.set_did_navigate();
    }
}

// TreeHost forwarding status: complete (95 native callbacks + DrawServices live capability).
// Source nonowning child-to-owner calls use synchronous selected-receiver
// borrows; every state lookup addresses the original resident allocation.
impl crate::cc::trees::layer_tree_impl::services::LayerTreeHost
    for HostImplTreeHostFacade<'_, '_>
{
    fn DisconnectPictureTwin(
        &mut self,
        id: crate::cc::layers::picture_layer_impl::PictureLayerImplId,
    ) -> crate::cc::layers::picture_layer_impl::PictureLayerImplId {
        use crate::cc::trees::layer_tree_impl::services::LayerTreePictureLayer;
        for slot in [
            &mut self.active_tree_,
            &mut self.pending_tree_,
            &mut self.recycle_tree_,
        ] {
            let tree = match slot {
                HostImplTreeSlot::Resident(slot) => slot.as_deref_mut(),
                HostImplTreeSlot::Direct(tree) => Some(&mut **tree),
                HostImplTreeSlot::Reserved(_) => None,
            };
            let Some(tree) = tree.filter(|tree| tree.id == id.tree) else {
                continue;
            };
            let layer = tree
                .LayerByIdMutable(id.layer)
                .expect("native resident PictureLayerImpl twin");
            let picture = layer
                .AsPictureLayerMut()
                .expect("native twin is a PictureLayerImpl");
            assert_eq!(picture.IdentityForDestruction(), id);
            return picture.ClearTwinForDestruction();
        }
        panic!("native PictureLayerImpl twin must belong to another resident tree")
    }
    fn WithLayerContextParts(
        &mut self,
        selected: LayerTreeId,
        callback: &mut dyn FnMut(
            &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
            &mut dyn crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarRegistrationHost,
        ),
    ) {
        let HostImplTreeHostFacade {
            core,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            input_delegate_,
            scrollbar_animation_controllers_,
            image_animation_controller_,
            context,
            ..
        } = self;
        macro_rules! invoke {
            ($input_controller:expr,$input_view:expr) => {{
                let fields = crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields {
                    owner_id: *core.owner_id_,
                    selected_id: selected,
                    active: active_tree_.PictureSlot(),
                    pending: pending_tree_.PictureSlot(),
                    recycle: recycle_tree_.PictureSlot(),
                    settings: core.settings_,
                    debug_state: core.debug_state_,
                    raster_caps: core.raster_caps_,
                    global_tile_state: core.global_tile_state_,
                    resource_pool: core.resource_pool_,
                    resource_provider: core.resource_provider_,
                    layer_context: core.layer_context_,
                    latency_monitors: core.latency_info_swap_promise_monitor_,
                    events_metrics: core.events_metrics_manager_,
                    tile_manager: core.tile_manager_,
                    image_animation_controller: image_animation_controller_,
                    paint_worklet_tracker: core.paint_worklet_tracker_,
                    requires_high_res_to_draw: core.requires_high_res_to_draw_,
                    external_viewport: core.external_viewport_,
                    viewport_rect_for_tile_priority: core.viewport_rect_for_tile_priority_,
                    layer_tree_frame_sink: core.layer_tree_frame_sink_,
                    current_begin_frame_tracker: core.current_begin_frame_tracker_,
                    delegate: *core.delegate_,
                    input_view: $input_view,
                    services: context.services,
                    ui_resources: core.ui_resource_map_,
                };
                let registration =
                    crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationOwnerFields {
                        owner: HostImplWeak {
                            owner: *core.owner_id_,
                            alive: Arc::downgrade(core.weak_factory_),
                        },
                        settings: core.settings_,
                        input_controller: $input_controller,
                        controllers: scrollbar_animation_controllers_,
                        flashed: core.flashed_scrollbars_,
                        previously_visible: core.previously_visible_scrollable_elements_,
                        accumulated: core.accumulated_scroll_deltas_by_element_id_,
                        mutator: core.mutator_host_.as_mut(),
                    };
                crate::runtime::host_picture::WithLayerContextParts(fields, registration, callback)
            }};
        }
        if let Some(input) = input_delegate_.as_deref_mut() {
            input.WithRegistrationAndView(|controller, view| invoke!(Some(controller), Some(view)))
        } else {
            invoke!(None, None)
        }
    }
    fn NewLayerTraceValue(&self) -> crate::runtime::host::TraceValue {
        self.context.services.NewHostTraceValueJSON()
    }
    fn DrawServices(
        &self,
    ) -> &dyn crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawServices {
        self.context.services
    }

    // Source: cc/trees/layer_tree_impl.cc:2308,2345; injected tick clock.
    fn MonotonicTimeNow(&self) -> TimeTicks {
        self.context.services.MonotonicTimeNow()
    }
    // Source: cc/trees/layer_tree_impl.h:860,910; native nonowning owner identity.
    fn identity(&self) -> crate::cc::trees::layer_tree_impl::services::LayerTreeHostId {
        *self.core.owner_id_
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5518-5520.
    fn GetTreePriority(&self) -> compositor_scheduler::services::TreePriority {
        self.context
            .services
            .GlobalTileStateTreePriority(self.core.global_tile_state_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6241-6243.
    fn IsReadyToActivate(&self) -> bool {
        self.context
            .services
            .IsReadyToActivate(*self.core.delegate_)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6245-6248.
    fn RequestImplSideInvalidationForRerasterTiling(&mut self) {
        self.context
            .services
            .SetNeedsImplSideInvalidation(*self.core.delegate_, true);
    }
    // Source: cc/trees/layer_tree_host_impl.h:708-710.
    fn global_tile_state(&self) -> &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        self.core.global_tile_state_
    }
    // Source: cc/trees/layer_tree_host_impl.h:862-864.
    fn paint_worklet_tracker(&mut self) -> &mut crate::cc::trees::animated_paint_worklet_tracker::AnimatedPaintWorkletTracker {
        self.core.paint_worklet_tracker_
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4704-4706.
    fn DrawTransform(&self) -> &layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
        self.core.external_transform_
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6237-6239.
    fn IsInSynchronousComposite(&self) -> bool {
        self.context
            .services
            .IsInSynchronousComposite(*self.core.delegate_)
    }
    // Source: cc/trees/layer_tree_host_impl.h:335-337.
    fn viewport_mobile_optimized(&self) -> bool {
        *self.core.is_viewport_mobile_optimized_
    }
    // Source: cc/trees/layer_tree_host_impl.h:784.
    fn ResetRequiresHighResToDraw(&mut self) {
        *self.core.requires_high_res_to_draw_ = false;
    }
    // Source: cc/trees/layer_tree_host_impl.h:785.
    fn RequiresHighResToDraw(&self) -> bool {
        *self.core.requires_high_res_to_draw_
    }
    // Source: cc/trees/layer_tree_host_impl.h:570.
    fn max_texture_size(&self) -> i32 {
        self.core.raster_caps_.max_texture_size
    }
    // Source: cc/trees/layer_tree_host_impl.h:719.
    fn debug_state(&self) -> &crate::cc::debug::layer_tree_debug_state::LayerTreeDebugState {
        self.core.debug_state_
    }
    // Source: cc/trees/layer_tree_host_impl.h:702-704.
    fn resource_provider(&self) -> Option<&crate::runtime::host_owners::ClientResourceProvider> {
        self.core.resource_provider_.as_deref()
    }
    // Source: cc/trees/layer_tree_host_impl.h:576.
    fn tile_manager(&self) -> &crate::cc::tiles::tile_manager::TileManager {
        self.core.tile_manager_
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3582-3586.
    fn GetImageDecodeCache(&self) -> Option<&crate::runtime::host_owners::ImageDecodeCache> {
        self.core
            .image_decode_cache_holder_
            .as_ref()
            .map(|holder| holder.image_decode_cache())
    }
    // Source: cc/trees/layer_tree_host_impl.h:584-586.
    fn image_animation_controller(&self) -> Option<&crate::cc::trees::image_animation_controller::ImageAnimationController> {
        self.image_animation_controller_.as_deref()
    }
    // Source: cc/trees/layer_tree_host_impl.h:699.
    fn frame_sorter(&self) -> &crate::runtime::host_owners::FrameSorter {
        self.core.frame_sorter_
    }
    // Source: cc/trees/layer_tree_host_impl.h:700.
    fn memory_history(&self) -> &crate::cc::resources::memory_history::MemoryHistory {
        self.core
            .memory_history_
            .as_deref()
            .expect("source dereferenced memory history")
    }
    // Source: cc/trees/layer_tree_host_impl.h:701.
    fn debug_rect_history(&self) -> &crate::cc::trees::debug_rect_history::DebugRectHistory {
        self.core
            .debug_rect_history_
            .as_deref()
            .expect("source dereferenced debug rect history")
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3980-3985.
    fn IsPinchGestureActive(&self) -> bool {
        self.input_delegate_
            .as_ref()
            .is_some_and(|input| input.pinch_gesture_active())
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5522-5526.
    fn CurrentBeginFrameArgs(&self) -> &compositor_scheduler::begin_frame::BeginFrameArgs {
        self.core
            .current_begin_frame_tracker_
            .DangerousMethodCurrentOrLast()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5528-5530.
    fn CurrentBeginFrameInterval(&self) -> TimeDelta {
        self.core.current_begin_frame_tracker_.Interval()
    }
    // Source: cc/trees/layer_tree_host_impl.h:768-770.
    fn viewport_rect_for_tile_priority(&self) -> Rect {
        *self.core.viewport_rect_for_tile_priority_
    }
    // Source: cc/trees/layer_tree_host_impl.h:578.
    fn raster_caps(&self) -> &RasterCapabilities {
        self.core.raster_caps_
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4274-4290.
    fn SetNeedsRedraw(
        &mut self,
        receiver: &mut LayerTreeImpl,
        animation_only: bool,
        skip_if_inside_draw: bool,
    ) {
        let promises = RequestRedrawForHost(
            self.core.settings_,
            *self.core.delegate_,
            self.core.latency_info_swap_promise_monitor_,
            self.core.events_metrics_manager_,
            animation_only,
            skip_if_inside_draw,
            self.context,
        );
        let active = self
            .active_tree_
            .ResolveMut(receiver)
            .expect("source active tree");
        QueuePinnedLatencyPromisesOnActiveTree(active, promises);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5921-5923.
    fn EvictedUIResourcesExist(&self) -> bool {
        !self.core.evicted_ui_resources_.is_empty()
    }
    // Source: cc/trees/layer_tree_host_impl.h:716.
    fn mutator_host(&self) -> &crate::runtime::input::MutatorHost {
        self.core.mutator_host_
    }
    // Source: cc/trees/layer_tree_impl.cc:1525-1532; current manager's live bounds.
    fn TopControlsShownRatioRange(&self) -> (f32, f32) {
        let manager = self
            .browser_controls_offset_manager_
            .as_ref()
            .expect("source controls manager");
        manager.TopControlsShownRatioRange()
    }
    // Source: cc/trees/layer_tree_impl.cc:1540-1547; current manager's live bounds.
    fn BottomControlsShownRatioRange(&self) -> (f32, f32) {
        let manager = self
            .browser_controls_offset_manager_
            .as_ref()
            .expect("source controls manager");
        manager.BottomControlsShownRatioRange()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1592-1594.
    fn SetViewportDamage(&mut self, rect: Rect) {
        self.core.viewport_damage_rect_.Union(rect);
    }
    // Source: cc/trees/layer_tree_host_impl.h:764.
    fn external_viewport(&self) -> Rect {
        *self.core.external_viewport_
    }
    // Source: cc/trees/layer_tree_impl.cc:2150-2160.
    fn IsActiveTree(&self, id: crate::cc::trees::layer_tree_impl::services::LayerTreeId) -> bool {
        self.active_tree_.identity() == Some(id)
    }
    fn IsPendingTree(&self, id: crate::cc::trees::layer_tree_impl::services::LayerTreeId) -> bool {
        self.pending_tree_.identity() == Some(id)
    }
    fn IsRecycleTree(&self, id: crate::cc::trees::layer_tree_impl::services::LayerTreeId) -> bool {
        self.recycle_tree_.identity() == Some(id)
    }
    // Source: cc/trees/layer_tree_host_impl.h:658-660; cc/trees/layer_tree_host_impl.cc:6155-6157.
    fn IsSyncTree(&self, id: crate::cc::trees::layer_tree_impl::services::LayerTreeId) -> bool {
        if self.core.settings_.commit_to_active_tree {
            self.IsActiveTree(id)
        } else {
            self.IsPendingTree(id)
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2026-2028.
    fn HasPendingTree(&self) -> bool {
        self.pending_tree_.identity().is_some()
    }
    // Source: cc/trees/layer_tree_host_impl.h:656; native pointer-presence query.
    fn HasRecycleTree(&self) -> bool {
        self.recycle_tree_.identity().is_some()
    }
    // Source: cc/trees/layer_tree_host_impl.h:439.
    fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
        self.core.settings_
    }
    // Source: cc/trees/layer_tree_settings.h:36-44; canonical settings feature query.
    fn TreesInVizInClientProcess(&self) -> bool {
        self.core
            .settings_
            .TreesInVizInClientProcess(self.context.services.SettingsFeatures())
    }
    fn TreeAnimationsInVizInVizProcess(&self) -> bool {
        self.core
            .settings_
            .TreeAnimationsInVizInVizProcess(self.context.services.SettingsFeatures())
    }
    // Source: cc/trees/layer_tree_host_impl.h:567-569.
    fn HasLayerTreeFrameSink(&self) -> bool {
        self.core.layer_tree_frame_sink_.is_some()
    }
    // Source: cc/trees/layer_tree_impl.h:514-516; native host draw-mode state.
    fn IsResourcelessSoftwareDraw(&self) -> bool {
        *self.core.resourceless_software_draw_
    }
    // Source: cc/trees/layer_tree_host_impl.h:584-586.
    fn HasImageAnimationController(&self) -> bool {
        self.image_animation_controller_.is_some()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:6250-6255.
    fn RequestImplSideInvalidationForRasterInducingScroll(&mut self, id: ElementId) {
        self.core
            .pending_invalidation_raster_inducing_scrolls_
            .insert(id);
        self.context
            .services
            .SetNeedsImplSideInvalidation(*self.core.delegate_, true);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3954-3958.
    fn SetNeedsCommit(&mut self) {
        RequestCommitForHost(
            self.core.settings_,
            *self.core.delegate_,
            (|| crate::runtime::input::BeginMainFrameReason::kOther)(),
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4512-4514.
    fn ClearHistory(&mut self) {
        self.context
            .services
            .DelegateClearHistory(*self.core.delegate_);
    }

    // Source: cc/trees/layer_tree_impl.cc:3110-3111.
    fn SelectionEdgeVisibilityUsesFullEdge(&self) -> bool {
        self.context.services.SelectionEdgeVisibilityUsesFullEdge()
    }
    // Source: cc/trees/layer_tree_impl.cc:3343-3344.
    fn ViewTransitionCaptureAndDisplay(&self) -> bool {
        self.context.services.ViewTransitionCaptureAndDisplay()
    }
    // Source: cc/trees/layer_tree_impl.cc:3206-3209; host pointer resolves same external client identity.
    fn GetVideoFrameControllerClient(&self) -> &crate::runtime::host_owners::VideoFrameControllerClient {
        self.context
            .services
            .VideoFrameControllerClient(*self.core.owner_id_)
    }
    // Source: cc/trees/layer_tree_host_impl.h:712-714; native typed nonowning provider.
    fn task_runner_provider(&self) -> &crate::runtime::host_owners::TaskRunnerProvider {
        self.context
            .services
            .TaskRunnerProvider(*self.core.task_runner_provider_)
    }
    // Source: cc/trees/layer_tree_host_impl.h:567-569.
    fn WithLayerTreeFrameSink(&self, callback: &mut dyn FnMut(Option<&crate::runtime::frame_sink::FrameSink>)) {
        if let Some(sink) = *self.core.layer_tree_frame_sink_ {
            self.context
                .services
                .WithLayerTreeFrameSink(sink, &mut |actual| callback(Some(actual)))
        } else {
            callback(None)
        }
    }
    // Source: cc/trees/layer_tree_impl.cc:2118-2120.
    fn context_provider(&self) -> Option<&crate::runtime::host_owners::RasterContextProvider> {
        self.core
            .layer_tree_frame_sink_
            .and_then(|sink| self.context.services.FrameSinkRasterContext(sink))
    }
    // Source: cc/trees/layer_tree_impl.cc:2750-2752,2788-2790,2826-2828,3043-3045.
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.context.services.IsCCSlimmingEnabled()
    }
    // Source: cc/trees/layer_tree_impl.cc:2089-2092; native trace-only callback.
    fn TraceDidActivateLayerTree(&self, source_frame_number: i32) {
        self.context
            .services
            .TraceDidActivateLayerTree(*self.core.owner_id_, source_frame_number);
    }
    // Source: cc/trees/layer_tree_impl.cc:1203-1208; native diagnostics only.
    fn MissingPropertyNodeForElementId(
        &self,
        mutation: crate::cc::trees::layer_tree_impl::PropertyMutation,
    ) {
        self.context
            .services
            .MissingPropertyNodeForElementId(mutation);
    }
    // Source: cc/trees/layer_tree_impl.cc:1085-1088; native trace-only callback.
    fn TraceDelegatedInkMetadataPush(&self, metadata: &viz_common::compositor_frame_metadata::DelegatedInkMetadata) {
        self.context
            .services
            .TraceDelegatedInkMetadataPush(metadata);
    }
    // Source: cc/trees/layer_tree_impl.cc:1983; native trace-only callback.
    fn TraceLayersUpdatedCount(&self, count: usize) {
        self.context.services.TraceLayersUpdatedCount(count);
    }
    // Source: cc/trees/layer_tree_impl.cc:448-452; native trace-only callback.
    fn TraceImageInvalidationCounts(
        &self,
        no_images: usize,
        no_invalidation: usize,
        invalidated: usize,
    ) {
        self.context
            .services
            .TraceImageInvalidationCounts(no_images, no_invalidation, invalidated);
    } // Source: cc/trees/layer_tree_impl.cc:2150-2160; native selected tree pointer.
    fn ActiveTreeLayerById<'s>(
        &'s self,
        receiver: &'s LayerTreeImpl,
        id: i32,
    ) -> Option<&'s crate::runtime::layer::CompositorLayer> {
        self.active_tree_
            .Resolve(receiver)
            .and_then(|tree| tree.LayerById(id))
    }
    fn PendingTreeLayerById<'s>(
        &'s self,
        receiver: &'s LayerTreeImpl,
        id: i32,
    ) -> Option<&'s crate::runtime::layer::CompositorLayer> {
        self.pending_tree_
            .Resolve(receiver)
            .and_then(|tree| tree.LayerById(id))
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3968-3970.
    fn OuterViewportScrollNode<'s>(
        &'s self,
        receiver: &'s LayerTreeImpl,
    ) -> Option<&'s crate::cc::trees::scroll_node::ScrollNode> {
        self.active_tree_
            .Resolve(receiver)
            .unwrap()
            .OuterViewportScrollNode()
    }
    // Source: cc/trees/layer_tree_host_impl.cc:3987-3993; same canonical Input body.
    fn GetActivelyScrollingType(
        &self,
        receiver: &LayerTreeImpl,
    ) -> crate::cc::input::actively_scrolling_type::ActivelyScrollingType {
        let Some(input) = self.input_delegate_.as_deref() else {
            return crate::cc::input::actively_scrolling_type::ActivelyScrollingType::kNone;
        };
        let active = self.active_tree_.Resolve(receiver).unwrap();
        input.View().GetActivelyScrollingTypeForTree(
            active.property_trees().scroll_tree(),
            self.core.settings_,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2009-2024,3492-3514.
    fn GetMSAASampleCountForRaster(
        &self,
        receiver: &LayerTreeImpl,
        list: &crate::runtime::paint::ContentDisplayItemList<crate::runtime::skia::SkRegion>,
    ) -> i32 {
        RasterMSAASampleCountForHost(
            list,
            self.core.raster_caps_,
            self.core.settings_,
            || self.context.services.IsLowEndDevice(),
            || {
                if self.pending_tree_.identity().is_some() {
                    self.pending_tree_
                        .Resolve(receiver)
                        .unwrap()
                        .device_scale_factor()
                } else {
                    self.active_tree_
                        .Resolve(receiver)
                        .unwrap()
                        .device_scale_factor()
                }
            },
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1922-1932,1947-1968.
    fn GetTargetColorParams(
        &self,
        receiver: &LayerTreeImpl,
        usage: crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage,
    ) -> crate::cc::trees::layer_tree_host_impl::services::HostTargetColorParams::<crate::runtime::resources::RasterColorSpace> {
        TargetColorParamsForHost(
            *self.core.layer_tree_frame_sink_,
            usage,
            self.context.services,
            || {
                if self.pending_tree_.identity().is_some() {
                    self.pending_tree_
                        .Resolve(receiver)
                        .unwrap()
                        .display_color_spaces()
                        .clone()
                } else if self.active_tree_.identity().is_some() {
                    self.active_tree_
                        .Resolve(receiver)
                        .unwrap()
                        .display_color_spaces()
                        .clone()
                } else {
                    compositor_values::display_color_spaces::RasterDisplayColorSpaces::default()
                }
            },
        )
    }
    // Source: cc/trees/layer_tree_impl.cc:2212-2237; factory body stays canonical.
    fn CreateScrollbarAnimationController(
        &mut self,
        receiver: &mut LayerTreeImpl,
        id: ElementId,
        opacity: f32,
    ) -> Option<Box<ScrollbarAnimationController>> {
        let settings = self.core.settings_;
        let tree = self.active_tree_.ResolveMut(receiver).unwrap();
        let mut client = HostImplScrollbarClient {
            active_tree: tree,
            settings,
            delegate: *self.core.delegate_,
            events: self.core.events_metrics_manager_,
            latency_monitors: self.core.latency_info_swap_promise_monitor_,
            context: self.context,
        };
        LayerTreeImpl::CreateScrollbarAnimationControllerWithClient(
            settings,
            id,
            opacity,
            &mut client,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5433-5464. The controller and
    // native client aliases remain inside the synchronous source operation.
    fn WithScrollbarAnimationController(
        &mut self,
        receiver: &mut LayerTreeImpl,
        id: ElementId,
        callback: &mut dyn FnMut(
            Option<&mut ScrollbarAnimationController>,
            &mut dyn ScrollbarAnimationControllerClient<
                Transform = layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>,
            >,
        ),
    ) {
        let tree = self.active_tree_.ResolveMut(receiver).unwrap();
        let key =
            ScrollbarControllerElementIdForTree(tree, self.scrollbar_animation_controllers_, id);
        let mut client = HostImplScrollbarClient {
            active_tree: tree,
            settings: self.core.settings_,
            delegate: *self.core.delegate_,
            events: self.core.events_metrics_manager_,
            latency_monitors: self.core.latency_info_swap_promise_monitor_,
            context: self.context,
        };
        let controller = key
            .and_then(|key| self.scrollbar_animation_controllers_.get_mut(&key))
            .and_then(Option::as_deref_mut);
        callback(controller, &mut client);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:788-799;
    // cc/trees/layer_tree_impl.cc:1947-1951. This map is the native owned output,
    // not a snapshot used to stand in for the resident trees.
    fn UpdateImageAnimationStateFromDrivers(&mut self, receiver: &mut LayerTreeImpl) {
        let drivers = GatherAnimatedImageDriverStateForTrees(
            self.active_tree_.Resolve(receiver).unwrap(),
            self.pending_tree_.Resolve(receiver),
            self.recycle_tree_.Resolve(receiver),
        );
        UpdateImageAnimationStateForHost(
            self.active_tree_.ResolveMut(receiver).unwrap(),
            self.core.settings_,
            self.core.impl_thread_phase_,
            *self.core.delegate_,
            self.core.latency_info_swap_promise_monitor_,
            self.core.events_metrics_manager_,
            self.image_animation_controller_,
            &drivers,
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1865-1878; sole shared source body.
    fn DidModifyTilePriorities(&mut self, pending_update_tiles: bool) {
        DidModifyTilePrioritiesForHost(
            self.core.settings_,
            self.core.tile_priorities_dirty_,
            self.core.tile_manager_,
            *self.core.delegate_,
            pending_update_tiles,
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1587-1590; sole shared source body.
    fn DidAnimateScrollOffset(&mut self) {
        DidAnimateScrollOffsetForHost(self.core.settings_, *self.core.delegate_, self.context);
    } // Source: cc/trees/layer_tree_host_impl.cc:4825-4830.
    fn UpdateImageDecodingHints(
        &mut self,
        map: BTreeMap<
            compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageId,
            compositor_layers::cc::layers::picture_layer_impl::context::PictureImageDecodingMode,
        >,
    ) {
        self.context
            .services
            .UpdateCheckerImageDecodingHints(self.core.tile_manager_, map);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2354-2359.
    fn SetViewTransitionContentRect(
        &mut self,
        sequence: u32,
        id: &layerize_commit::property_types::ViewTransitionElementResourceId,
        rect: &layerize_commit::geometry::RectF,
    ) {
        SetViewTransitionContentRectForHost(
            self.core.view_transition_content_rects_,
            sequence,
            id,
            rect,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5898-5905.
    fn ResourceIdForUIResource(
        &self,
        id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) -> crate::cc::trees::layer_tree_impl::services::ResourceId {
        self.core.ui_resource_map_.get(&id).map_or(
            crate::cc::trees::layer_tree_impl::services::ResourceId::default(),
            |data| data.resource_id_for_export,
        )
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5907-5913.
    fn GetUIResourceSize(&self, id: crate::cc::trees::layer_tree_impl::services::UIResourceId) -> Size {
        self.core
            .ui_resource_map_
            .get(&id)
            .map_or(Size::default(), |data| data.size)
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5915-5919.
    fn IsUIResourceOpaque(&self, id: crate::cc::trees::layer_tree_impl::services::UIResourceId) -> bool {
        self.core
            .ui_resource_map_
            .get(&id)
            .expect("CHECK UIResource exists")
            .opaque
    }
    // Source: cc/trees/layer_tree_impl.cc:814-817. External mutator call; the
    // unsafe commit owner's handle is resolved synchronously by its owner.
    fn PushMutatorPropertiesFrom(
        &mut self,
        unsafe_state: &crate::cc::trees::commit_state::ThreadUnsafeCommitState,
        trees: &crate::cc::trees::layer_tree_impl::services::MainPropertyTreesFor,
    ) {
        self.context
            .services
            .PushMutatorPropertiesTo(unsafe_state, self.core.mutator_host_, trees);
    }
    // Source: cc/trees/property_tree.cc:1630-1631,1647; RenderSurfaceImpl is external
    // layer-owned state; the factory returns its unique native owner.
    fn CreateRenderSurface(
        &mut self,
        tree: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        id: ElementId,
    ) -> Box<crate::cc::layers::render_surface_impl::RenderSurfaceImpl> {
        self.context.services.CreateRenderSurface(tree, id)
    }
    // Source: cc/trees/layer_tree_impl.cc:1438-1447. Process-scoped crash report
    // admission belongs to the external diagnostic sink, never a tree cache.
    fn ReportUnexpectedOopifPageScaleOnce(&mut self, scale: f32) {
        self.context
            .services
            .ReportUnexpectedOopifPageScaleOnce(scale);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4520-4532.
    fn ClearCaches(&mut self) {
        ClearCachesForHost(
            self.core.settings_,
            self.core.tile_manager_,
            self.core.image_decode_cache_holder_,
            self.image_animation_controller_,
            self.context,
        );
    }
    // Rust borrow spelling for cc/trees/layer_tree_impl.cc:989-1121: native
    // source and target are independent resident allocations. This callback is
    // invoked exactly once, synchronously, and no source borrow can escape.
    fn WithBorrowedTree(
        &mut self,
        source: &mut LayerTreeImpl,
        callback: &mut dyn FnMut(&mut dyn crate::cc::trees::layer_tree_impl::services::LayerTreeHost),
    ) {
        let id = source.id;
        let mut source = Some(source);
        let mut host = HostImplTreeHostFacade {
            core: self.core.reborrow(),
            active_tree_: self.active_tree_.ReborrowWithSource(id, &mut source),
            pending_tree_: self.pending_tree_.ReborrowWithSource(id, &mut source),
            recycle_tree_: self.recycle_tree_.ReborrowWithSource(id, &mut source),
            input_delegate_: &mut *self.input_delegate_,
            browser_controls_offset_manager_: self.browser_controls_offset_manager_.reborrow(),
            scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
            image_animation_controller_: &mut *self.image_animation_controller_,
            context: &mut *self.context,
        };
        assert!(source.is_none(), "source tree belongs to this host");
        callback(&mut host);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5611-5805; shared canonical UI body.
    fn CreateUIResource(
        &mut self,
        receiver: &LayerTreeImpl,
        id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
        bitmap: &layerize_commit::ui_resource::UIBitmap,
    ) {
        let active = self.active_tree_.Resolve(receiver);
        HostImplUIResourceState::new(&mut self.core, active).CreateUIResource(
            id,
            bitmap,
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5807-5836; shared canonical UI body.
    fn DeleteUIResource(
        &mut self,
        receiver: &LayerTreeImpl,
        id: crate::cc::trees::layer_tree_impl::services::UIResourceId,
    ) {
        let active = self.active_tree_.Resolve(receiver);
        HostImplUIResourceState::new(&mut self.core, active).DeleteUIResource(id, self.context);
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2393-2395.
    fn OnCanDrawStateChangedForTree(&mut self, receiver: &LayerTreeImpl) {
        let active = self.active_tree_.Resolve(receiver);
        let can_draw = CanDrawForHost(
            self.core.layer_tree_frame_sink_,
            self.core.resourceless_software_draw_,
            active,
            self.core.evicted_local_surface_id_,
            self.core.external_viewport_,
            self.core.evicted_ui_resources_,
            self.context.services,
        );
        self.context
            .services
            .OnCanDrawStateChanged(*self.core.delegate_, can_draw);
    } // Source: cc/trees/layer_tree_host_impl.cc:5389-5408; shared source body.
    fn RegisterScrollbarAnimationController(
        &mut self,
        receiver: &mut LayerTreeImpl,
        id: ElementId,
        opacity: f32,
    ) {
        let tree = self.active_tree_.ResolveMut(receiver).unwrap();
        RegisterScrollbarControllerForHost(
            self.core.settings_,
            tree,
            self.scrollbar_animation_controllers_,
            self.core.flashed_scrollbars_,
            self.core.previously_visible_scrollable_elements_,
            *self.core.delegate_,
            self.core.events_metrics_manager_,
            self.core.latency_info_swap_promise_monitor_,
            id,
            opacity,
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5410-5416.
    fn DidRegisterScrollbarLayer(
        &mut self,
        receiver: &mut LayerTreeImpl,
        id: ElementId,
        orientation: ScrollbarOrientation,
    ) {
        debug_assert_eq!(self.active_tree_.identity(), Some(receiver.id));
        let owner = HostImplWeak {
            owner: *self.core.owner_id_,
            alive: std::sync::Arc::downgrade(self.core.weak_factory_),
        };
        NotifyRegisteredScrollbarForHost(
            self.input_delegate_.as_deref_mut(),
            self.core.mutator_host_.as_mut(),
            owner,
            id,
            orientation,
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5418-5431; shared source bodies.
    fn DidUnregisterScrollbarLayer(
        &mut self,
        receiver: &mut LayerTreeImpl,
        id: ElementId,
        orientation: ScrollbarOrientation,
    ) {
        let tree = self.active_tree_.Resolve(receiver).unwrap();
        RemoveUnregisteredScrollbarStateForHost(
            tree,
            self.scrollbar_animation_controllers_,
            self.core.flashed_scrollbars_,
            self.core.previously_visible_scrollable_elements_,
            self.core.accumulated_scroll_deltas_by_element_id_,
            id,
        );
        let owner = HostImplWeak {
            owner: *self.core.owner_id_,
            alive: std::sync::Arc::downgrade(self.core.weak_factory_),
        };
        NotifyUnregisteredScrollbarForHost(
            self.input_delegate_.as_deref_mut(),
            self.core.mutator_host_.as_mut(),
            owner,
            id,
            orientation,
            self.context,
        );
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5466-5472; canonical source policy.
    fn OnPageScaleUpdated(&mut self, receiver: &mut LayerTreeImpl) {
        let active = self.active_tree_.ResolveMut(receiver).unwrap();
        let mut client = HostImplScrollbarClient {
            active_tree: active,
            settings: self.core.settings_,
            delegate: *self.core.delegate_,
            events: self.core.events_metrics_manager_,
            latency_monitors: self.core.latency_info_swap_promise_monitor_,
            context: self.context,
        };
        OnPageScaleUpdatedForHost(
            self.core.settings_,
            self.scrollbar_animation_controllers_,
            self.core.flashed_scrollbars_,
            &mut client,
        );
    } // Source: cc/trees/layer_tree_impl.cc:1621-1626. The target's actual source
      // callback body is shared with all narrower scroll/page-scale hosts.
    fn PendingTreeDidUpdatePageScale(&mut self) {
        crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScaleHost::PendingTreeDidUpdatePageScale(&mut self.MutationHost());
    }
    fn RecycleTreeDidUpdatePageScale(&mut self) {
        crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScaleHost::RecycleTreeDidUpdatePageScale(&mut self.MutationHost());
    }
    // Source: cc/trees/layer_tree_impl.cc:271-280.
    fn PendingTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
        crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScrollHost::PendingTreeDidUpdateScrollOffset(&mut self.MutationHost(),id,pushed);
    }
    fn RecycleTreeDidUpdateScrollOffset(&mut self, id: ElementId, pushed: bool) {
        crate::cc::trees::layer_tree_impl::services::mutation::LayerTreeScrollHost::RecycleTreeDidUpdateScrollOffset(&mut self.MutationHost(),id,pushed);
    }
    // Source: cc/trees/layer_tree_impl.cc:3294-3303. Canonical manager owns all
    // animation/reset decisions; the client only borrows resident siblings.
    fn ResetBrowserControlsAnimations(&mut self, receiver: &mut LayerTreeImpl) {
        self.WithControlsReceiver(receiver, |manager, client| manager.ResetAnimations(client));
    }
    // Source: cc/trees/layer_tree_impl.cc:1513-1519.
    fn OnBrowserControlsParamsChanged(
        &mut self,
        receiver: &mut LayerTreeImpl,
        animate_height_changes: bool,
    ) {
        self.WithControlsReceiver(receiver, |manager, client| {
            manager.OnBrowserControlsParamsChanged(client, animate_height_changes)
        });
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4708-4716. Source body is shared
    // with canonical manager callbacks; no controls state is reconstructed.
    fn DidChangeBrowserControlsPosition(&mut self, receiver: &mut LayerTreeImpl) {
        self.WithControlsReceiver(receiver,|manager,client|crate::cc::input::browser_controls_offset_manager_client::BrowserControlsOffsetManagerClient::DidChangeBrowserControlsPosition(client,manager));
    }
}

// Rust expression of native nonowning tree pointer lookup. A reserved slot is
// resolved with the actual current tree borrow, never treated as an empty slot.
impl HostImplTreeSlot<'_> {
    fn Resolve<'s>(&'s self, receiver: &'s LayerTreeImpl) -> Option<&'s LayerTreeImpl> {
        match self {
            Self::Resident(slot) => slot.as_deref(),
            Self::Direct(tree) => Some(&**tree),
            Self::Reserved(id) => {
                assert_eq!(*id, receiver.id, "selected tree identity");
                Some(receiver)
            }
        }
    }
    fn ResolveMut<'s>(
        &'s mut self,
        receiver: &'s mut LayerTreeImpl,
    ) -> Option<&'s mut LayerTreeImpl> {
        match self {
            Self::Resident(slot) => slot.as_deref_mut(),
            Self::Direct(tree) => Some(&mut **tree),
            Self::Reserved(id) => {
                assert_eq!(*id, receiver.id, "selected tree identity");
                Some(receiver)
            }
        }
    }
}

impl HostImplTreeSlot<'_> {
    fn ReborrowWithSource<'s>(
        &'s mut self,
        id: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        source: &mut Option<&'s mut LayerTreeImpl>,
    ) -> HostImplTreeSlot<'s> {
        if matches!(self,Self::Reserved(reserved) if *reserved==id) {
            HostImplTreeSlot::Direct(source.take().expect("one selected native tree slot"))
        } else {
            self.reborrow()
        }
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:5389-5408.
fn RegisterScrollbarControllerForHost(
    settings: &LayerTreeSettings,
    tree: &mut LayerTreeImpl,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &HashSet<ElementId>,
    previously_visible: &BTreeSet<ElementId>,
    delegate: HostImplDelegateId,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    element: ElementId,
    opacity: f32,
    context: &mut HostImplContext<'_>,
) {
    if ScrollbarControllerElementIdForTree(tree, controllers, element)
        .and_then(|key| controllers.get(&key).unwrap().as_ref())
        .is_some()
    {
        return;
    }
    let mut client = HostImplScrollbarClient {
        active_tree: tree,
        settings,
        delegate,
        events,
        latency_monitors: monitors,
        context,
    };
    RegisterScrollbarControllerAfterLookupForHost(
        settings,
        controllers,
        flashed,
        previously_visible,
        element,
        opacity,
        &mut client,
    );
}
// Source: cc/trees/layer_tree_host_impl.cc:5394-5408. Unique native creation
// body after the lookup; both whole-tree and selected-layer clients use it.
fn RegisterScrollbarControllerAfterLookupForHost(
    settings: &LayerTreeSettings,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &HashSet<ElementId>,
    previously_visible: &BTreeSet<ElementId>,
    element: ElementId,
    opacity: f32,
    client: &mut dyn compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient,
) {
    let controller = LayerTreeImpl::CreateScrollbarAnimationControllerWithClient(
        settings, element, opacity, client,
    );
    controllers.insert(element, controller);
    if settings.scrollbar_flash_once_visible_on_viewport {
        assert!(!flashed.contains(&element));
    }
    if settings.scrollbar_flash_once_visible_on_viewport {
        assert!(!previously_visible.contains(&element));
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:5418-5425.
fn RemoveUnregisteredScrollbarStateForHost(
    tree: &LayerTreeImpl,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &mut HashSet<ElementId>,
    previously_visible: &mut BTreeSet<ElementId>,
    accumulated: &mut HashMap<ElementId, Vector2dF>,
    element: ElementId,
) {
    RemoveUnregisteredScrollbarStateAfterQueryForHost(
        tree.ScrollbarsFor(element).is_empty(),
        controllers,
        flashed,
        previously_visible,
        accumulated,
        element,
    );
}
// Source: cc/trees/layer_tree_host_impl.cc:5418-5425. The query is evaluated
// at its original call point before lending the same owner fields.
fn RemoveUnregisteredScrollbarStateAfterQueryForHost(
    empty: bool,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &mut HashSet<ElementId>,
    previously_visible: &mut BTreeSet<ElementId>,
    accumulated: &mut HashMap<ElementId, Vector2dF>,
    element: ElementId,
) {
    if empty {
        controllers.remove(&element);
        flashed.remove(&element);
        previously_visible.remove(&element);
        accumulated.remove(&element);
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:5410-5416.
fn NotifyRegisteredScrollbarForHost(
    input: Option<&mut crate::cc::input::input_handler::InputHandler>,
    mutator: &mut crate::runtime::input::MutatorHost,
    owner: HostImplWeak,
    element: ElementId,
    orientation: ScrollbarOrientation,
    context: &mut HostImplContext<'_>,
) {
    if let Some(input) = input {
        let mut client = HostImplScrollbarRegistrationClient {
            owner,
            mutator,
            context,
        };
        input.DidRegisterScrollbarWithHost(&mut client, element, orientation);
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:5427-5430.
fn NotifyUnregisteredScrollbarForHost(
    input: Option<&mut crate::cc::input::input_handler::InputHandler>,
    mutator: &mut crate::runtime::input::MutatorHost,
    owner: HostImplWeak,
    element: ElementId,
    orientation: ScrollbarOrientation,
    context: &mut HostImplContext<'_>,
) {
    if let Some(input) = input {
        let mut client = HostImplScrollbarRegistrationClient {
            owner,
            mutator,
            context,
        };
        input.DidUnregisterScrollbarWithHost(&mut client, element, orientation);
    }
}

impl HostImplInputTree<'_> {
    pub fn as_host_slot(&mut self) -> HostImplTreeSlot<'_> {
        match self {
            Self::Slot(slot) => HostImplTreeSlot::Resident(&mut **slot),
            Self::Direct(tree) => HostImplTreeSlot::Direct(&mut **tree),
        }
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:6324-6333.
struct HostScrollbarFlashAdapter<'a, T: compositor_input::scrollbar_controller_boundary::ScrollbarTransform> {
    ids: Vec<ElementId>,
    controllers: &'a mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: Option<&'a mut HashSet<ElementId>>,
    client: &'a mut dyn ScrollbarAnimationControllerClient<Transform = T>,
}

impl<T: compositor_input::scrollbar_controller_boundary::ScrollbarTransform>
    compositor_input::scrollbar_flash::ScrollbarFlashContext for HostScrollbarFlashAdapter<'_, T>
{
    type ElementId = ElementId;

    fn controller_count(&self) -> usize {
        self.ids.len()
    }

    fn controller_element_id(&self, index: usize) -> ElementId {
        self.ids[index]
    }

    fn was_flashed(&self, element: ElementId) -> bool {
        self.flashed
            .as_deref()
            .is_some_and(|flashed| flashed.contains(&element))
    }

    fn notify_controller(&mut self, index: usize, did_scroll: bool) {
        let controller = self
            .controllers
            .get_mut(&self.ids[index])
            .expect("source scrollbar controller")
            .as_mut()
            .expect("source scrollbar controller dereference");
        if did_scroll {
            controller.DidScrollUpdate(self.client);
        } else {
            controller.WillUpdateScroll(self.client);
        }
    }

    fn mark_flashed(&mut self, element: ElementId) {
        self.flashed
            .as_deref_mut()
            .expect("once-per-controller mode requires flash state")
            .insert(element);
    }
}

fn FlashAllScrollbarsForHost(
    settings: &LayerTreeSettings,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    did_scroll: bool,
    client: &mut dyn ScrollbarAnimationControllerClient<
        Transform = impl compositor_input::scrollbar_controller_boundary::ScrollbarTransform,
    >,
) {
    assert!(settings.scrollbar_flash_after_any_scroll_update);
    let ids = controllers.keys().copied().collect();
    compositor_input::scrollbar_flash::FlashScrollbars(
        &mut HostScrollbarFlashAdapter {
            ids,
            controllers,
            flashed: None,
            client,
        },
        compositor_input::scrollbar_flash::ScrollbarFlashMode::EveryController,
        ElementId::default(),
        did_scroll,
    );
}
// Source: cc/trees/layer_tree_host_impl.cc:6335-6338.
fn EraseFlashedScrollbarsForHost(settings: &LayerTreeSettings, flashed: &mut HashSet<ElementId>) {
    assert!(settings.scrollbar_flash_once_after_scroll_update);
    flashed.clear();
}
// Source: cc/trees/layer_tree_host_impl.cc:6340-6363.
fn MaybeFlashAllScrollbarsOnceForHost(
    settings: &LayerTreeSettings,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &mut HashSet<ElementId>,
    tracking: ElementId,
    did_scroll: bool,
    client: &mut dyn ScrollbarAnimationControllerClient<
        Transform = impl compositor_input::scrollbar_controller_boundary::ScrollbarTransform,
    >,
) -> bool {
    assert!(settings.scrollbar_flash_once_after_scroll_update);
    let ids = controllers.keys().copied().collect();
    compositor_input::scrollbar_flash::FlashScrollbars(
        &mut HostScrollbarFlashAdapter {
            ids,
            controllers,
            flashed: Some(flashed),
            client,
        },
        compositor_input::scrollbar_flash::ScrollbarFlashMode::OncePerController,
        tracking,
        did_scroll,
    )
    .tracking_element_flashed
}
// Source: cc/trees/layer_tree_host_impl.cc:6306-6322.
fn MaybeFlashAllScrollbarsForHost(
    settings: &LayerTreeSettings,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &mut HashSet<ElementId>,
    tracking: ElementId,
    did_scroll: bool,
    client: &mut dyn ScrollbarAnimationControllerClient<
        Transform = impl compositor_input::scrollbar_controller_boundary::ScrollbarTransform,
    >,
) -> bool {
    let mut has_tracking_element_id_flashed = false;
    if settings.scrollbar_flash_after_any_scroll_update {
        FlashAllScrollbarsForHost(settings, controllers, did_scroll, client);
        has_tracking_element_id_flashed = true;
    } else if settings.scrollbar_flash_once_after_scroll_update {
        has_tracking_element_id_flashed = MaybeFlashAllScrollbarsOnceForHost(
            settings,
            controllers,
            flashed,
            tracking,
            did_scroll,
            client,
        );
    }
    has_tracking_element_id_flashed
}
// Source: cc/trees/layer_tree_host_impl.cc:5466-5472.
fn OnPageScaleUpdatedForHost(
    settings: &LayerTreeSettings,
    controllers: &mut HashMap<ElementId, Option<Box<ScrollbarAnimationController>>>,
    flashed: &mut HashSet<ElementId>,
    client: &mut dyn ScrollbarAnimationControllerClient<
        Transform = impl compositor_input::scrollbar_controller_boundary::ScrollbarTransform,
    >,
) {
    if settings.scrollbar_flash_once_after_scroll_update {
        EraseFlashedScrollbarsForHost(settings, flashed);
    }
    MaybeFlashAllScrollbarsForHost(
        settings,
        controllers,
        flashed,
        ElementId::default(),
        false,
        client,
    );
}

// Source input/runtime field borrows; no long-lived owner references.
mod input_mutation;
pub use input_mutation::HostImplMutationFacade;

mod input_mutation_bridges;

impl<'a, 'c> HostImplTreeHostFacade<'a, 'c> {
    fn WithControlsReceiver<SkRegion>(
        &mut self,
        receiver: &mut LayerTreeImpl,
        callback: impl FnOnce(
            &mut BrowserControlsOffsetManager,
            &mut HostImplBrowserControlsClient<'_, '_>,
        ) -> SkRegion,
    ) -> SkRegion {
        let active = self
            .active_tree_
            .ResolveMut(receiver)
            .expect("source nonnull active tree");
        let mut client = HostImplBrowserControlsClient {
            core: self.core.reborrow(),
            active_tree_: HostImplInputTree::Direct(active),
            pending_tree_: self.pending_tree_.RequireLiveTreeSlot(),
            recycle_tree_: self.recycle_tree_.RequireLiveTreeSlot(),
            scrollbar_animation_controllers_: &mut *self.scrollbar_animation_controllers_,
            image_animation_controller_: &mut *self.image_animation_controller_,
            context: &mut *self.context,
        };
        let manager = self
            .browser_controls_offset_manager_
            .as_mut()
            .expect("source browser controls manager");
        callback(manager, &mut client)
    }
}
impl HostImplTreeSlot<'_> {
    // Borrow precondition of the native two-raw-pointer call chain: the current
    // receiver is supplied explicitly, and PushPropertiesTo lends the other
    // source via WithBorrowedTree before invoking a target callback. Remaining
    // roles therefore have their real Resident/Direct allocation available.
    // Reserved here is a violated scope contract, never an absent native tree.
    fn RequireLiveTreeSlot(&mut self) -> HostImplInputTree<'_> {
        match self {
            Self::Resident(slot) => HostImplInputTree::Slot(&mut **slot),
            Self::Direct(tree) => HostImplInputTree::Direct(&mut **tree),
            Self::Reserved(id) => panic!(
                "tree {:?} must be supplied through synchronous WithBorrowedTree before sibling callback",
                id
            ),
        }
    }
}

mod input_host;

mod compositor_delegate_for_input;

// Source: cc/trees/layer_tree_impl.cc:1849-1958,1960-1985,2750-2752,
// 2788-2790,2826-2828,3043-3045. This temporary draw host holds only the
// existing mutation facade's live resident references and external services.
/// Per-call draw host: actual resident host field borrows plus the current
/// input owner's readonly output. No input flag/map or tree is copied.
struct HostImplDrawFacade<'a, 'h, 'c, 'v> {
    host: &'a mut HostImplMutationFacade<'h, 'c>,
    view: &'a crate::cc::input::input_handler::InputHandlerView<'v>,
}
impl<'a, 'h, 'c, 'v> std::ops::Deref for HostImplDrawFacade<'a, 'h, 'c, 'v> {
    type Target = HostImplMutationFacade<'h, 'c>;
    fn deref(&self) -> &Self::Target {
        self.host
    }
}
impl std::ops::DerefMut for HostImplDrawFacade<'_, '_, '_, '_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.host
    }
}
impl crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawHost
    for HostImplDrawFacade<'_, '_, '_, '_>
{
    fn DrawServices(
        &self,
    ) -> &dyn crate::cc::trees::layer_tree_impl::services::draw_host::LayerTreeDrawServices {
        self.host.context.services
    }
    fn settings(&self) -> &crate::cc::trees::layer_tree_settings::LayerTreeSettings {
        self.host.core.settings_
    }
    fn IsActiveTree(&self, id: crate::cc::trees::layer_tree_impl::services::LayerTreeId) -> bool {
        self.host.active_tree_.identity() == Some(id)
    }
    fn HasLayerTreeFrameSink(&self) -> bool {
        self.host.core.layer_tree_frame_sink_.is_some()
    }
    fn IsResourcelessSoftwareDraw(&self) -> bool {
        *self.host.core.resourceless_software_draw_
    }
    fn HasImageAnimationController(&self) -> bool {
        self.host.image_animation_controller_.is_some()
    }
    fn ViewTransitionCaptureAndDisplay(&self) -> bool {
        self.host.context.services.ViewTransitionCaptureAndDisplay()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.host.context.services.IsCCSlimmingEnabled()
    }
    fn DrawTransform(&self) -> &layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion> {
        self.host.core.external_transform_
    }
    fn external_viewport(&self) -> Rect {
        *self.host.core.external_viewport_
    }
    fn max_texture_size(&self) -> i32 {
        self.host.core.raster_caps_.max_texture_size
    }
    fn SetViewTransitionContentRect(
        &mut self,
        sequence: u32,
        id: &layerize_commit::property_types::ViewTransitionElementResourceId,
        rect: &RectF,
    ) {
        SetViewTransitionContentRectForHost(
            self.host.core.view_transition_content_rects_,
            sequence,
            id,
            rect,
        );
    }
    fn UpdateImageAnimationStateFromDrivers(&mut self, receiver: &mut LayerTreeImpl) {
        let drivers = GatherAnimatedImageDriverStateForTrees(
            self.host.active_tree_.Resolve(receiver).unwrap(),
            self.host.pending_tree_.Resolve(receiver),
            self.host.recycle_tree_.Resolve(receiver),
        );
        UpdateImageAnimationStateForHost(
            self.host.active_tree_.ResolveMut(receiver).unwrap(),
            self.host.core.settings_,
            self.host.core.impl_thread_phase_,
            *self.host.core.delegate_,
            self.host.core.latency_info_swap_promise_monitor_,
            self.host.core.events_metrics_manager_,
            self.host.image_animation_controller_,
            &drivers,
            self.host.context,
        );
    }
    fn DidModifyTilePriorities(&mut self, pending_update_tiles: bool) {
        DidModifyTilePrioritiesForHost(
            self.host.core.settings_,
            self.host.core.tile_priorities_dirty_,
            self.host.core.tile_manager_,
            *self.host.core.delegate_,
            pending_update_tiles,
            self.host.context,
        );
    }
    fn TraceLayersUpdatedCount(&self, count: usize) {
        self.host.context.services.TraceLayersUpdatedCount(count);
    }
}
// Borrowed native receiver/owner slots for source LayerTreeImpl::IsRecycleTree.
struct HostImplPictureReadContext<'a> {
    receiver: &'a LayerTreeImpl,
    recycle: Option<&'a LayerTreeImpl>,
}
impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext
    for HostImplPictureReadContext<'_>
{
    fn IsRecycleTree(&self) -> bool {
        self.recycle.is_some_and(|tree| tree.id == self.receiver.id)
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:788-799.
fn GatherAnimatedImageDriverStateForTrees(
    active: &LayerTreeImpl,
    pending: Option<&LayerTreeImpl>,
    recycle: Option<&LayerTreeImpl>,
) -> compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap {
    let mut result = compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap::default();
    active.AnnotateAnimatedImages(
        &mut result,
        &HostImplPictureReadContext {
            receiver: active,
            recycle,
        },
    );
    if let Some(tree) = pending {
        tree.AnnotateAnimatedImages(
            &mut result,
            &HostImplPictureReadContext {
                receiver: tree,
                recycle,
            },
        );
    }
    if let Some(tree) = recycle {
        tree.AnnotateAnimatedImages(
            &mut result,
            &HostImplPictureReadContext {
                receiver: tree,
                recycle,
            },
        );
    }
    result
}
// Source: cc/trees/layer_tree_impl.cc:1947-1951; live client required by native
// ImageAnimationController's retained scheduler, without any input owner.
fn UpdateImageAnimationStateForHost(
    active_tree: &mut LayerTreeImpl,
    settings: &LayerTreeSettings,
    phase: &ImplThreadPhase,
    delegate: HostImplDelegateId,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    images: &mut Option<Box<ImageAnimationController>>,
    drivers: &compositor_layers::cc::trees::image_animation_controller::image_animation::AnimatedImageDriverMap,
    context: &mut HostImplContext<'_>,
) {
    let mut client = HostImplImageAnimationClient {
        active_tree,
        settings,
        phase,
        delegate,
        monitors,
        events,
        context,
    };
    images
        .as_mut()
        .unwrap()
        .UpdateStateFromDrivers(drivers, &mut client);
}
// Source: cc/trees/layer_tree_host_impl.cc:2354-2359.
fn SetViewTransitionContentRectForHost(
    rects: &mut HashMap<u32, HostViewTransitionElementResourceRects>,
    sequence: u32,
    id: &layerize_commit::property_types::ViewTransitionElementResourceId,
    rect: &RectF,
) {
    rects
        .entry(sequence)
        .or_default()
        .entry(*id)
        .or_insert(*rect);
}

mod input_scrollbar;

mod input_notification;
use input_notification::NotifyInputEventForHost;

// Source: cc/trees/layer_tree_host_impl.cc:5228-5237,1592-1594.
// Source Rect return values are read at each call, never retained as host state.
fn SetFullViewportDamageForViewport(
    internal: Rect,
    external: Rect,
    damage: &mut Rect,
) {
    let origin = internal.origin();
    let viewport = LayerTreeImpl::GetDeviceViewportForRects(internal, external);
    damage.Union(Rect::new(
        origin.x(),
        origin.y(),
        viewport.width,
        viewport.height,
    ));
}
// Source: cc/input/scroll_elasticity_helper.cc:97-108,119-330.
// All contexts below are borrowed for one helper call. The stored helper owns
// only the source non-owning host identity; no host/tree state is retained.
mod elasticity;

mod generate_frame;

// Source owner split for PictureLayerImpl's synchronous per-call environment.
// The slot conversion lends resident fields; Selected carries identity only.
impl HostImplTreeSlot<'_> {
    fn PictureSlot(&mut self) -> crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot<'_> {
        use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot as Slot;
        match self {
            Self::Resident(slot) => Slot::Resident(&mut **slot),
            Self::Direct(tree) => Slot::Direct(&mut **tree),
            Self::Reserved(id) => Slot::Selected(*id),
        }
    }
}

impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost
    for HostImplTreeHostFacade<'_, '_>
{
    fn WithPictureContextParts(
        &mut self,
        selected: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        callback: &mut dyn FnMut(
            &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
        ),
    ) {
        let fields = crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields {
            owner_id: *self.core.owner_id_,
            selected_id: selected,
            active: self.active_tree_.PictureSlot(),
            pending: self.pending_tree_.PictureSlot(),
            recycle: self.recycle_tree_.PictureSlot(),
            settings: self.core.settings_,
            debug_state: self.core.debug_state_,
            raster_caps: self.core.raster_caps_,
            global_tile_state: self.core.global_tile_state_,
            resource_pool: self.core.resource_pool_,
            resource_provider: self.core.resource_provider_,
            layer_context: self.core.layer_context_,
            latency_monitors: self.core.latency_info_swap_promise_monitor_,
            events_metrics: self.core.events_metrics_manager_,
            tile_manager: self.core.tile_manager_,
            image_animation_controller: self.image_animation_controller_,
            paint_worklet_tracker: self.core.paint_worklet_tracker_,
            requires_high_res_to_draw: self.core.requires_high_res_to_draw_,
            external_viewport: self.core.external_viewport_,
            viewport_rect_for_tile_priority: self.core.viewport_rect_for_tile_priority_,
            layer_tree_frame_sink: self.core.layer_tree_frame_sink_,
            current_begin_frame_tracker: self.core.current_begin_frame_tracker_,
            delegate: *self.core.delegate_,
            input_view: self.input_delegate_.as_deref().map(|input| input.View()),
            services: self.context.services,
            ui_resources: self.core.ui_resource_map_,
        };
        crate::runtime::host_picture::WithPictureContextParts(fields, callback)
    }
}

impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost
    for HostImplDrawFacade<'_, '_, '_, '_>
{
    fn WithPictureContextParts(
        &mut self,
        selected: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
        callback: &mut dyn FnMut(
            &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
        ),
    ) {
        let fields = crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields {
            owner_id: *self.host.core.owner_id_,
            selected_id: selected,
            active: self.host.active_tree_.PictureSlot(),
            pending: self.host.pending_tree_.PictureSlot(),
            recycle: self.host.recycle_tree_.PictureSlot(),
            settings: self.host.core.settings_,
            debug_state: self.host.core.debug_state_,
            raster_caps: self.host.core.raster_caps_,
            global_tile_state: self.host.core.global_tile_state_,
            resource_pool: self.host.core.resource_pool_,
            resource_provider: self.host.core.resource_provider_,
            layer_context: self.host.core.layer_context_,
            latency_monitors: self.host.core.latency_info_swap_promise_monitor_,
            events_metrics: self.host.core.events_metrics_manager_,
            tile_manager: self.host.core.tile_manager_,
            image_animation_controller: self.host.image_animation_controller_,
            paint_worklet_tracker: self.host.core.paint_worklet_tracker_,
            requires_high_res_to_draw: self.host.core.requires_high_res_to_draw_,
            external_viewport: self.host.core.external_viewport_,
            viewport_rect_for_tile_priority: self.host.core.viewport_rect_for_tile_priority_,
            layer_tree_frame_sink: self.host.core.layer_tree_frame_sink_,
            current_begin_frame_tracker: self.host.core.current_begin_frame_tracker_,
            delegate: *self.host.core.delegate_,
            input_view: Some(self.view.reborrow()),
            services: self.host.context.services,
            ui_resources: self.host.core.ui_resource_map_,
        };
        crate::runtime::host_picture::WithPictureContextParts(fields, callback)
    }
}

use crate::cc::trees::layer_tree_impl::services::LayerTreeId;
use crate::cc::input::input_handler::InputHandlerView;
// Source host queries used by the call-scoped PictureLayerImpl environment.
// This split holds resident field references only. Selected is an existence
// identity for the actual tree already mutably lent to its native caller.
struct HostPictureTreeRead<'a> {
    id: Option<LayerTreeId>,
    tree: Option<&'a LayerTreeImpl>,
}
impl<'a> HostPictureTreeRead<'a> {
    fn FromSlot(slot: &'a crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot<'_>) -> Self {
        use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot::*;
        match slot {
            Resident(slot) => Self {
                id: slot.as_ref().map(|tree| tree.id),
                tree: slot.as_deref(),
            },
            Direct(tree) => Self {
                id: Some(tree.id),
                tree: Some(tree),
            },
            Selected(id) => Self {
                id: Some(*id),
                tree: None,
            },
        }
    }
}
struct HostPictureReadHost<'a> {
    active: &'a HostPictureTreeRead<'a>,
    pending: &'a HostPictureTreeRead<'a>,
    recycle: &'a HostPictureTreeRead<'a>,
    settings: &'a LayerTreeSettings,
    debug: &'a LayerTreeDebugState,
    caps: &'a RasterCapabilities,
    global: &'a crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    high_res: &'a bool,
    viewport_priority: &'a Rect,
    external_viewport: &'a Rect,
    sink: &'a Option<HostImplFrameSinkId>,
    frame_tracker: &'a BeginFrameTracker,
    input: Option<InputHandlerView<'a>>,
    delegate: HostImplDelegateId,
    environment: &'a dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReadEnvironment,
    ui_resources: &'a dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostUIResourceRead,
}
impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost for HostPictureReadHost<'_>
where
    <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
    fn ResourceIdForUIResource(&self,id:crate::cc::trees::layer_tree_impl::services::UIResourceId)->crate::cc::trees::layer_tree_impl::services::ResourceId{self.ui_resources.ResourceIdForUIResource(id)}
    fn GetUIResourceSize(&self,id:crate::cc::trees::layer_tree_impl::services::UIResourceId)->Size{self.ui_resources.GetUIResourceSize(id)}
    // Source: cc/trees/layer_tree_host_impl.cc:2009-2024,3492-3514.
    fn GetMSAASampleCountForRaster(&self,list:&<crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList,selected:LayerTreeId,device_scale:&f32)->i32{
        RasterMSAASampleCountForHost(list,self.caps,self.settings,||self.environment.IsLowEndDevice(),||{
            let scale_tree=if self.pending.id.is_some(){self.pending}else{self.active};
            if scale_tree.id==Some(selected){*device_scale}else{scale_tree.tree.expect("actual native scale tree").device_scale_factor()}
        })
    }
    // Source: cc/trees/layer_tree_host_impl.cc:1922-1932,1947-1968.
    fn GetTargetColorParams(&self,usage:ContentColorUsage,selected:LayerTreeId,display_colors:&compositor_values::display_color_spaces::RasterDisplayColorSpaces)->crate::runtime::paint::TargetColorParams{
        TargetColorParamsForHost(*self.sink,usage,self.environment,||{
            let color_tree=if self.pending.id.is_some(){self.pending}else{self.active};
            if color_tree.id==Some(selected){display_colors.clone()}
            else if let Some(tree)=color_tree.tree{tree.display_color_spaces().clone()}
            else{compositor_values::display_color_spaces::RasterDisplayColorSpaces::default()}
        })
    }
    // Source: cc/trees/layer_tree_host_impl.h:482-483; cc/trees/layer_tree_impl.h:207-216.
    fn IsSyncTree(&self,id:LayerTreeId)->bool{if self.settings.commit_to_active_tree{self.IsActiveTree(id)}else{self.IsPendingTree(id)}}
    fn TreeAnimationsInVizInVizProcess(&self)->bool{self.settings.TreeAnimationsInVizInVizProcess(self.environment.SettingsFeatures())}
    fn IsActiveTree(&self,id:LayerTreeId)->bool{self.active.id==Some(id)}
    fn IsPendingTree(&self,id:LayerTreeId)->bool{self.pending.id==Some(id)}
    fn IsRecycleTree(&self,id:LayerTreeId)->bool{self.recycle.id==Some(id)}
    // Source: cc/trees/layer_tree_host_impl.cc:2026-2028.
    fn HasPendingTree(&self)->bool{self.pending.id.is_some()}
    fn settings(&self)->&LayerTreeSettings{self.settings}
    fn debug_state(&self)->&LayerTreeDebugState{self.debug}
    fn raster_caps(&self)->&RasterCapabilities{self.caps}
    fn IsCCSlimmingEnabled(&self)->bool{self.environment.IsCCSlimmingEnabled()}
    fn TreesInVizInClientProcess(&self)->bool{self.settings.TreesInVizInClientProcess(self.environment.SettingsFeatures())}
    // Source: cc/trees/layer_tree_host_impl.cc:6241-6243.
    fn IsReadyToActivate(&self)->bool{self.environment.IsReadyToActivate(self.delegate)}
    // Source: cc/trees/layer_tree_host_impl.cc:3987-3993; input_handler.cc:1616-1637.
    fn GetActivelyScrollingType(&self,selected_scroll_tree:&crate::cc::trees::property_tree::ScrollTree)->crate::cc::input::actively_scrolling_type::ActivelyScrollingType{
        let Some(input)=self.input.as_ref()else{return crate::cc::input::actively_scrolling_type::ActivelyScrollingType::kNone;};
        let active_scroll=self.active.tree.map(|tree|tree.property_trees().scroll_tree()).unwrap_or(selected_scroll_tree);
        input.GetActivelyScrollingTypeForTree(active_scroll,self.settings)
    }
    fn ViewportRectForTilePriority(&self)->Rect{*self.viewport_priority}
    // Source: cc/trees/layer_tree_impl.cc:3202-3225.
    fn SmoothnessTakesPriority(&self)->bool{self.global.tree_priority==crate::cc::tiles::tile_priority::TreePriority::SMOOTHNESS_TAKES_PRIORITY}
    // Source: cc/trees/layer_tree_host_impl.cc:5522-5526.
    fn CurrentBeginFrameArgs(&self)->&compositor_scheduler::begin_frame::BeginFrameArgs{self.frame_tracker.DangerousMethodCurrentOrLast()}
    fn UseGpuRasterization(&self)->bool{self.caps.use_gpu_rasterization}
    fn RequiresHighResToDraw(&self)->bool{*self.high_res}
    fn global_tile_state(&self)->&crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority{self.global}
    // Source: cc/trees/layer_tree_host_impl.cc:3980-3985.
    fn IsPinchGestureActive(&self)->bool{self.input.as_ref().is_some_and(|input|input.PinchGestureActive())}
    fn external_viewport(&self)->Rect{*self.external_viewport}
}

/// Borrow-only registration field projection. Decisions are the canonical
/// HostImpl source helpers above, not runtime/service implementations.
pub struct HostPictureRegistration<'a>(
    pub crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationFields<'a>,
);
struct HostPictureRegistrationEffects<'a> {
    owner: HostImplWeak,
    mutator: &'a mut crate::runtime::input::MutatorHost,
    services: &'a mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationServices,
}
impl compositor_input::scrollbar_controller_boundary::ScrollbarRegistrationHost
    for HostPictureRegistrationEffects<'_>
{
    fn PostDelayedAutoscrollTask(
        &mut self,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
        delay: TimeDelta,
    ) {
        self.services
            .PostDelayedAutoscrollTask(self.owner.clone(), task, delay)
    }
    fn ScrollAnimationAbort(&mut self, id: ElementId) {
        self.services.ScrollAnimationAbort(self.mutator, id)
    }
}
impl crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarRegistrationHost
    for HostPictureRegistration<'_>
{
    // Source: cc/trees/layer_tree_host_impl.cc:5410-5416.
    fn DidRegisterScrollbarLayer(&mut self, id: ElementId, orientation: ScrollbarOrientation) {
        if let Some(input) = self.0.input_controller.as_deref_mut() {
            let mut effects = HostPictureRegistrationEffects {
                owner: self.0.owner.clone(),
                mutator: self.0.mutator,
                services: self.0.services,
            };
            input.DidRegisterScrollbar(&mut effects, id, orientation);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5418-5431.
    fn DidUnregisterScrollbarLayer(
        &mut self,
        id: ElementId,
        orientation: ScrollbarOrientation,
        client: &mut dyn compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient,
    ) {
        let empty = client.ScrollbarsFor(id).is_empty();
        RemoveUnregisteredScrollbarStateAfterQueryForHost(
            empty,
            self.0.controllers,
            self.0.flashed,
            self.0.previously_visible,
            self.0.accumulated,
            id,
        );
        if let Some(input) = self.0.input_controller.as_deref_mut() {
            let mut effects = HostPictureRegistrationEffects {
                owner: self.0.owner.clone(),
                mutator: self.0.mutator,
                services: self.0.services,
            };
            input.DidUnregisterScrollbar(&mut effects, id, orientation);
        }
    }
    // Source: cc/trees/layer_tree_host_impl.cc:5389-5408.
    fn RegisterScrollbarAnimationController(
        &mut self,
        id: ElementId,
        opacity: f32,
        tree: &dyn crate::cc::trees::layer_tree_impl::services::ScrollbarControllerTree,
        client: &mut dyn compositor_input::scrollbar_controller_boundary::ScrollbarInitializationClient,
    ) {
        if ScrollbarControllerElementIdForTree(tree, self.0.controllers, id)
            .and_then(|key| self.0.controllers.get(&key).unwrap().as_ref())
            .is_some()
        {
            return;
        }
        RegisterScrollbarControllerAfterLookupForHost(
            self.0.settings,
            self.0.controllers,
            self.0.flashed,
            self.0.previously_visible,
            id,
            opacity,
            client,
        );
    }
}

/// Native other-tree pointer and current readonly host facts, lent only during
/// the source Picture call. All getters enter the original resident objects.
struct HostPictureSiblingTree<'a,
> {
    tree: &'a LayerTreeImpl,
    host: &'a dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
}
impl
    layerize_commit::push_properties::MainLayerImplTree for HostPictureSiblingTree<'_>
{
    fn source_frame_number(&self) -> i32 {
        self.tree.source_frame_number()
    }
}
impl
    compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadContext for HostPictureSiblingTree<'_>
{
    fn IsRecycleTree(&self) -> bool {
        self.host.IsRecycleTree(self.tree.id)
    }
}
impl
    compositor_layers::cc::layers::layer_impl::context::LayerImplReadTree for HostPictureSiblingTree<'_>
{
    fn id(&self) -> LayerTreeId {
        self.tree.id
    }
    fn IsActiveTree(&self) -> bool {
        self.host.IsActiveTree(self.tree.id)
    }
    fn TreesInVizInClientProcess(&self) -> bool {
        self.host.TreesInVizInClientProcess()
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.host.IsCCSlimmingEnabled()
    }
    fn property_trees(&self) -> &crate::cc::trees::layer_tree_impl::services::PropertyTreesFor {
        self.tree.property_trees()
    }
    fn settings(&self) -> &LayerTreeSettings {
        self.host.settings()
    }
    fn debug_state(&self) -> &LayerTreeDebugState {
        self.host.debug_state()
    }
    fn device_scale_factor(&self) -> f32 {
        self.tree.device_scale_factor()
    }
    fn max_texture_size(&self) -> i32 {
        self.host.raster_caps().max_texture_size
    }
    fn current_page_scale_factor(&self) -> f32 {
        self.tree
            .page_scale_factor()
            .Current(self.host.IsActiveTree(self.tree.id))
    }
    fn LifecycleAllowsPropertyTreeAccess(&self) -> bool {
        self.tree.LifecycleAllowsPropertyTreeAccess()
    }
}
impl
    compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplReadTree
    for HostPictureSiblingTree<'_>
{
    fn raster_caps(&self) -> &RasterCapabilities {
        self.host.raster_caps()
    }
    fn GetMSAASampleCountForRaster(
        &self,
        list:&<crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList,
    ) -> i32 {
        self.host
            .GetMSAASampleCountForRaster(list, self.tree.id, &self.tree.device_scale_factor())
    }
    fn GetTargetColorParams(&self, usage: ContentColorUsage) -> crate::runtime::paint::TargetColorParams {
        self.host
            .GetTargetColorParams(usage, self.tree.id, self.tree.display_color_spaces())
    }
    fn ViewportRectForTilePriority(&self) -> Rect {
        // Source: cc/trees/layer_tree_impl.cc:2204-2211. This read facet is
        // the Rust borrow split of the selected LayerTreeImpl, so preserve the
        // tree method's device-viewport fallback when no external constraint
        // was supplied by the embedder.
        let viewport = self.host.ViewportRectForTilePriority();
        if viewport.IsEmpty() {
            self.GetDeviceViewport()
        } else {
            viewport
        }
    }
    fn IsReadyToActivate(&self) -> bool {
        self.host.IsReadyToActivate()
    }
    fn HasPendingTree(&self) -> bool {
        self.host.HasPendingTree()
    }
    fn GetActivelyScrollingType(
        &self,
    ) -> crate::cc::input::actively_scrolling_type::ActivelyScrollingType {
        self.host
            .GetActivelyScrollingType(self.tree.property_trees().scroll_tree())
    }
    fn SmoothnessTakesPriority(&self) -> bool {
        self.host.SmoothnessTakesPriority()
    }
    fn CurrentBeginFrameArgs(&self) -> &BeginFrameArgs {
        self.host.CurrentBeginFrameArgs()
    }
    fn UseGpuRasterization(&self) -> bool {
        self.host.UseGpuRasterization()
    }
    fn RequiresHighResToDraw(&self) -> bool {
        self.host.RequiresHighResToDraw()
    }
    fn global_tile_state(
        &self,
    ) -> &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority {
        self.host.global_tile_state()
    }
    fn IsPendingTree(&self) -> bool {
        self.host.IsPendingTree(self.tree.id)
    }
    fn IsSyncTree(&self) -> bool {
        self.host.IsSyncTree(self.tree.id)
    }
    fn PinchGestureActive(&self) -> bool {
        self.host.IsPinchGestureActive()
    }
    fn device_viewport_rect_changed(&self) -> bool {
        self.tree.device_viewport_rect_changed()
    }
    fn GetDeviceViewport(&self) -> Rect {
        LayerTreeImpl::GetDeviceViewportForRects(
            self.tree.internal_device_viewport(),
            self.host.external_viewport(),
        )
    }
    fn PageScaleTransformNode(
        &self,
    ) -> Option<&crate::cc::trees::transform_node::TransformNode<layerize_commit::transform::Transform<crate::runtime::skia::SkRegion>>>
    {
        self.tree.PageScaleTransformNode()
    }
    fn external_page_scale_factor(&self) -> f32 {
        self.tree.external_page_scale_factor()
    }
}
/// Exactly the three original resident tree roles. These stack values contain
/// references only, not cloned layer lists, property trees or client metadata.
struct HostPictureSiblingQueries<'a,
> {
    active: Option<HostPictureSiblingTree<'a>>,
    pending: Option<HostPictureSiblingTree<'a>>,
    recycle: Option<HostPictureSiblingTree<'a>>,
}
impl HostPictureSiblingQueries<'_> {
    fn PictureByClient(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
    ) -> (
        &crate::cc::layers::picture_layer_impl::PictureLayerImpl,
        &HostPictureSiblingTree<'_>,
    ) {
        for sibling in [&self.active, &self.pending, &self.recycle]
            .into_iter()
            .flatten()
        {
            for picture in sibling.tree.picture_layers() {
                if picture.identity().stable as u64 == id.0 {
                    return (picture, sibling);
                }
            }
        }
        panic!(
            "native client must belong to an actual other-tree resident; selected receiver resolves itself"
        )
    }
    fn PictureByIdentity(
        &self,
        id: crate::cc::layers::picture_layer_impl::PictureLayerImplId,
    ) -> (
        &crate::cc::layers::picture_layer_impl::PictureLayerImpl,
        &HostPictureSiblingTree<'_>,
    ) {
        let (picture, tree) = self.PictureByClient(
            compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId(id.stable as u64),
        );
        assert_eq!(picture.identity(), id, "native stable Picture identity");
        (picture, tree)
    }
}
impl compositor_tile::picture_layer_tiling_types::PictureLayerTilingQueries
    for HostPictureSiblingQueries<'_> {
    fn WithClient(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
        callback: &mut dyn FnMut(
            &dyn crate::cc::tiles::picture_layer_tiling::PictureLayerTilingClient,
        ),
    ) {
        let (picture, tree) = self.PictureByClient(id);
        let client = crate::cc::layers::picture_layer_impl::PictureTilingReadClient::new(
            picture.ReadView(tree),
        );
        callback(&client)
    }
    fn PaintWorkletRecordsForClient(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
    ) -> &compositor_layers::cc::layers::picture_layer_impl::context::PaintWorkletRecordMap::<crate::runtime::paint::CpuWorkletInput, crate::runtime::paint::CpuPaintRecord<crate::runtime::skia::SkRegion>> {
        self.PictureByClient(id).0.GetPaintWorkletRecordMap()
    }
    fn TilingById(
        &self,
        id: compositor_tile::tile_types::PictureLayerTilingId,
    ) -> &crate::cc::tiles::picture_layer_tiling::PictureLayerTiling {
        for sibling in [&self.active, &self.pending, &self.recycle]
            .into_iter()
            .flatten()
        {
            for picture in sibling.tree.picture_layers() {
                if let Some(tiling) = picture.picture_layer_tiling_set().TilingByIdIfPresent(id) {
                    return tiling;
                }
            }
        }
        panic!("native other-tree tiling identity must be resident")
    }
    fn IsClientOnActiveOrPendingTree(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
    ) -> bool {
        [&self.active, &self.pending]
            .into_iter()
            .flatten()
            .any(|sibling| {
                sibling
                    .tree
                    .picture_layers()
                    .any(|picture| picture.identity().stable as u64 == id.0)
            })
    }
    fn TilingStateForClientAndScale(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
        scale: f32,
    ) -> Option<&crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState> {
        self.PictureByClient(id)
            .0
            .picture_layer_tiling_set()
            .FindTilingWithScaleKeyRef(scale)
            .map(|tiling| &**tiling)
    }
    fn PendingInvalidationById(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PendingInvalidationId,
    ) -> &Region<crate::runtime::skia::SkRegion> {
        self.PictureByClient(compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId(id.0))
            .0
            .InvalidationForTesting()
    }
}

struct HostPictureMutableHost<'a> {
    image_animation: &'a mut Option<Box<ImageAnimationController>>,
    worklets: &'a mut AnimatedPaintWorkletTracker,
    checker: compositor_tile::tile_manager_services::CheckerImageTrackerId,
    delegate: HostImplDelegateId,
    services: &'a mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureMutationServices,
}
impl
    compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost for HostPictureMutableHost<'_>
{
    // Source: cc/trees/layer_tree_host_impl.cc:6245-6248.
    fn RequestImplSideInvalidationForRerasterTiling(&mut self) {
        self.services
            .RequestImplSideInvalidation(self.delegate, true)
    }
    // Source: cc/trees/layer_tree_host_impl.h:584-586,862-864.
    fn image_animation_controller(&mut self) -> &mut ImageAnimationController {
        self.image_animation
            .as_deref_mut()
            .expect("source dereferenced image animation controller")
    }
    fn paint_worklet_tracker(&mut self) -> &mut AnimatedPaintWorkletTracker {
        self.worklets
    }
    // Source: cc/trees/layer_tree_host_impl.cc:4825-4829; tile_manager.h:226-228.
    // Only the immutable native checker pointer identity is split from the
    // resident manager, whose mutable allocation/release fields are lent apart.
    fn UpdateImageDecodingHints(
        &mut self,
        modes: compositor_layers::cc::layers::picture_layer_impl::context::PictureImageDecodingModeMap,
    ) {
        self.services
            .UpdateCheckerImageDecodingHints(self.checker, modes)
    }
}
struct HostPictureTileTrace<'a>(&'a dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices);
impl compositor_tile::tile_types::TileTraceContext for HostPictureTileTrace<'_> {
    fn MakeDictIntoImplicitSnapshotWithCategory<V: PropertyTrace>(
        &self,
        category: &str,
        value: &mut V,
        name: &str,
        id: compositor_tile::tile_types::TileTraceId,
    ) {
        self.0.MakeTileTrace(category, value, name, id)
    }
    fn TraceTileDeleted(
        &self,
        category: &str,
        event: &str,
        id: compositor_tile::tile_types::TileTraceId,
        flow: &str,
    ) {
        self.0.TraceTileDeleted(category, event, id, flow)
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:4274-4290. Source body shared by the
// complete owner and selected TileRelease continuation; only borrow is split.
fn RequestRedrawWithPictureServices(
    settings: &LayerTreeSettings,
    delegate: HostImplDelegateId,
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    events: &mut crate::runtime::host_owners::EventsMetricsManager,
    animation_only: bool,
    skip_if_inside_draw: bool,
    services: &mut (impl crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRedrawServices + ?Sized),
) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
    if skip_if_inside_draw && services.DelegateIsInsideDraw(delegate) {
        return Vec::new();
    }
    let promises = NotifyLatencyMonitorsWithPictureServices(monitors, services);
    services.SaveActiveEventMetrics(events);
    if settings.TreesInVizInClientProcess(services.SettingsFeatures()) {
        if !animation_only
            || !settings.TreeAnimationsInVizInClientProcess(services.SettingsFeatures())
        {
            services.DelegateSetNeedsRedrawOnImplThread(delegate);
        }
    } else {
        services.DelegateSetNeedsRedrawOnImplThread(delegate);
    }
    promises
}
fn NotifyLatencyMonitorsWithPictureServices(
    monitors: &BTreeSet<HostImplLatencyMonitorId>,
    services: &mut (impl crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRedrawServices + ?Sized),
) -> Vec<Box<layerize_commit::swap_promise::SwapPromise>> {
    monitors
        .iter()
        .filter_map(|&monitor| services.NotifyLatencyInfoSwapPromiseMonitor(monitor))
        .collect()
}
struct HostFullPictureRedraw<'a>(&'a mut dyn HostImplServices);
impl crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRedrawServices
    for HostFullPictureRedraw<'_>
{
    fn SettingsFeatures(&self) -> &dyn compositor_scheduler::settings::LayerTreeSettingsFeatures {
        self.0.SettingsFeatures()
    }
    fn DelegateIsInsideDraw(&self, d: HostImplDelegateId) -> bool {
        self.0.DelegateIsInsideDraw(d)
    }
    fn NotifyLatencyInfoSwapPromiseMonitor(
        &mut self,
        id: HostImplLatencyMonitorId,
    ) -> Option<Box<layerize_commit::swap_promise::SwapPromise>> {
        self.0.NotifyLatencyInfoSwapPromiseMonitor(id)
    }
    fn SaveActiveEventMetrics(&mut self, events: &mut crate::runtime::host_owners::EventsMetricsManager) {
        self.0.SaveActiveEventMetrics(events)
    }
    fn DelegateSetNeedsRedrawOnImplThread(&mut self, d: HostImplDelegateId) {
        self.0.DelegateSetNeedsRedrawOnImplThread(d)
    }
}

struct HostPictureReleaseParts<'a,
> {
    settings: &'a LayerTreeSettings,
    delegate: HostImplDelegateId,
    monitors: &'a BTreeSet<HostImplLatencyMonitorId>,
    events: &'a mut crate::runtime::host_owners::EventsMetricsManager,
    pool: &'a mut Option<Box<crate::cc::resources::resource_pool::ResourcePool>>,
    provider: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
    layer_context: &'a mut Option<Box<crate::runtime::host_owners::LayerContext>>,
    sink: &'a Option<HostImplFrameSinkId>,
    latency_promises: &'a mut Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
    services: &'a mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReleaseServices,
}
struct HostPictureTileRelease<'a,
    'b,
> {
    parts: &'a mut HostPictureReleaseParts<'b>,
    trace: &'a dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices,
    tiling: &'a crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
    notification:
        Option<&'a mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureReleasedTileClient>,
}
impl compositor_tile::tile_types::TileTraceContext for HostPictureTileRelease<'_, '_>
{
    fn MakeDictIntoImplicitSnapshotWithCategory<V: PropertyTrace>(
        &self,
        category: &str,
        value: &mut V,
        name: &str,
        id: compositor_tile::tile_types::TileTraceId,
    ) {
        self.trace.MakeTileTrace(category, value, name, id)
    }
    fn TraceTileDeleted(
        &self,
        category: &str,
        event: &str,
        id: compositor_tile::tile_types::TileTraceId,
        flow: &str,
    ) {
        self.trace.TraceTileDeleted(category, event, id, flow)
    }
}
impl compositor_tile::tile_manager_services::TileReleaseRuntime for HostPictureTileRelease<'_, '_>
{
    fn ResourcePoolMutable(
        &mut self,
        id: compositor_resource::resource_pool_boundary::ResourcePoolId,
    ) -> &mut crate::cc::resources::resource_pool::ResourcePool {
        let pool = self
            .parts
            .pool
            .as_deref_mut()
            .expect("source initialized resource pool");
        assert_eq!(
            pool.identity(),
            id,
            "source manager references this resident pool"
        );
        pool
    }
    // Source: cc/trees/layer_tree_host_impl.cc:2068-2108. Same source phase
    // after the selected current Picture has been located by the native caller.
    fn NotifyTileStateChanged(
        &mut self,
        _client: compositor_tile::tile_manager_services::TileManagerClientId,
        tile: &crate::cc::tiles::tile::Tile,
        damage: bool,
        redraw: bool,
    ) {
        self.parts.NotificationParts().Notify(
            self.tiling,
            self.notification.as_mut().map(|notification| {
                &mut **notification
                    as &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureReleasedTileClient
            }),
            tile,
            damage,
            redraw,
        );
    }
}
struct HostPictureTilingEnvironment<'a,
> {
    queries: HostPictureSiblingQueries<'a>,
    manager: &'a mut crate::cc::tiles::tile_manager::TileManager,
    tile_services: &'a mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices,
    release: HostPictureReleaseParts<'a>,
}
impl compositor_tile::picture_layer_tiling_types::PictureLayerTilingQueries
    for HostPictureTilingEnvironment<'_> {
    fn WithClient(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
        callback: &mut dyn FnMut(
            &dyn crate::cc::tiles::picture_layer_tiling::PictureLayerTilingClient,
        ),
    ) {
        self.queries.WithClient(id, callback)
    }
    fn PaintWorkletRecordsForClient(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
    ) -> &compositor_layers::cc::layers::picture_layer_impl::context::PaintWorkletRecordMap::<crate::runtime::paint::CpuWorkletInput, crate::runtime::paint::CpuPaintRecord<crate::runtime::skia::SkRegion>>
    {
        self.queries.PaintWorkletRecordsForClient(id)
    }
    fn TilingById(
        &self,
        id: compositor_tile::tile_types::PictureLayerTilingId,
    ) -> &crate::cc::tiles::picture_layer_tiling::PictureLayerTiling {
        self.queries.TilingById(id)
    }
    fn IsClientOnActiveOrPendingTree(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
    ) -> bool {
        self.queries.IsClientOnActiveOrPendingTree(id)
    }
    fn TilingStateForClientAndScale(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId,
        scale: f32,
    ) -> Option<&crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState> {
        self.queries.TilingStateForClientAndScale(id, scale)
    }
    fn PendingInvalidationById(
        &self,
        id: compositor_tile::picture_layer_tiling_types::PendingInvalidationId,
    ) -> &Region<crate::runtime::skia::SkRegion> {
        self.queries.PendingInvalidationById(id)
    }
}
impl compositor_tile::picture_layer_tiling_types::PictureLayerTileDestroyer
    for HostPictureTilingEnvironment<'_> {
    fn RebindTileWithManager(
        &mut self,
        old: compositor_tile::tile_types::TileId,
        new: compositor_tile::tile_types::TileId,
    ) {
        self.manager.RebindTile(old, new)
    }
    fn DestroyTileWithManager(
        &mut self,
        id: compositor_tile::tile_types::TileManagerId,
        tile: &mut crate::cc::tiles::tile::Tile,
        tiling: &crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
    ) {
        assert_eq!(
            self.manager.identity(),
            id,
            "same canonical resident manager"
        );
        self.manager.DestroyTileWithRelease(
            tile,
            &mut HostPictureTileRelease {
                parts: &mut self.release,
                trace: self.tile_services,
                tiling,
                notification: None,
            },
        );
    }
}
impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment
    for HostPictureTilingEnvironment<'_> {
    fn TwinLayerRead(
        &self,
        id: crate::cc::layers::picture_layer_impl::PictureLayerImplId,
    ) -> crate::cc::layers::picture_layer_impl::PictureLayerImplReadView<'_> {
        let (picture, tree) = self.queries.PictureByIdentity(id);
        picture.ReadView(tree)
    }
    fn AllocateTilingId(&mut self) -> compositor_tile::tile_types::PictureLayerTilingId {
        self.tile_services.AllocateTilingId()
    }
    fn CreateTileWithManager(
        &mut self,
        info: &crate::cc::tiles::tile::CreateInfo<
            crate::runtime::paint::RasterTransform,
        >,
        layer: i32,
        source_frame: i32,
        flags: i32,
    ) -> Box<crate::cc::tiles::tile::Tile> {
        self.manager.CreateTile(
            info,
            layer,
            source_frame,
            flags,
            &HostPictureTileTrace(self.tile_services),
        )
    }
    fn DestroyTileWithManagerForSelected(
        &mut self,
        id: compositor_tile::tile_types::TileManagerId,
        tile: &mut crate::cc::tiles::tile::Tile,
        tiling: &crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
        notification: &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureReleasedTileClient,
    ) {
        assert_eq!(
            self.manager.identity(),
            id,
            "same canonical resident manager"
        );
        self.manager.DestroyTileWithRelease(
            tile,
            &mut HostPictureTileRelease {
                parts: &mut self.release,
                trace: self.tile_services,
                tiling,
                notification: Some(notification),
            },
        );
    }
}

/// Source raw owner pointers become short resident field borrows. This helper
/// implements no alternate layer graph and retains none of the callback parts.
fn WithHostPictureParts(fields:crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields<'_>,callback:&mut dyn FnMut(
    &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
    &mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationServices,
))
where
    <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
    let crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields {
        owner_id: _,
        selected_id: _,
        active,
        pending,
        recycle,
        settings,
        debug_state,
        raster_caps,
        global_tile_state,
        resource_pool,
        resource_provider,
        layer_context,
        latency_monitors,
        events_metrics,
        tile_manager,
        image_animation_controller,
        paint_worklet_tracker,
        requires_high_res_to_draw,
        external_viewport,
        viewport_rect_for_tile_priority,
        layer_tree_frame_sink,
        current_begin_frame_tracker,
        delegate,
        input_view,
        services,
        ui_resources,
    } = fields;
    let mut active_slot = active;
    let active = HostPictureTreeRead::FromSlot(&active_slot);
    let pending = HostPictureTreeRead::FromSlot(&pending);
    let recycle = HostPictureTreeRead::FromSlot(&recycle);
    let checker = tile_manager.checker_image_tracker_id();
    let mut latency_promises = Vec::new();
    services.WithPictureExternalParts(
        &mut |environment,
              picture_services,
              tile_services,
              mutation_services,
              registration_services,
              release_services| {
            let read_host = HostPictureReadHost {
                active: &active,
                pending: &pending,
                recycle: &recycle,
                settings,
                debug: debug_state,
                caps: raster_caps,
                global: global_tile_state,
                high_res: requires_high_res_to_draw,
                viewport_priority: viewport_rect_for_tile_priority,
                external_viewport,
                sink: layer_tree_frame_sink,
                frame_tracker: current_begin_frame_tracker,
                input: input_view.as_ref().map(|view| view.reborrow()),
                delegate,
                environment,
                ui_resources,
            };
            let queries = HostPictureSiblingQueries {
                active: active.tree.map(|tree| HostPictureSiblingTree {
                    tree,
                    host: &read_host,
                }),
                pending: pending.tree.map(|tree| HostPictureSiblingTree {
                    tree,
                    host: &read_host,
                }),
                recycle: recycle.tree.map(|tree| HostPictureSiblingTree {
                    tree,
                    host: &read_host,
                }),
            };
            let mut host = HostPictureMutableHost {
                image_animation: image_animation_controller,
                worklets: paint_worklet_tracker,
                checker,
                delegate,
                services: mutation_services,
            };
            let mut tiling = HostPictureTilingEnvironment {
                queries,
                manager: tile_manager,
                tile_services,
                release: HostPictureReleaseParts {
                    settings,
                    delegate,
                    monitors: latency_monitors,
                    events: events_metrics,
                    pool: resource_pool,
                    provider: resource_provider,
                    layer_context,
                    sink: layer_tree_frame_sink,
                    latency_promises: &mut latency_promises,
                    services: release_services,
                },
            };
            callback(
                &read_host,
                &mut host,
                picture_services,
                &mut tiling,
                registration_services,
            )
        },
    );
    use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot;
    let active_tree = match &mut active_slot {
        HostPictureTreeSlot::Resident(slot) => slot.as_deref_mut(),
        HostPictureTreeSlot::Direct(tree) => Some(&mut **tree),
        HostPictureTreeSlot::Selected(_) => None,
    };
    if !latency_promises.is_empty() {
        QueuePinnedLatencyPromisesOnActiveTree(
            active_tree.expect("active picture tree must be resident while queuing latency"),
            latency_promises,
        );
    }
}
pub fn WithHostPictureContextParts(fields:crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields<'_>,callback:&mut dyn FnMut(
    &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
))
where
    <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
    WithHostPictureParts(
        fields,
        &mut |read, host, services, tiling, _registration| callback(read, host, services, tiling),
    );
}
pub fn WithHostLayerContextParts(fields:crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields<'_>,mut registration:crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationOwnerFields<'_>,callback:&mut dyn FnMut(
    &dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerTreeHost,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices,
    &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplTilingEnvironment,
    &mut dyn crate::cc::trees::layer_tree_impl::services::LayerTreeScrollbarRegistrationHost,
))
where
    <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
    WithHostPictureParts(
        fields,
        &mut |read, host, services, tiling, registration_services| {
            let mut registrar = HostPictureRegistration(
                crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureRegistrationFields {
                    owner: registration.owner.clone(),
                    settings: registration.settings,
                    input_controller: registration.input_controller.as_deref_mut(),
                    controllers: registration.controllers,
                    flashed: registration.flashed,
                    previously_visible: registration.previously_visible,
                    accumulated: registration.accumulated,
                    mutator: registration.mutator,
                    services: registration_services,
                },
            );
            callback(read, host, services, tiling, &mut registrar)
        },
    );
}

// Native picture range adapters borrow the same resident pointers. Each item
// is a stack vtable with references only; it owns no layer/tree/chunk state.
struct HostPictureQueueLayers<'a,
> {
    layers: Option<
        <crate::cc::layers::layer_collections::OwnedLayerImplList<crate::runtime::layer::CompositorLayer> as crate::cc::trees::layer_tree_impl::services::LayerTreeLayerList>::PictureIter<'a>,
    >,
    tree: Option<&'a HostPictureSiblingTree<'a>>,
}
impl<'a> HostPictureQueueLayers<'a> {
    fn new(tree: Option<&'a HostPictureSiblingTree<'a>>) -> Self {
        Self {
            layers: tree.map(|tree| tree.tree.picture_layers()),
            tree,
        }
    }
}
impl<'a> Iterator for HostPictureQueueLayers<'a> {
    type Item = crate::cc::layers::picture_layer_impl::PictureQueueLayerRead<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        self.layers
            .as_mut()?
            .next()
            .map(|picture| Self::Item::new(picture, self.tree.unwrap()))
    }
}
impl crate::cc::tiles::raster_tile_priority_queue::RasterQueueContext
    for HostPictureSiblingQueries<'_> {
    fn TilingSetById(
        &self,
        id: crate::cc::tiles::raster_tile_priority_queue::PictureLayerTilingSetId,
    ) -> &crate::cc::tiles::picture_layer_tiling_set::PictureLayerTilingSet {
        for sibling in [&self.active, &self.pending, &self.recycle]
            .into_iter()
            .flatten()
        {
            for picture in sibling.tree.picture_layers() {
                let set = picture.picture_layer_tiling_set();
                if set.identity() == id {
                    return set;
                }
            }
        }
        panic!("native queue Set pointer must remain resident")
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.active
            .as_ref()
            .expect("native active tree")
            .host
            .IsCCSlimmingEnabled()
    }
}
impl LayerTreeHostImpl
where
    <crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as compositor_layers::cc::layers::picture_layer_impl::context::PictureRasterSource>::DisplayItemList:HostDisplayItemList
{
    // Source: cc/trees/layer_tree_host_impl.cc:1887-1912. The source raw tree
    // pointers become these call-scoped references to the same live owners.
    fn WithRasterQueueContext<SkRegion>(&self,context:&mut HostImplContext<'_>,callback:impl FnOnce(&HostPictureSiblingQueries<'_>)->SkRegion)->SkRegion {
        let active=HostPictureTreeRead{id:self.active_tree_.as_ref().map(|tree|tree.id),tree:self.active_tree_.as_deref()};
        let pending=HostPictureTreeRead{id:self.pending_tree_.as_ref().map(|tree|tree.id),tree:self.pending_tree_.as_deref()};
        let recycle=HostPictureTreeRead{id:self.recycle_tree_.as_ref().map(|tree|tree.id),tree:self.recycle_tree_.as_deref()};
        let mut callback=Some(callback);
        let mut result=None;
        context.services.WithPictureExternalParts(&mut|environment,_picture,_tile,_mutation,_registration,_release|{
            let read_host=HostPictureReadHost{active:&active,pending:&pending,recycle:&recycle,settings:&self.settings_,debug:&self.debug_state_,caps:&self.raster_caps_,global:&self.global_tile_state_,high_res:&self.requires_high_res_to_draw_,viewport_priority:&self.viewport_rect_for_tile_priority_,external_viewport:&self.external_viewport_,sink:&self.layer_tree_frame_sink_,frame_tracker:&self.current_begin_frame_tracker_,input:self.input_delegate_.as_ref().map(|input|input.View()),delegate:self.delegate_,environment,ui_resources:&self.ui_resource_map_};
            let queries=HostPictureSiblingQueries{active:active.tree.map(|tree|HostPictureSiblingTree{tree,host:&read_host}),pending:pending.tree.map(|tree|HostPictureSiblingTree{tree,host:&read_host}),recycle:recycle.tree.map(|tree|HostPictureSiblingTree{tree,host:&read_host})};
            result=Some(callback.take().expect("single synchronous external capability split")(&queries));
        });
        result.expect("native external capability split must run once")
    }
}

// The client commit path lends the pending invalidation set independently of
// the Picture-only factory; this carrier has no pending-set access at all.
// Source: cc/trees/client_layer_tree_host_impl.cc:379-380.
struct HostPictureFieldsFactory<'a>(
    crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields<'a>,
);
impl crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot<'_> {
    fn Reborrow(&mut self) -> crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot<'_> {
        use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot::*;
        match self {
            Resident(slot) => Resident(&mut **slot),
            Direct(tree) => Direct(&mut **tree),
            Selected(id) => Selected(*id),
        }
    }
}
impl compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerContextHost
    for HostPictureFieldsFactory<'_>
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
        assert_eq!(selected, self.0.selected_id, "same actual selected tree");
        crate::runtime::host_picture::WithPictureContextParts(
            crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields {
                owner_id: self.0.owner_id,
                selected_id: selected,
                active: self.0.active.Reborrow(),
                pending: self.0.pending.Reborrow(),
                recycle: self.0.recycle.Reborrow(),
                settings: self.0.settings,
                debug_state: self.0.debug_state,
                raster_caps: self.0.raster_caps,
                global_tile_state: self.0.global_tile_state,
                resource_pool: self.0.resource_pool,
                resource_provider: self.0.resource_provider,
                layer_context: self.0.layer_context,
                latency_monitors: self.0.latency_monitors,
                events_metrics: self.0.events_metrics,
                tile_manager: self.0.tile_manager,
                image_animation_controller: self.0.image_animation_controller,
                paint_worklet_tracker: self.0.paint_worklet_tracker,
                requires_high_res_to_draw: self.0.requires_high_res_to_draw,
                external_viewport: self.0.external_viewport,
                viewport_rect_for_tile_priority: self.0.viewport_rect_for_tile_priority,
                layer_tree_frame_sink: self.0.layer_tree_frame_sink,
                current_begin_frame_tracker: self.0.current_begin_frame_tracker,
                delegate: self.0.delegate,
                input_view: self.0.input_view.as_ref().map(|view| view.reborrow()),
                services: self.0.services,
                ui_resources: self.0.ui_resources,
            },
            callback,
        )
    }
}
impl LayerTreeHostImpl {
    // Source: cc/trees/client_layer_tree_host_impl.cc:379-380.
    pub fn InvalidateSyncTreeRasterInducingScrolls(
        &mut self,
        context: &mut HostImplContext<'_>,
    ) {
        use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTreeSlot;
        let Self {
            owner_id_,
            active_tree_,
            pending_tree_,
            recycle_tree_,
            settings_,
            debug_state_,
            raster_caps_,
            global_tile_state_,
            resource_pool_,
            resource_provider_,
            layer_context_,
            latency_info_swap_promise_monitor_,
            events_metrics_manager_,
            tile_manager_,
            image_animation_controller_,
            paint_worklet_tracker_,
            requires_high_res_to_draw_,
            external_viewport_,
            viewport_rect_for_tile_priority_,
            layer_tree_frame_sink_,
            current_begin_frame_tracker_,
            delegate_,
            input_delegate_,
            ui_resource_map_,
            pending_invalidation_raster_inducing_scrolls_,
            ..
        } = self;
        let sync_identity = if settings_.commit_to_active_tree {
            active_tree_.as_ref().map(|tree| tree.id)
        } else {
            pending_tree_.as_ref().map(|tree| tree.id)
        };
        macro_rules! invalidate {
            ($tree:expr,$active:expr,$pending:expr) => {{
                let tree = $tree;
                let selected = tree.id;
                let mut factory =
                    HostPictureFieldsFactory(crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureFields {
                        owner_id: *owner_id_,
                        selected_id: selected,
                        active: $active,
                        pending: $pending,
                        recycle: HostPictureTreeSlot::Resident(recycle_tree_),
                        settings: settings_,
                        debug_state: debug_state_,
                        raster_caps: raster_caps_,
                        global_tile_state: global_tile_state_,
                        resource_pool: resource_pool_,
                        resource_provider: resource_provider_,
                        layer_context: layer_context_,
                        latency_monitors: latency_info_swap_promise_monitor_,
                        events_metrics: events_metrics_manager_,
                        tile_manager: tile_manager_,
                        image_animation_controller: image_animation_controller_,
                        paint_worklet_tracker: paint_worklet_tracker_,
                        requires_high_res_to_draw: requires_high_res_to_draw_,
                        external_viewport: external_viewport_,
                        viewport_rect_for_tile_priority: viewport_rect_for_tile_priority_,
                        layer_tree_frame_sink: layer_tree_frame_sink_,
                        current_begin_frame_tracker: current_begin_frame_tracker_,
                        delegate: *delegate_,
                        input_view: input_delegate_.as_deref().map(|input| input.View()),
                        services: context.services,
                        ui_resources: &*ui_resource_map_,
                    });
                tree.InvalidateRasterInducingScrollsWithPictureHost(
                    pending_invalidation_raster_inducing_scrolls_,
                    sync_identity == Some(selected),
                    &mut factory,
                );
            }};
        }
        if settings_.commit_to_active_tree {
            let tree = active_tree_
                .as_deref_mut()
                .expect("source active sync tree");
            let selected = tree.id;
            invalidate!(
                tree,
                HostPictureTreeSlot::Selected(selected),
                HostPictureTreeSlot::Resident(pending_tree_)
            );
        } else {
            let tree = pending_tree_
                .as_deref_mut()
                .expect("source pending sync tree");
            let selected = tree.id;
            invalidate!(
                tree,
                HostPictureTreeSlot::Resident(active_tree_),
                HostPictureTreeSlot::Selected(selected)
            );
        }
        pending_invalidation_raster_inducing_scrolls_.clear();
    }
}

impl LayerTreeHostImpl {
    /// Source weak-bound callbacks at cc/trees/layer_tree_host_impl.cc:624-628,
    /// 709-711,2226-2230. The command carries no callable owner; Engine lends
    /// this actual owner when the originating compositor sequence delivers it.
    pub fn RunTask(&mut self, task: HostImplTask, context: &mut HostImplContext<'_>) {
        if !task.target.IsValid() {
            return;
        }
        assert_eq!(
            task.target.owner, self.owner_id_,
            "HostImpl callback owner mismatch"
        );
        assert!(
            task.target
                .alive
                .ptr_eq(&std::sync::Arc::downgrade(&self.weak_factory_)),
            "HostImpl callback generation mismatch"
        );
        match task.kind {
            HostImplTaskKind::ResetHasInputForFrameInterval => self.ResetHasInputForFrameInterval(),
            HostImplTaskKind::MaybeFlushPendingWork => self.MaybeFlushPendingWork(context),
        }
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:6159-6192. Rust borrow split:
// both the owner entry and the TileManager completion callback operate on the
// same visibility handles while the resident manager is independently borrowed.
fn SetContextVisibilityForLiveParts(
    sink: Option<HostImplFrameSinkId>,
    compositor_visibility: &mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    worker_visibility: &mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    is_visible: bool,
    services: &mut dyn HostImplServices,
) {
    let Some(sink) = sink else {
        return;
    };
    if let Some(provider) = services.FrameSinkContextProvider(sink) {
        if is_visible != compositor_visibility.is_some() {
            if is_visible {
                *compositor_visibility = Some(services.ClientBecameVisible(provider));
            } else {
                services.ClientBecameNotVisible(provider, compositor_visibility.take());
            }
        }
    }
    if let Some(provider) = services.FrameSinkWorkerContextProvider(sink) {
        if is_visible != worker_visibility.is_some() {
            let mut hold = services.LockRasterContext(provider);
            if is_visible {
                *worker_visibility = Some(services.WorkerClientBecameVisible(&mut hold));
            } else {
                services.WorkerClientBecameNotVisible(&mut hold, worker_visibility.take());
            }
        }
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:2030-2040. The callback borrows
// the actual Host state instead of trying to recover the owner from a service.
fn NotifyReadyToActivateForLiveParts(
    pending_tree_fully_painted: bool,
    delegate: HostImplDelegateId,
    services: &mut dyn HostImplServices,
) {
    if !pending_tree_fully_painted {
        return;
    }
    services.DelegateNotifyReadyToActivate(delegate);
}

// Source: cc/trees/layer_tree_host_impl.cc:2042-2049.
fn NotifyReadyToDrawForLiveParts(
    is_likely_to_require_a_draw: &mut bool,
    delegate: HostImplDelegateId,
    services: &mut dyn HostImplServices,
) {
    *is_likely_to_require_a_draw = false;
    services.DelegateNotifyReadyToDraw(delegate);
}

// Source: cc/trees/layer_tree_host_impl.cc:2051-2066. No manager or tree
// reference participates in this source callback; each mutable field is lent
// directly from its current Host allocation and never copied into a service.
fn NotifyAllTileTasksCompletedForLiveParts(
    settings: &LayerTreeSettings,
    global_tile_state: &crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority,
    image_decode_cache_holder: &mut Option<Box<ImageDecodeCacheHolder<crate::runtime::host_owners::ImageDecodeFactory>>>,
    sink: Option<HostImplFrameSinkId>,
    compositor_visibility: &mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    worker_visibility: &mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
    services: &mut dyn HostImplServices,
) {
    debug_assert!(!settings.trees_in_viz_in_viz_process);
    if global_tile_state.hard_memory_limit_in_bytes() == 0 {
        if let Some(holder) = image_decode_cache_holder.as_mut() {
            holder.SetShouldAggressivelyFreeResources(true);
        }
        SetContextVisibilityForLiveParts(
            sink,
            compositor_visibility,
            worker_visibility,
            false,
            services,
        );
    }
}

trait HostPictureNotification {
    fn NotifyTileStateChanged(&mut self, tile: &crate::cc::tiles::tile::Tile, damage: bool);
    fn layer(&self) -> &dyn PictureLayerDisplayRead;
    fn should_batch_updated_tiles(&self) -> bool;
}
struct ReleasedPictureNotification<'a>(
    &'a mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureReleasedTileClient,
);
impl HostPictureNotification
    for ReleasedPictureNotification<'_>
{
    fn NotifyTileStateChanged(&mut self, tile: &crate::cc::tiles::tile::Tile, damage: bool) {
        assert!(
            !damage,
            "source resource Release passes update_damage=false"
        );
        self.0.NotifyReleasedTile(tile)
    }
    fn layer(&self) -> &dyn PictureLayerDisplayRead {
        self.0.layer()
    }
    fn should_batch_updated_tiles(&self) -> bool {
        self.0.should_batch_updated_tiles()
    }
}

/// Borrow-only source NotifyTileStateChanged fields. ResourcePool is excluded:
/// the source manager may synchronously free the current lease while notifying
/// its Picture's disjoint flags. None of these references is retained.
struct HostPictureNotificationParts<'a,
> {
    settings: &'a LayerTreeSettings,
    delegate: HostImplDelegateId,
    monitors: &'a BTreeSet<HostImplLatencyMonitorId>,
    events: &'a mut crate::runtime::host_owners::EventsMetricsManager,
    provider: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
    layer_context: &'a mut Option<Box<crate::runtime::host_owners::LayerContext>>,
    sink: &'a Option<HostImplFrameSinkId>,
    latency_promises: &'a mut Vec<Box<layerize_commit::swap_promise::SwapPromise>>,
    services: &'a mut dyn crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReleaseServices,
}
impl HostPictureReleaseParts<'_> {
    fn NotificationParts(&mut self) -> HostPictureNotificationParts<'_> {
        HostPictureNotificationParts {
            settings: self.settings,
            delegate: self.delegate,
            monitors: self.monitors,
            events: self.events,
            provider: self.provider,
            layer_context: self.layer_context,
            sink: self.sink,
            latency_promises: self.latency_promises,
            services: self.services,
        }
    }
}
impl HostPictureNotificationParts<'_> {
    // Source: cc/trees/layer_tree_host_impl.cc:2068-2108. One body shared by
    // Tile destruction and resident-resource traversal; lookup was performed by
    // the native caller, and the actual current Picture is lent synchronously.
    fn Notify(
        &mut self,
        tiling: &crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
        notification: Option<
            &mut dyn compositor_layers::cc::layers::picture_layer_impl::context::PictureReleasedTileClient,
        >,
        tile: &crate::cc::tiles::tile::Tile,
        damage: bool,
        redraw: bool,
    ) {
        if let Some(notification) = notification {
            let mut notification = ReleasedPictureNotification(notification);
            self.NotifyCurrent(tiling, Some(&mut notification), tile, damage, redraw);
        } else {
            self.NotifyCurrent(tiling, None, tile, damage, redraw);
        }
    }
    fn NotifyCurrent(
        &mut self,
        tiling: &crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState,
        notification: Option<&mut dyn HostPictureNotification>,
        tile: &crate::cc::tiles::tile::Tile,
        damage: bool,
        redraw: bool,
    ) {
        debug_assert!(!self.settings.trees_in_viz_in_viz_process);
        self.services.TraceTileStateNotification();
        let Some(notification) = notification else {
            // This path is the already-detached Picture destructor only.
            // Recreate and all operational Set/Tiling releases explicitly pass
            // the current-source continuation below. Native LayerById fails
            // after that lifecycle removal, at cc2078-2080.
            return;
        };
        notification.NotifyTileStateChanged(tile, damage);
        if self
            .settings
            .TreesInVizInClientProcess(self.services.SettingsFeatures())
            && !notification.should_batch_updated_tiles()
        {
            self.services.UpdateDisplayTile(
                self.layer_context
                    .as_deref_mut()
                    .expect("source Viz layer context"),
                notification.layer(),
                tiling,
                tile,
                self.provider
                    .as_deref_mut()
                    .expect("source resource provider"),
                self.sink.expect("source frame sink"),
                damage,
            );
        }
        if redraw && !self.services.DelegateIsInsideDraw(self.delegate) && tile.required_for_draw()
        {
            self.latency_promises
                .extend(RequestRedrawWithPictureServices(
                    self.settings,
                    self.delegate,
                    self.monitors,
                    self.events,
                    false,
                    false,
                    self.services,
                ));
        }
    }
}
// Source: cc/trees/layer_tree_host_impl.cc:1997-2007. The manager client
// and owner entry borrow the same animation controller, with one source body.
fn GetFrameIndexForImageForLiveParts<P: HostPaintImage>(
    image: &P,
    tree: compositor_layers::cc::trees::image_animation_controller::image_animation::WhichTree,
    settings: &LayerTreeSettings,
    image_animation: &Option<Box<ImageAnimationController>>,
) -> usize {
    if !image.ShouldAnimate() {
        return compositor_layers::cc::trees::image_animation_controller::image_animation::kDefaultFrameIndex;
    }
    assert!(!settings.trees_in_viz_in_viz_process);
    assert!(image_animation.is_some());
    image_animation
        .as_ref()
        .unwrap()
        .GetFrameIndexForImage(image.stable_id(), tree)
}

// Source: cc/trees/layer_tree_host_impl.cc:1914-1920,2068-2108;
// cc/tiles/tiles_with_resource_iterator.cc:13-103. Rust borrow-only native
// field assembly: the actual cursor, selected Picture notification and sibling
// queries coexist on the stack; no current owner is removed or relooked up.
pub mod tile_manager_runtime;

/// Source: cc/trees/layer_tree_host_impl.cc:877-903,1618-1647,4534-4565.
/// Only native fields are split here; TileManager retains every scheduling,
/// completion, priority and resource-lifetime decision in its source body.
pub fn WithCpuTileManagerContext<Output>(
    host: &mut LayerTreeHostImpl,
    context: &mut HostImplContext<'_>,
    body: impl FnOnce(
        &mut crate::cc::tiles::tile_manager::TileManager,
        &mut tile_manager_runtime::Runtime<'_>,
    ) -> Output,
) -> Output {
    let mut picture_locations = HashMap::new();
    let mut tiling_locations = HashMap::new();
    let mut tiling_set_locations = HashMap::new();
    for tree in [
        host.active_tree_.as_deref(),
        host.pending_tree_.as_deref(),
        host.recycle_tree_.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        for picture in tree.picture_layers() {
            let layer_id = picture.base().id();
            let location = (tree.id, layer_id);
            picture_locations.insert(
                compositor_tile::picture_layer_tiling_types::PictureLayerTilingClientId(
                    picture.identity().stable as u64,
                ),
                location,
            );
            let set = picture.picture_layer_tiling_set();
            tiling_set_locations.insert(set.identity(), location);
            for index in 0..set.num_tilings() {
                tiling_locations.insert(set.tiling_at(index).identity(), location);
            }
        }
    }
    let external = context.services.TileExecution();
    let output = {
        let mut execution = external
            .lock()
            .expect("independent native tile execution capabilities");
        let mut runtime = tile_manager_runtime::Runtime {
            owner: host.owner_id_,
            active: &mut host.active_tree_,
            pending: &mut host.pending_tree_,
            recycle: &mut host.recycle_tree_,
            settings: &host.settings_,
            debug: &host.debug_state_,
            caps: &host.raster_caps_,
            global: &host.global_tile_state_,
            high_res: &host.requires_high_res_to_draw_,
            viewport_priority: &host.viewport_rect_for_tile_priority_,
            external_viewport: &host.external_viewport_,
            sink: &host.layer_tree_frame_sink_,
            frame_tracker: &host.current_begin_frame_tracker_,
            input: host.input_delegate_.as_ref().map(|input| input.View()),
            delegate: host.delegate_,
            pool: &mut host.resource_pool_,
            provider: &mut host.resource_provider_,
            layer_context: &mut host.layer_context_,
            monitors: &host.latency_info_swap_promise_monitor_,
            events: &mut host.events_metrics_manager_,
            pending_fully_painted: &host.pending_tree_fully_painted_,
            likely_draw: &mut host.is_likely_to_require_a_draw_,
            image_cache: &mut host.image_decode_cache_holder_,
            compositor_visibility: &mut host.compositor_context_visibility_,
            worker_visibility: &mut host.worker_context_visibility_,
            image_frame: tile_manager_runtime::ImageFrameFields {
                settings: &host.settings_,
                animation: &host.image_animation_controller_,
            },
            execution: &mut execution,
            raster_provider: &mut host.raster_buffer_provider_,
            raster_queries: &mut host.pending_raster_queries_,
            services: context.services,
            picture_locations,
            tiling_locations,
            tiling_set_locations,
        };
        body(&mut host.tile_manager_, &mut runtime)
    };
    // Even a directly executing injected worker starts only after all native
    // manager/tree/pool borrows above ended. Worker results are typed commands.
    let graph = external
        .lock()
        .expect("independent native tile execution capabilities")
        .task_graph
        .clone();
    graph.Kick();
    output
}

/// Source: cc/trees/layer_tree_host_impl.cc:4351-4382. Safe raw-pointer
/// mapping: all identities name the actual source-owned pool/provider/cache.
/// The task runner clones only its single allocation's native lifetime handle.
pub fn ConfigureCpuTileManagerResources(
    host: &mut LayerTreeHostImpl,
    context: &mut HostImplContext<'_>,
) {
    use compositor_tile::tile_manager_services::{
        ImageDecodeCacheId, RasterBufferProviderId, RasterQueryQueueId,
    };
    use crate::cc::{
        raster::task_graph_runner::TaskGraphRunner, tiles::tile_manager::RasterCompletion,
    };
    let pool = host.resource_pool_.as_deref().map(|pool| pool.identity());
    let cache = host
        .image_decode_cache_holder_
        .as_ref()
        .map(|holder| holder.image_decode_cache().ImageDecodeCacheIdentity());
    let provider = host
        .raster_buffer_provider_
        .as_deref()
        .map(|provider| RasterBufferProviderId(provider as *const _ as usize as u64));
    let queries = host
        .pending_raster_queries_
        .as_deref()
        .map(|queries| RasterQueryQueueId(queries as *const _ as usize as u64));
    let use_gpu = host.raster_caps_.use_gpu_rasterization;
    let runner: std::sync::Arc<dyn TaskGraphRunner<RasterCompletion>> =
        if host.is_synchronous_single_threaded_ {
            host.single_thread_synchronous_task_graph_runner_
                .as_deref()
                .expect("source synchronous runner")
                .clone()
        } else {
            let external = context.services.TileExecution();
            let execution = external.lock().expect("independent native tile execution");
            assert_eq!(
                host.task_graph_runner_.0,
                std::sync::Arc::as_ptr(&execution.task_graph) as usize as u64,
                "same injected source TaskGraphRunner"
            );
            execution.task_graph.clone()
        };
    WithCpuTileManagerContext(host, context, |manager, runtime| {
        manager.SetResources(pool, cache, runner, provider, use_gpu, queries, runtime)
    });
}

impl LayerTreeHostImpl {
    /// Source: cc/input/scrollbar_controller.cc:151-156. Queued weak callback
    /// resolution borrows the same InputHandler/controller; no owner is captured.
    pub fn RunAutoscrollTask(
        &mut self,
        owner: HostImplWeak,
        task: compositor_input::scrollbar_controller_boundary::AutoscrollTask,
        context: &mut HostImplContext<'_>,
    ) {
        if !owner.IsValid() {
            return;
        }
        assert_eq!(owner.owner, self.owner_id_);
        assert!(owner
            .alive
            .ptr_eq(&std::sync::Arc::downgrade(&self.weak_factory_)));
        self.WithInputHandler(context, |input, host| {
            if let Some(input) = input {
                input.RunAutoscrollTask(task, host);
            }
        });
    }
    /// Source: cc/trees/image_animation_controller.cc:612-616. Borrow only
    /// the controller and the independent fields used by its synchronous client.
    pub fn RunImageAnimationTask(
        &mut self,
        task: compositor_layers::cc::trees::image_animation_controller::image_animation::ImageAnimationTask,
        context: &mut HostImplContext<'_>,
    ) {
        self.WithImageAnimationController(context, |controller, client| {
            if let Some(controller) = controller {
                controller.RunDelayedTask(&task, client);
            }
        });
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:5979-6012,6090-6101,6127-6131,6140-6153.
// Rust call-scoped delegate: this never leaves the current animation tick. Each
// operation uses the unique resident Host and its original canonical method.
// In particular Finish may synchronously enter InputHandler and create/abort an
// animation, so neither a ScrollTree borrow nor an animation map lock survives
// a target callback.
struct HostImplAnimationTarget<'a, 'c> {
    host: &'a mut LayerTreeHostImpl,
    context: HostImplContext<'c>,
}
impl layerize_commit::mutator_host::AnimationHostQueries
    for HostImplAnimationTarget<'_, '_>
{
    fn AnimationHostOwner(&self) -> LayerTreeHostId {
        self.host.owner_id_
    }
    fn IsElementInPropertyTrees(&self, id: ElementId, list: ElementListType) -> bool {
        self.host.IsElementInPropertyTrees(id, list)
    }
    fn CurrentScrollOffset(&self, id: ElementId, list: ElementListType) -> PointF {
        let tree = if list == ElementListType::ACTIVE {
            self.host.active_tree_.as_deref()
        } else {
            self.host.pending_tree_.as_deref()
        }
        .expect("animation queries an existing selected tree");
        let (scroll, _, state) = tree.property_trees().scroll_tree_read_context();
        scroll.current_scroll_offset(id, state)
    }
    fn WithScrollTree(
        &self,
        list: ElementListType,
        callback: &mut dyn FnMut(&crate::cc::trees::property_tree::ScrollTree),
    ) {
        let tree = if list == ElementListType::ACTIVE {
            self.host.active_tree_.as_deref()
        } else {
            self.host.pending_tree_.as_deref()
        }
        .expect("animation queries an existing selected tree");
        callback(tree.property_trees().scroll_tree());
    }
}
impl layerize_commit::mutator_host::AnimationMutationTarget
    for HostImplAnimationTarget<'_, '_>
{
    fn SetMutatorsNeedCommit(&mut self) {
        self.host.SetMutatorsNeedCommit();
    }
    fn SetMutatorsNeedRebuildPropertyTrees(&mut self) {
        self.host.SetMutatorsNeedRebuildPropertyTrees();
    }
    fn SetElementScrollOffsetMutated(
        &mut self,
        id: ElementId,
        list: ElementListType,
        value: &PointF,
    ) {
        self.host
            .SetElementScrollOffsetMutated(id, list, value, &mut self.context);
    }
    fn SetElementOpacityMutated(&mut self, id: ElementId, list: ElementListType, value: f32) {
        self.host
            .SetElementOpacityMutated(id, list, value, &mut self.context);
    }
    fn SetElementTransformMutated(
        &mut self,
        id: ElementId,
        list: ElementListType,
        matrix: &[f64; 16],
    ) {
        use layerize_commit::geometry::Transform as _;
        let transform = layerize_commit::transform::Transform::<crate::runtime::skia::SkRegion>::FromColMajor(matrix);
        self.host
            .SetElementTransformMutated(id, list, &transform, &mut self.context);
    }
    fn ScrollOffsetAnimationFinished(
        &mut self,
        id: ElementId,
        selected: Option<&mut dyn layerize_commit::mutator_host::ScrollAnimationReentry>,
    ) {
        self.host
            .ScrollOffsetAnimationFinishedWithReentry(id, selected, &mut self.context);
    }
    fn NotifyAnimationWorkletStateChange(
        &mut self,
        state: AnimationWorkletMutationState,
        list: ElementListType,
    ) {
        self.host
            .NotifyAnimationWorkletStateChange(state, list, &mut self.context);
    }
}

impl LayerTreeHostImpl {
    // Source: cc/input/scrollbar_animation_controller.cc:129-136.
    // Safe weak callback routing. The token's same allocation/generation check
    // remains in the actual resident controller; no controller owner is copied.
    pub fn RunScrollbarAnimationTask(
        &mut self,
        delegate: HostImplDelegateId,
        task: compositor_input::scrollbar_animation::ScrollbarAnimationTask,
        context: &mut HostImplContext<'_>,
    ) {
        assert_eq!(self.delegate_, delegate);
        if !task.IsAlive() {
            return;
        }
        let element = ElementId::new(task.owner_id);
        self.WithScrollbarAnimationController(element, context, |controller, client| {
            if let Some(controller) = controller {
                controller.RunDelayedAnimationTask(client, task);
            }
        });
    }
}

// Source: cc/trees/layer_tree_host_impl.cc:5557-5564;
// cc/tiles/prioritized_tile.cc:30-42. Raw pointer identities are resolved only
// against the current resident tree/Set/Tiling allocations for this one call.
pub fn TraceCpuPrioritizedTile(
    tile: &crate::cc::tiles::prioritized_tile::PrioritizedTile,
    trees: [Option<&LayerTreeImpl>; 3],
    value: &mut crate::runtime::host::TraceValue,
    trace: &dyn HostImplHServices,
) {
    struct Trace<'a>(&'a dyn HostImplHServices);
    impl compositor_tile::tile_types::TileTraceContext for Trace<'_> {
        fn MakeDictIntoImplicitSnapshotWithCategory<
            V: layerize_commit::property_types::PropertyTrace,
        >(
            &self,
            category: &str,
            value: &mut V,
            name: &str,
            id: compositor_tile::tile_types::TileTraceId,
        ) {
            self.0.TraceTileSnapshot(category, value, name, id);
        }
        fn TraceTileDeleted(
            &self,
            category: &str,
            event: &str,
            id: compositor_tile::tile_types::TileTraceId,
            flow: &str,
        ) {
            self.0.TraceTileDeletion(category, event, id, flow)
        }
    }
    impl compositor_tile::prioritized_tile_types::PrioritizedTileTraceContext
        for Trace<'_>
    {
        fn SetIDRef<V: layerize_commit::property_types::PropertyTrace>(
            &self,
            id: compositor_tile::prioritized_tile_types::RasterSourceTraceId,
            value: &mut V,
            name: &str,
        ) {
            self.0.TraceRasterSourceIdRef(id, value, name);
        }
    }
    let tiling_id = tile
        .source_tiling_id()
        .expect("source nonnull prioritized tiling");
    let id = tile.tile_id().expect("source nonnull prioritized tile");
    for tree in trees.into_iter().flatten() {
        for picture in tree.picture_layers() {
            if let Some(tiling) = picture
                .picture_layer_tiling_set()
                .TilingByIdIfPresent(tiling_id)
            {
                tile.AsValueIntoWithResident(
                    tiling.TileById(id),
                    tiling.raster_source(),
                    value,
                    &Trace(trace),
                );
                return;
            }
        }
    }
    panic!("prioritized tile's source tiling must remain resident during source trace");
}

impl LayerTreeHostImpl {
    // Source: cc/trees/layer_tree_host_impl.cc:5315-5325,5361-5387.
    // Rust borrow split only: lend the original H allocation and temporarily
    // move the same nullable event Box. Every delegate callback synchronously
    // borrows the actual Host. Restore event ownership before propagating panic.
    fn WithLiveAnimation<SkRegion>(
        &mut self,
        context: &mut HostImplContext<'_>,
        callback: impl FnOnce(
            &mut dyn HostImplHServices,
            LayerTreeHostId,
            Option<&mut crate::runtime::host_owners::MutatorEvents>,
            &mut dyn layerize_commit::mutator_host::AnimationMutationTarget,
        ) -> SkRegion,
    ) -> SkRegion {
        let mut events = self.mutator_events_.take();
        let owner = self.owner_id_;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut callback = Some(callback);
            let mut result = None;
            context
                .services
                .WithAnimationFacet(&mut |animation, remaining| {
                    let mut target = HostImplAnimationTarget {
                        host: self,
                        context: HostImplContext {
                            services: remaining,
                        },
                    };
                    result = Some(
                        callback.take().expect("source invokes the live facet once")(
                            animation,
                            owner,
                            events.as_deref_mut(),
                            &mut target,
                        ),
                    );
                });
            result.expect("source invokes the live facet once")
        }));
        let replaced = std::mem::replace(&mut self.mutator_events_, events);
        assert!(
            replaced.is_none(),
            "animation replaced the lent event owner"
        );
        match result {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
}

impl LayerTreeHostImpl {
    // Source: cc/trees/client_layer_tree_host_impl.cc:135-136;
    // cc/animation/scroll_offset_animations_impl.cc:331-352.
    // The source delegate performs live membership queries and may synchronously
    // finish an animation. Lend the same client facet, retaining the actual Host
    // and all remaining services as the lexical mutation target.
    pub fn HandleRemovedScrollAnimatingElements(
        &mut self,
        active: bool,
        context: &mut HostImplContext<'_>,
    ) {
        let owner = self.owner_id_;
        context.services.WithClientFacet(&mut |client, remaining| {
            let mut target = HostImplAnimationTarget {
                host: self,
                context: HostImplContext {
                    services: remaining,
                },
            };
            client.ClientHandleRemovedScrollAnimatingElements(owner, active, &mut target);
        });
    }
}

// Source: cc/input/input_handler.cc:101-107; cc/trees/layer_tree_host_impl.cc:4982-4986.
// The actual canonical InputHandler is constructed against the live field
// facade, then moved once into the native delegate slot after that borrow ends.
impl LayerTreeHostImpl {
    pub fn CreateInputHandler(
        &mut self,
        c: &mut HostImplContext<'_>,
    ) -> compositor_input::input_handler::InputHandlerWeak {
        assert!(
            self.input_delegate_.is_none(),
            "one canonical input owner per Host"
        );
        let (input, weak) = self.WithInputRuntime(c, |host| {
            crate::cc::input::input_handler::InputHandler::CreateUnbound(host)
        });
        self.BindToInputHandler(input);
        weak
    }
}

// Source: cc/trees/layer_tree_impl.cc:182-187;
// cc/layers/picture_layer_impl.cc:105-109 and implicit member destructors.
// Rust borrow split for destruction only: detached unique layer owners remain
// on this stack while their actual sibling twins and resident manager are lent.
pub fn ShutdownCpuResidentTree(
    host: &mut LayerTreeHostImpl,
    id: crate::cc::trees::layer_tree_impl::services::LayerTreeId,
    context: &mut HostImplContext<'_>,
) {

    // Source: cc/trees/layer_tree_impl.cc:182-187 and the implicit
    // unique_ptr<LayerImpl> destructors owned by LayerTreeImpl.  Use the same
    // most-derived destruction path as TreeSynchronizer: it disconnects
    // PictureLayerImpl twins, releases their tiles, and synchronously shuts
    // down registered scrollbar layers while this tree and Host are live.
    // Keeping a separate Picture-only teardown here skipped the scrollbar
    // destructor contract during Host shutdown.
    let owner = host.owner_id_;
    let active = host.active_tree_.as_ref().map(|tree| tree.id) == Some(id);
    let shutdown = |tree: &mut crate::cc::trees::layer_tree_impl::LayerTreeImpl,
                    tree_context: &mut crate::cc::trees::layer_tree_impl::LayerTreeContext<'_,
    >| {
        let layers = tree.DetachLayers();
        tree.DestroyDetachedLayers(layers, tree_context);
        tree.FinishShutdownWithHost(owner, |_| active, || tree_context.host.MonotonicTimeNow());
    };

    if active {
        host.WithActiveTree(context, shutdown);
    } else if host.pending_tree_.as_ref().map(|tree| tree.id) == Some(id) {
        host.WithPendingTree(context, shutdown);
    } else {
        assert_eq!(
            host.recycle_tree_.as_ref().map(|tree| tree.id),
            Some(id),
            "source resident recycle tree"
        );
        host.WithRecycleTree(context, shutdown);
    }
}
