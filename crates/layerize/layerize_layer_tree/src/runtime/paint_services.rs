//! The cc main layer services (cc/layers/layer.cc:79,97-100,1584,1759,
//! picture_layer.cc:27-36,49,116-150, solid_color_layer.cc:19-23,
//! recording_source.cc:45-66,150-164): layer ids, cc feature
//! switches, DisplayItemList / PaintOpBuffer creation, picture recording and
//! the trace hooks. Split from layerize's MainPaintServices so the cc
//! layers name no Blink type: Chromium's cc::Layer reads its LayerTreeHost
//! settings and cc/paint factories, never Blink's GeometryMapper or
//! PaintArtifactCompositor (cc/layers/layer.cc:79-100, picture_layer.cc:116-150,
//! recording_source.cc:45-66). The Blink services (`layerize`'s
//! MainPaintServices) own one of these and lend it to the LayerContext.
//! This owner holds independent raster value/diagnostic leases, never a Page,
//! Layer, PAC or PaintArtifact backpointer. It is concrete over the
//! cc value types and the one Skia value backend (`SkRegion`).
use super::paint::{self, PaintConfigurationError, SkiaPaintPlatform};
use crate::{geometry::Vector2dF, input_types::ElementId, skia_region::SkRegion};
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc,
};

pub use crate::runtime::main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics};

/// The cc main layer services the LayerContext lends to the main layers.
/// No single Chromium class matches; this owner gathers the process-wide cc
/// objects and functions a main cc::Layer reaches directly:
/// - the layer id sequence of `Layer::GetNextLayerId`
///   (cc/layers/layer.cc:79,97-100, `base::AtomicSequenceNumber`);
/// - the cc feature switch the layers read (`features::IsCCSlimmingEnabled`,
///   cc/base/features.h:84) and the Blink runtime features PictureLayer and
///   the PAC read (RasterInducingScroll, ScrollingContentsCullRectOnScrollNode;
///   runtime_enabled_features.json5:4964,5375), carried in `PaintFeatureValues`;
/// - `cc::DisplayItemList` / `cc::PaintOpBuffer` construction
///   (cc/paint/display_item_list.h:44-287, cc/paint/paint_op_buffer.h:115-401);
/// - the picture recorder (`cc::PaintRecorder`, cc/paint/paint_recorder.h:16-32);
/// - the TRACE_EVENT scopes of cc/layers/layer.cc:1584,1759,
///   picture_layer.cc:49,128, recording_source.cc:46,159 and
///   cc/trees/tree_synchronizer.cc:77,111,141,159.
pub struct MainLayerServices {
    pub features: PaintFeatureValues,
    /// Native diagnostics and the external SkPicture recording target.
    platform: Arc<SkiaPaintPlatform>,
    pictures: Arc<dyn paint::IPictureRecordingEngine>,
    scrollbars: Arc<dyn paint::IScrollbarRasterEngine>,
}
impl MainLayerServices {
    pub fn new(
        features: PaintFeatureValues,
        platform: Arc<SkiaPaintPlatform>,
        pictures: Arc<dyn paint::IPictureRecordingEngine>,
        scrollbars: Arc<dyn paint::IScrollbarRasterEngine>,
    ) -> Self {
        Self {
            features,
            platform,
            pictures,
            scrollbars,
        }
    }
    pub fn CreatePaintOpBuffer(&self) -> paint::CpuPaintOpBuffer {
        paint::CpuPaintOpBuffer::new(self.PaintValues())
    }
    /// The shared cc/paint value capability; the impl half leases it as
    /// `CpuImplPaintServices`.
    pub fn PaintValues(&self) -> Arc<dyn paint::CpuPaintValueServices> {
        self.platform.Values()
    }
    /// The embedding's diagnostics/recording platform.
    pub fn Platform(&self) -> &Arc<SkiaPaintPlatform> {
        &self.platform
    }
    pub fn CreateDisplayItemList(&self) -> paint::ContentDisplayItemList {
        paint::ContentDisplayItemList::new_with_buffer(self.CreatePaintOpBuffer())
    }
}
impl MainLayerServices {
    /// The default CPU construction of the cc main services over the Skia
    /// paint platform. Unsupported pixel diagnostics fail in layerize's
    /// NewMainPaintServices before this runs.
    pub fn Create(
        features: PaintFeatureValues,
        diagnostics: SkiaPaintDiagnostics,
        allocator: memory_allocator::MemoryAllocator,
    ) -> Result<MainLayerServices, PaintConfigurationError> {
        let platform = SkiaPaintPlatform::Create(
            diagnostics, features.opaque_solid_color_layers_only, allocator,
        )?;
        Ok(MainLayerServices::new(
            features,
            platform,
            Arc::new(paint::PictureRecordingEngine),
            Arc::new(paint::ScrollbarRasterEngine),
        ))
    }
}
// Source: cc/layers/layer.cc:79,97-100. AtomicSequenceNumber starts at zero;
// canonical Layer::GetNextLayerId adds one at its original source call site.
static NEXT_LAYER_ID: AtomicI32 = AtomicI32::new(0);
// The main cc Layer services (cc/layers/layer.cc:79,97-100,1584,1759,
// picture_layer.cc:49,128,
// solid_color_layer.cc:19-23) the LayerContext lends.
impl MainLayerServices {
    pub fn TraceLayer(&self, event: &str, element: Option<ElementId>) {
        self.platform.TraceLayer(event, element)
    }
    pub fn Vector2dFToString(&self, value: Vector2dF) -> String {
        self.platform.Vector2dFToString(value)
    }
    pub fn NextLayerIdSequenceValue(&self) -> i32 {
        NEXT_LAYER_ID.fetch_add(1, Ordering::Relaxed)
    }
    pub fn IsCCSlimmingEnabled(&self) -> bool {
        self.features.cc_slimming
    }
    pub fn RasterInducingScrollEnabled(&self) -> bool {
        self.features.raster_inducing_scroll
    }
    pub fn ScrollingContentsCullRectOnScrollNodeEnabled(&self) -> bool {
        self.features.scrolling_contents_cull_rect
    }
    pub fn CreateObjectTracker(&self, id: i32) -> paint::ObjectTracker {
        self.platform.CreateObjectTracker(id)
    }
    pub fn BeginPushPropertiesTrace(&self) -> paint::PaintTraceScope {
        self.platform.BeginPushPropertiesTrace()
    }
    pub fn BeginUpdateTrace(&self, frame: i32) -> paint::PaintTraceScope {
        self.platform.BeginUpdateTrace(frame)
    }
    pub fn BeginUpdateLayerTask(&self, id: i32, host: i32) -> paint::PaintTraceScope {
        self.platform.BeginUpdateLayerTask(id, host)
    }
    pub fn RecordPicture(
        &self,
        size: crate::geometry::Size,
        source: paint::PictureSource<'_>,
    ) -> Arc<paint::Picture> {
        self.pictures.RecordPicture(self.PaintValues(), size, source)
    }
    pub fn ScrollbarRaster(&self) -> &dyn paint::IScrollbarRasterEngine {
        self.scrollbars.as_ref()
    }
}

// Source: cc/trees/tree_synchronizer.cc:77,111,141,159 TRACE_EVENT scopes, which
// FinishCommit runs on impl with the main services lent to the commit.
// Moved from compositor/src/runtime/paint_services.rs.
impl crate::main_callbacks::SynchronizationTrace for MainLayerServices {
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.Platform().TraceScope("cc", name, count)
    }
}
