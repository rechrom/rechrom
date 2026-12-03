//! Native frame-build diagnostics, geometry values and instrumentation. This
//! facade never owns a Host, frame, tree or the algorithms selecting render passes.
use super::engine_factory::FactoryCapabilities;
use compositor_draw::frame_data_boundary::FrameDataTraceServices;
use layerize_commit::geometry::Rect;
use compositor_trees::cc::trees::layer_tree_host_impl::services::*;
use crate::cc::scheduler::draw_result::DrawResult;
use crate::cc::trees::frame_data::FrameData;
use crate::CompositorTypes;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
// Source dependency: base/debug/crash_logging.h:66-97; .cc:48-88. This is an
// actual native crash annotation owner. A scope sets the key, and Drop clears
// the same key; it never captures compositor state or pretends to be a lock.
#[derive(Default)]
struct CrashKeys {
    values: Mutex<BTreeMap<String, Vec<u8>>>,
}
struct CrashKeyScope {
    owner: Arc<CrashKeys>,
    name: String,
}
impl HostCrashKey for CrashKeyScope {}
impl Drop for CrashKeyScope {
    fn drop(&mut self) {
        self.owner
            .values
            .lock()
            .expect("crash annotations")
            .remove(&self.name);
    }
}
pub(crate) struct FrameBuildServices {
    capabilities: Arc<FactoryCapabilities>,
    crash: Arc<CrashKeys>,
}
impl FrameBuildServices {
    pub(crate) fn new(capabilities: Arc<FactoryCapabilities>) -> Self {
        Self {
            capabilities,
            crash: Arc::new(CrashKeys::default()),
        }
    }
}
impl FrameDataTraceServices for FrameBuildServices {
    type TracedValueJSON = HostFrameTraceJson<super::host::TraceValue>;
    fn GetClientNameForMetrics(&self) -> Option<&str> {
        self.capabilities
            .diagnostics
            .client_name_for_metrics
            .as_deref()
    }
    fn TraceCategoryEnabled(&self, category: &str) -> bool {
        self.capabilities.frame_trace_categories.contains(category)
    }
    fn NewTracedValueJSON(&self) -> Self::TracedValueJSON {
        HostFrameTraceJson(super::host_picture_services::boxed_trace_value())
    }
}
impl HostImplBServices for FrameBuildServices {
    fn TraceEmptyDamageRect(&self) {
        self.capabilities
            .events
            .Emit("cc", "EmptyDamageRect".into())
    }
    fn TraceCalculateRenderPassesBegin(&self, size: u64, high: bool) {
        self.capabilities.events.Emit(
            "cc",
            format!("CalculateRenderPasses begin size={size} requires_high_res={high}"),
        )
    }
    fn TraceCalculateRenderPassesEnd(&self, result: DrawResult, missing: Option<i32>) {
        self.capabilities.events.Emit(
            "cc",
            format!("CalculateRenderPasses end result={result:?} missing_tiles={missing:?}"),
        )
    }
    fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool {
        assert!((0.0..=1.0).contains(&probability));
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).expect("native sampling entropy");
        let uniform = (u64::from_ne_bytes(bytes) >> 11) as f64 / ((1u64 << 53) as f64);
        uniform < probability
    }
    fn CrashKey(&mut self, name: &str, value: HostCrashKeyValue) -> Box<dyn HostCrashKey> {
        let (value, size) = match value {
            HostCrashKeyValue::String64(v) => (v, 64),
            HostCrashKeyValue::String32(v) => (v, 32),
            HostCrashKeyValue::String256(v) => (v, 256),
            HostCrashKeyValue::Boolean(v) => (v.to_string(), 32),
            HostCrashKeyValue::Number(v) => (v.to_string(), 32),
        };
        let mut bytes = value.into_bytes();
        bytes.truncate(size);
        self.crash
            .values
            .lock()
            .expect("crash annotations")
            .insert(name.into(), bytes);
        Box::new(CrashKeyScope {
            owner: self.crash.clone(),
            name: name.into(),
        })
    }
    fn DumpWillBeCheck(&self, condition: bool, message: &str) {
        if !condition {
            let keys = self.crash.values.lock().expect("crash annotations");
            self.capabilities.events.Emit(
                "compositor.check",
                format!("{message}; crash_keys={:?}", *keys),
            )
        }
    }
    fn AddVisibleContentArea(&mut self, stats: HostImplRenderingStatsId, area: i64) {
        self.capabilities
            .rendering_stats
            .AddVisibleContentArea(stats, area)
    }
    fn AddApproximatedVisibleContentArea(&mut self, stats: HostImplRenderingStatsId, area: i64) {
        self.capabilities
            .rendering_stats
            .AddApproximatedVisibleContentArea(stats, area)
    }
    fn TickWorkletAnimations(&mut self, host: &mut super::input::MutatorHost) {
        assert_eq!(host.0.identity(), self.capabilities.animations.identity());
        self.capabilities.animations.TickWorkletAnimations()
    }
    fn TracePrepareToDraw(&self, frame: i32) {
        self.capabilities
            .events
            .Emit("cc", format!("PrepareToDraw source_frame_number={frame}"))
    }
    fn VerboseLogFrame(&self, frame: &FrameData) {
        if self
            .capabilities
            .diagnostics
            .maximum_vlog_level
            .is_some_and(|level| level >= 3)
        {
            self.capabilities
                .events
                .Emit("compositor.vlog", frame.ToString(self))
        }
    }
    fn BeginMainFrameReasonScroll(&self) -> super::input::BeginMainFrameReason {
        super::input::BeginMainFrameReason::kScroll
    }
    // Source dependency: ui/gfx/geometry/rect.cc:119-123,132-135;
    // ui/gfx/geometry/insets_outsets_base.cc:15-18.
    fn RectOutset(&self, rect: &mut Rect, amount: i32) {
        let inset = amount.saturating_neg();
        rect.Inset(inset, inset, inset, inset)
    }
    fn RectInsetsString(&self, outer: Rect, inner: Rect) -> String {
        format!(
            "x:{},{} y:{},{}",
            inner.x.saturating_sub(outer.x),
            outer.right().saturating_sub(inner.right()),
            inner.y.saturating_sub(outer.y),
            outer.bottom().saturating_sub(inner.bottom())
        )
    }
}
