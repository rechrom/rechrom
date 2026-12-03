//! Viz values and tracing services consumed by canonical FrameData. No frame
//! preparation, surface selection, render-pass filtering or tree state lives here.
use compositor_tree::LayerTreeId;

/// A live, current active-tree borrow. The ID must identify this resident
/// allocation, never a recycled slot number or a newly materialized list.
// Kept: LayerTreeImpl::GetRenderSurfaceList() upward read of FrameData (a
// value below LayerTreeImpl); impls: LayerTreeImpl and the RenderPassState
// borrow split of LayerTreeHostImpl.
pub trait FrameDataSurfaceList {
    fn ActiveTreeId(&self) -> LayerTreeId;
    fn GetActiveRenderSurfaceList(&self) -> &[i32];
}

// Kept: embedder service (base::trace_event::TracedValue, the trace sink's
// value builder; impl HostFrameTraceJson in the facade).
pub trait FrameDataTraceValue {
    fn SetBoolean(&mut self, name: &str, value: bool);
    fn BeginArray(&mut self, name: &str);
    fn BeginDictionary(&mut self);
    fn EndDictionary(&mut self);
    fn EndArray(&mut self);
}

// Kept: embedder service (base::trace_event::TracedValueJSON).
pub trait FrameDataTraceJson: FrameDataTraceValue {
    fn ToFormattedJSON(&self) -> String;
}

// Kept: embedder service (trace categories and the metrics client name;
// impls: runtime::frame_build::FrameBuildServices and the host forwarder).
pub trait FrameDataTraceServices {
    type TracedValueJSON: FrameDataTraceJson;
    fn GetClientNameForMetrics(&self) -> Option<&str>;
    fn TraceCategoryEnabled(&self, category: &str) -> bool;
    fn NewTracedValueJSON(&self) -> Self::TracedValueJSON;
}
