//! Native value and platform facets consumed by canonical PictureLayerImpl.
//!
//! Chromium correspondence:
//! - cc/layers/layer_impl.cc:96-103,576-584,999-1027
//! - cc/layers/picture_layer_impl.cc:280-296,1814-1835
//! - ui/gfx/geometry/size.cc:77-86
//! - ui/gfx/geometry/transform_util.cc:124-181
//! - components/viz/common/traced_value.cc:12-52
//!
//! These objects contain only explicit feature values and native diagnostic/
//! resource capabilities. They retain no Host, tree, layer, tile or Page.

use crate::runtime::skia::SkRegion;
use super::{
    client_resources::RasterClientResources,
    host::{TraceValue, TraceValueBackend},
    host_lifecycle::HostLifecycle,
    services::EventSink,
    tile_execution::TileExecution,
    types::{CpuCompositorTypes, CpuSkiaBackend, DeletionTrace},
};
use layerize_commit::geometry::Size;
use layerize_commit::geometry::TracedValue;
use layerize_commit::geometry::Vector2dF;
use compositor_trees::cc::trees::layer_tree_host_impl::host_picture::HostPictureMutationServices;
use compositor_trees::cc::trees::layer_tree_host_impl::host_picture::HostPictureReadEnvironment;
use compositor_trees::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices;
use compositor_input::input_types::ElementId;
use compositor_layers::cc::layers::layer_impl::context::LayerImplDeletionTrace;
use compositor_layers::cc::layers::layer_impl::context::LayerImplServices;
use compositor_layers::cc::layers::layer_impl::context::LayerImplTraceValue;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostColorContextServices;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplContextProviderId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplDelegateId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplFrameSinkId;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostTraceValue;
use compositor_trees::cc::trees::layer_tree_impl::services::ResourceId;
use compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerImplServices;
use layerize_commit::property_types::PropertyTrace;
use layerize_commit::property_types::TracedValueJSON;
use compositor_scheduler::settings::LayerTreeSettingsFeatures;
use compositor_layers::cc::layers::tile_based_layer_impl::render_pass::TileBasedTrace;
use compositor_tile::tile_types::{PictureLayerTilingId, TileTraceId};
use std::sync::{
    atomic::{AtomicI32, AtomicU64, Ordering},
    Arc, Mutex,
};

// The live scheduler/frame-sink queries are FactoryPictureState (its only
// implementation), which shares the scheduler's own atomics and retains no
// compositor owner.
use super::engine_queries::FactoryPictureState;

/// Explicit process feature values. There is no `Default`: Engine assembly
/// must pass the actual configured values used by this Page's compositor.
#[derive(Clone, Debug)]
pub(crate) struct HostPictureFeatures {
    /// The process feature values LayerTreeSettings reads, shared with the
    /// main half's settings (compositor_values).
    pub settings: compositor_values::layer_tree_settings_features::LayerTreeSettingsFeatureValues,
    pub low_end_device: bool,
    pub cc_slimming: bool,
    pub compute_raster_translate_for_external_scale: bool,
    pub raw_draw: bool,
    pub raw_draw_tile_size_factor: f64,
}

impl LayerTreeSettingsFeatures for HostPictureFeatures {
    fn UseLayerListsByDefault(&self) -> bool {
        self.settings.UseLayerListsByDefault()
    }
    fn TreesInViz(&self) -> bool {
        self.settings.TreesInViz()
    }
    fn TreeAnimationsInViz(&self) -> bool {
        self.settings.TreeAnimationsInViz()
    }
    fn DeferImplInvalidation(&self) -> bool {
        self.settings.DeferImplInvalidation()
    }
    fn DeferImplInvalidationFrames(&self) -> i32 {
        self.settings.DeferImplInvalidationFrames()
    }
    fn ScrollEventDispatchMode(&self) -> &str {
        self.settings.ScrollEventDispatchMode()
    }
    fn WaitForLateScrollEvents(&self) -> bool {
        self.settings.WaitForLateScrollEvents()
    }
    fn WaitForLateScrollEventsDeadlineRatio(&self) -> f64 {
        self.settings.WaitForLateScrollEventsDeadlineRatio()
    }
    fn ImageDecodeWorkingSetBytes(&self, for_renderer: bool) -> usize {
        self.settings.ImageDecodeWorkingSetBytes(for_renderer)
    }
}

pub(crate) struct HostPictureEnvironment {
    features: Arc<HostPictureFeatures>,
    state: Arc<FactoryPictureState>,
}

impl HostPictureEnvironment {
    pub(crate) fn new(
        features: Arc<HostPictureFeatures>,
        state: Arc<FactoryPictureState>,
    ) -> Self {
        Self { features, state }
    }
}

impl HostColorContextServices for HostPictureEnvironment {
    fn FrameSinkContextProvider(
        &self,
        sink: HostImplFrameSinkId,
    ) -> Option<HostImplContextProviderId> {
        self.state.FrameSinkContextProvider(sink)
    }
}

impl HostPictureReadEnvironment for HostPictureEnvironment {
    fn SettingsFeatures(&self) -> &dyn LayerTreeSettingsFeatures {
        self.features.as_ref()
    }
    fn IsLowEndDevice(&self) -> bool {
        self.features.low_end_device
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.features.cc_slimming
    }
    fn IsReadyToActivate(&self, delegate: HostImplDelegateId) -> bool {
        self.state.IsReadyToActivate(delegate)
    }
}

struct LayerTraceValue {
    value: TracedValueJSON,
}

impl LayerTraceValue {
    fn new() -> Self {
        Self {
            value: TracedValueJSON::default(),
        }
    }
}

impl TracedValue for LayerTraceValue {
    fn BeginDictionary(&mut self, name: &str) {
        self.value.BeginDictionary(name)
    }
    fn EndDictionary(&mut self) {
        self.value.EndDictionary()
    }
    fn BeginArray(&mut self, name: &str) {
        self.value.BeginArray(name)
    }
    fn EndArray(&mut self) {
        self.value.EndArray()
    }
    fn SetDouble(&mut self, name: &str, value: f64) {
        self.value.SetDouble(name, value)
    }
    fn SetInteger(&mut self, name: &str, value: i32) {
        self.value.SetInteger(name, value)
    }
    fn AppendDouble(&mut self, value: f64) {
        self.value.AppendDouble(value)
    }
    fn AppendInteger(&mut self, value: i32) {
        self.value.AppendInteger(value)
    }
}

impl compositor_tree::property_types::PropertyTrace for LayerTraceValue {
    fn BeginDictionaryUnnamed(&mut self) {
        self.value.BeginDictionaryUnnamed()
    }
    fn SetBoolean(&mut self, name: &str, value: bool) {
        self.value.SetBoolean(name, value)
    }
    fn SetString(&mut self, name: &str, value: &str) {
        self.value.SetString(name, value)
    }
    fn AppendString(&mut self, value: &str) {
        self.value.AppendString(value)
    }
}
impl compositor_tile::tile_priority::TilePriorityTrace for LayerTraceValue {
    fn SetTileString(&mut self, name: &str, value: &str) {
        self.value.SetString(name, value)
    }
}

impl LayerImplTraceValue for LayerTraceValue {
    fn MakeDictIntoImplicitSnapshotWithCategory(
        &mut self,
        category: &str,
        base_type: &str,
        layer_type: &str,
        stable_id: i32,
    ) {
        // Source: components/viz/common/traced_value.cc:35-52.
        self.SetString("cat", category);
        self.SetString("base_type", base_type);
        self.SetString("id", &format!("{layer_type}/0x{:x}", stable_id as u32));
    }
    fn ElementIdInto(&mut self, element: ElementId) {
        layerize_commit::property_types::AddElementIdToTracedValue(element, self)
    }
    fn ToFormattedJSON(&self) -> String {
        self.value.ToFormattedJSON()
    }
}

impl HostTraceValue for LayerTraceValue {
    fn ToFormattedJSON(&self) -> String {
        self.value.ToFormattedJSON()
    }
}

pub(crate) fn boxed_trace_value() -> TraceValue {
    let value: Box<dyn TraceValueBackend> = Box::new(LayerTraceValue::new());
    TraceValue(value)
}

struct LayerDeletionTrace {
    events: Arc<dyn EventSink>,
}
impl LayerImplDeletionTrace for LayerDeletionTrace {
    fn LayerDeleted(&self, layer_id: i32, stable_id: i32) {
        self.events.Emit(
            "compositor.layer",
            format!("deleted layer={layer_id} flow=0x{:x}", stable_id as u32),
        )
    }
}

static NEXT_STABLE_LAYER_ID: AtomicI32 = AtomicI32::new(0);
static NEXT_TILING_SET_ID: AtomicU64 = AtomicU64::new(1);

/// Process-scoped identities and tracing for resident PictureLayerTilings.
/// The object owns no tiling or TileManager and therefore cannot become a
/// second layer/tile graph. Source callers keep the actual resident owner.
pub(crate) struct CpuHostPictureTileServices {
    events: Arc<dyn EventSink>,
    next_tiling_id: AtomicU64,
}

impl CpuHostPictureTileServices {
    pub(crate) fn new(events: Arc<dyn EventSink>) -> Self {
        Self {
            events,
            // Source AtomicSequenceNumber values are incremented before use.
            next_tiling_id: AtomicU64::new(0),
        }
    }
}

impl HostPictureTileServices for CpuHostPictureTileServices {
    fn AllocateTilingId(&mut self) -> PictureLayerTilingId {
        let id = self.next_tiling_id.fetch_add(1, Ordering::Relaxed) + 1;
        assert_ne!(id, 0, "picture tiling identity overflow");
        PictureLayerTilingId(id)
    }

    fn TraceTileDeleted(&self, category: &str, event: &str, id: TileTraceId, flow: &str) {
        self.events.Emit(
            "compositor.tile",
            format!("category={category} event={event} id={} flow={flow}", id.0),
        )
    }

    fn MakeTileTrace(
        &self,
        category: &str,
        value: &mut dyn PropertyTrace,
        name: &str,
        id: TileTraceId,
    ) {
        // Source: components/viz/common/traced_value.cc:35-52. The implicit
        // snapshot is tracing metadata only; it does not copy compositor state.
        value.BeginDictionary(name);
        value.SetString("cat", category);
        value.SetString("id", &format!("Tile/0x{:x}", id.0));
        value.EndDictionary();
    }
}

/// External effects used by PictureLayerImpl while the actual Picture, tiling
/// and TileManager remain borrowed by the translated host call.
pub(crate) struct CpuHostPictureMutationServices {
    lifecycle: Arc<HostLifecycle>,
    tile_execution: Arc<Mutex<TileExecution>>,
}

impl CpuHostPictureMutationServices {
    pub(crate) fn new(
        lifecycle: Arc<HostLifecycle>,
        tile_execution: Arc<Mutex<TileExecution>>,
    ) -> Self {
        Self {
            lifecycle,
            tile_execution,
        }
    }
}

impl HostPictureMutationServices for CpuHostPictureMutationServices {
    fn RequestImplSideInvalidation(
        &mut self,
        delegate: HostImplDelegateId,
        needs_first_draw_on_activation: bool,
    ) {
        self.lifecycle
            .SetNeedsImplSideInvalidation(delegate, needs_first_draw_on_activation)
    }

    fn UpdateCheckerImageDecodingHints(
        &mut self,
        checker: compositor_tile::tile_manager_services::CheckerImageTrackerId,
        modes: compositor_layers::cc::layers::picture_layer_impl::context::PictureImageDecodingModeMap,
    ) {
        self.tile_execution
            .lock()
            .expect("native tile execution")
            .images
            .UpdateCheckerImageDecodingHints(checker, modes)
    }
}

pub(crate) struct CpuPictureLayerServices {
    features: Arc<HostPictureFeatures>,
    events: Arc<dyn EventSink>,
    resources: RasterClientResources,
    marker: std::marker::PhantomData<fn() -> SkRegion>,
}

impl CpuPictureLayerServices {
    pub(crate) fn new(
        features: Arc<HostPictureFeatures>,
        events: Arc<dyn EventSink>,
        resources: RasterClientResources,
    ) -> Self {
        Self {
            features,
            events,
            resources,
            marker: std::marker::PhantomData,
        }
    }
}

impl TileBasedTrace for CpuPictureLayerServices {
    fn CheckerboardTrace(&self, missing_tile_count: i32) {
        self.events.HistogramCount(
            "Compositing.Renderer.CheckerboardedTiles",
            missing_tile_count as f32,
        )
    }
}

impl LayerImplServices for CpuPictureLayerServices {
    fn NextStableIdSequenceValue(&self) -> i32 {
        // Source AtomicSequenceNumber starts at zero; source adds one.
        NEXT_STABLE_LAYER_ID.fetch_add(1, Ordering::Relaxed) + 1
    }
    fn DeletionTrace(&self) -> DeletionTrace {
        DeletionTrace(Arc::new(LayerDeletionTrace {
            events: self.events.clone(),
        }))
    }
    fn TraceElement(&self, event: &str, element: ElementId) {
        self.events.Emit(
            "compositor.layer",
            format!("{event} element={}", element.GetInternalValue()),
        )
    }
    fn ValidateResource(&self, resource: ResourceId) {
        self.resources.ValidateResource(resource)
    }
    fn NewTracedValueJSON(&self) -> TraceValue {
        boxed_trace_value()
    }
    fn ScaleToCeiledSize(&self, size: Size, scale: f32) -> Size {
        // Source: ui/gfx/geometry/size.cc:77-86 and size_conversions.cc:15-17.
        if scale == 1.0 {
            return size;
        }
        let clamp_ceil = |value: f32| {
            if value.is_nan() {
                0
            } else {
                value.ceil().clamp(i32::MIN as f32, i32::MAX as f32) as i32
            }
        };
        Size::new(
            clamp_ceil(size.width() as f32 * scale),
            clamp_ceil(size.height() as f32 * scale),
        )
    }
    fn TryComputeTransform2dScaleComponents(
        &self,
        transform: &super::geometry::Transform<SkRegion>,
    ) -> Option<Vector2dF> {
        transform
            .as_source()
            .TryComputeTransform2dScaleComponents()
            .map(|value| Vector2dF::new(value.x(), value.y()))
    }
    fn ComputeApproximateMaxScale(&self, transform: &super::geometry::Transform<SkRegion>) -> f32 {
        // Source: ui/gfx/geometry/transform_util.cc:181-184.
        let unit = transform.as_source().MapRect(foundation::gfx::RectF::new(
            foundation::gfx::PointF::new(0.0, 0.0),
            foundation::gfx::SizeF::new(1.0, 1.0),
        ));
        unit.width().max(unit.height())
    }
}

impl PictureLayerImplServices
    for CpuPictureLayerServices
{
    fn AllocateTilingSetId(
        &mut self,
    ) -> crate::cc::tiles::raster_tile_priority_queue::PictureLayerTilingSetId {
        let id = NEXT_TILING_SET_ID.fetch_add(1, Ordering::Relaxed);
        assert_ne!(id, 0, "picture tiling-set identity overflow");
        crate::cc::tiles::raster_tile_priority_queue::PictureLayerTilingSetId(id)
    }
    fn ComputeRasterTranslateForExternalScale(&self) -> bool {
        self.features.compute_raster_translate_for_external_scale
    }
    fn MissedLCPCandidateImageDeadline(&self, missed: bool) {
        self.events.HistogramCount(
            "Compositing.DecodeLCPCandidateImage.MissedDeadline",
            if missed { 1.0 } else { 0.0 },
        )
    }
    fn SetTileIDRef(&self, tile: TileTraceId, value: &mut TraceValue, name: &str) {
        // Source: components/viz/common/traced_value.cc:20-27.
        value.BeginDictionary(name);
        value.SetString("id_ref", &format!("0x{:x}", tile.0));
        value.EndDictionary();
    }
    fn IsUsingRawDraw(&self) -> bool {
        self.features.raw_draw
    }
    fn RawDrawTileSizeFactor(&self) -> f64 {
        self.features.raw_draw_tile_size_factor
    }
}
