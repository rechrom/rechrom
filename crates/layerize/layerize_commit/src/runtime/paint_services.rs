//! The cc main layer services (cc/layers/layer.cc, picture_layer.cc,
//! solid_color_layer.cc, recording_source.cc): layer ids, cc feature
//! switches, DisplayItemList / PaintOpBuffer creation, picture recording and
//! the trace hooks. Split from layerize's CpuMainPaintServices so the cc
//! layers name no Blink type: Chromium's cc::Layer reads its LayerTreeHost
//! settings and cc/paint factories, never Blink's GeometryMapper or
//! PaintArtifactCompositor (cc/layers/layer.cc:79-100, picture_layer.cc,
//! recording_source.cc). The Blink services (`layerize`'s
//! CpuMainPaintServices) own one of these and lend it to the LayerContext.
//! This owner holds independent raster value/diagnostic leases, never a Page,
//! Layer, PAC or PaintArtifact backpointer. It is concrete over the one cc
//! family (`MainFamily`) and the one Skia value backend (`SkRegion`).
use super::paint::{self, NewSkiaPaintPlatform, PaintConfigurationError, SkiaPaintPlatform};
use crate::{geometry::Vector2dF, input_types::ElementId, skia_region::SkRegion};
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc,
};

pub use crate::runtime::main_paint_config::{CpuPaintFeatures, SkiaPaintDiagnostics};

/// The cc main paint services the LayerContext lends to the main layers.
pub struct CcMainPaintServices {
    pub features: CpuPaintFeatures,
    values: Arc<dyn paint::CpuPaintValueServices<SkRegion>>,
    /// Native diagnostics and the external SkPicture recording target.
    platform: Arc<SkiaPaintPlatform>,
}
impl CcMainPaintServices {
    pub fn new(
        features: CpuPaintFeatures,
        values: Arc<dyn paint::CpuPaintValueServices<SkRegion>>,
        platform: Arc<SkiaPaintPlatform>,
    ) -> Self {
        Self {
            features,
            values,
            platform,
        }
    }
    pub fn CreatePaintOpBuffer(&self) -> paint::CpuPaintOpBuffer<SkRegion> {
        paint::CpuPaintOpBuffer::new(self.values.clone())
    }
    /// The shared cc/paint value capability; the impl half leases it as
    /// `CpuImplPaintServices`.
    pub fn PaintValues(&self) -> Arc<dyn paint::CpuPaintValueServices<SkRegion>> {
        self.values.clone()
    }
    /// The embedding's diagnostics/recording platform.
    pub fn Platform(&self) -> &Arc<SkiaPaintPlatform> {
        &self.platform
    }
    pub fn CreateDisplayItemList(&self) -> paint::ContentDisplayItemList<SkRegion> {
        paint::ContentDisplayItemList::new_with_buffer(self.CreatePaintOpBuffer())
    }
}
/// The default CPU construction of the cc main services over the Skia paint
/// platform. Unsupported pixel diagnostics fail in layerize's
/// NewCpuMainPaintServices before this runs.
pub fn NewCcMainPaintServices(
    features: CpuPaintFeatures,
    diagnostics: SkiaPaintDiagnostics,
) -> Result<CcMainPaintServices, PaintConfigurationError> {
    let platform = NewSkiaPaintPlatform(diagnostics)?;
    Ok(CcMainPaintServices::new(features, platform.Values(), platform))
}
// Source: cc/layers/layer.cc:79,97-100. AtomicSequenceNumber starts at zero;
// canonical Layer::GetNextLayerId adds one at its original source call site.
static NEXT_LAYER_ID: AtomicI32 = AtomicI32::new(0);
// The main cc Layer services (cc/layers/layer.cc, picture_layer.cc,
// solid_color_layer.cc) the LayerContext lends.
impl CcMainPaintServices {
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
    pub fn CreatePictureRecorder(&self) -> paint::SkPictureRecorder {
        self.platform.CreatePictureRecorder()
    }
}

// Source: cc/trees/tree_synchronizer.cc TRACE_EVENT scopes, which
// FinishCommit runs on impl with the main services lent to the commit.
// Moved from compositor/src/runtime/paint_services.rs.
impl crate::main_callbacks::SynchronizationTrace for CcMainPaintServices {
    fn TraceScope(&self, name: &str, count: Option<usize>) {
        self.Platform().TraceScope("cc", name, count)
    }
}
