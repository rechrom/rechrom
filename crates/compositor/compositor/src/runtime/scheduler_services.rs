//! Native scheduling placement and diagnostics. Canonical Scheduler owns all
//! scheduling policy; queued closures carry task values and cancellation only.
use super::{
    execution::{EngineTask, EngineTaskQueue},
    services::EventSink,
};
use compositor_scheduler::services::SchedulerFeatures;
use compositor_scheduler::services::SchedulerServices;
use compositor_scheduler::services::SchedulerTraceEvent;
use compositor_scheduler::scheduler_host::SchedulerHost;
use compositor_scheduler::scheduler_host::SchedulerTask;
use compositor_scheduler::scheduler_host::SchedulerTrace;
use compositor_scheduler::trace_sink::TraceEvent;
use crate::cc::scheduler::scheduler_state_machine::BeginImplFrameDeadlineMode;
use crate::engine::CompositorExecutor;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

pub(crate) struct SchedulerConfig {
    pub features: SchedulerFeatures,
    pub slim_scheduler: bool,
    pub webview_scheduler: bool,
    pub registered_trace_categories: BTreeSet<&'static str>,
    pub enabled_trace_categories: BTreeSet<&'static str>,
}
#[derive(Clone, Debug)]
pub(crate) enum SchedulerEffect {
    NeedsBeginFrameChanged { needed: bool },
}
#[derive(Clone, Default)]
pub(crate) struct SchedulerEffects(Arc<Mutex<VecDeque<SchedulerEffect>>>);
impl SchedulerEffects {
    pub(crate) fn Pop(&self) -> Option<SchedulerEffect> {
        self.0
            .lock()
            .expect("scheduler effect transport")
            .pop_front()
    }
    pub(crate) fn IsEmpty(&self) -> bool {
        self.0
            .lock()
            .expect("scheduler effect transport")
            .is_empty()
    }
}
pub(crate) struct EngineSchedulerHost {
    observer_id: u64,
    executor: Arc<dyn CompositorExecutor>,
    commands: EngineTaskQueue,
    effects: SchedulerEffects,
    events: Arc<EventSink>,
    config: Mutex<SchedulerConfig>,
    pending: Arc<Mutex<HashMap<SchedulerTask, Arc<AtomicBool>>>>,
}
impl EngineSchedulerHost {
    pub(crate) fn new(
        observer_id: u64,
        executor: Arc<dyn CompositorExecutor>,
        commands: EngineTaskQueue,
        effects: SchedulerEffects,
        events: Arc<EventSink>,
        config: SchedulerConfig,
    ) -> Self {
        assert_ne!(observer_id, 0);
        Self {
            observer_id,
            executor,
            commands,
            effects,
            events,
            config: Mutex::new(config),
            pending: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}
impl SchedulerServices for EngineSchedulerHost {
    fn trace_track_id(&self) -> u64 {
        self.observer_id
    }
    fn features(&self) -> SchedulerFeatures {
        self.config
            .lock()
            .expect("native scheduler feature inputs")
            .features
    }
    fn SetIsEligibleForThrottleMainFrameTo60Hz(&self, eligible: bool) {
        self.config
            .lock()
            .expect("native scheduler feature inputs")
            .features
            .is_eligible_for_throttle_main_frame_to_60hz = eligible;
    }
    fn tracing_enabled(&self, category: &'static str) -> bool {
        self.config
            .lock()
            .expect("native scheduler features")
            .enabled_trace_categories
            .contains(category)
    }
    fn Trace(&self, event: SchedulerTraceEvent) {
        self.events.Emit(event.category, format!("{event:?}"));
    }
    fn ShouldRecordSubsampledMetric(&self, probability: f64) -> bool {
        assert!((0.0..=1.0).contains(&probability));
        // Independent native sampling, not a fabricated fixed metric decision.
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).expect("native metric sampling entropy");
        let uniform = (u64::from_ne_bytes(bytes) >> 11) as f64 / ((1u64 << 53) as f64);
        uniform < probability
    }
    fn HistogramBoolean(&self, name: &'static str, value: bool) {
        self.events
            .HistogramCount(name, if value { 1.0 } else { 0.0 });
    }
    fn Diagnostic(&self, message: &'static str, count: u32) {
        self.events
            .Emit("cc.scheduler", format!("{message} count={count}"));
    }
}
impl SchedulerHost for EngineSchedulerHost {
    fn TraceCategoryPointerPresent(&self, category: &'static str) -> bool {
        self.config
            .lock()
            .expect("native scheduler features")
            .registered_trace_categories
            .contains(category)
    }
    fn observer_id(&self) -> u64 {
        self.observer_id
    }
    fn Now(&self) -> compositor_scheduler::TimeTicks {
        self.executor.Now()
    }
    fn PostTask(
        &self,
        task: SchedulerTask,
        deadline: Option<compositor_scheduler::TimeTicks>,
        _precise: bool,
    ) {
        assert_eq!(task.observer_id, self.observer_id);
        let alive = Arc::new(AtomicBool::new(true));
        assert!(self
            .pending
            .lock()
            .expect("native scheduler tasks")
            .insert(task, alive.clone())
            .is_none());
        let pending = self.pending.clone();
        let commands = self.commands.clone();
        let delivery = Box::new(move || {
            let deliver = alive.swap(false, Ordering::AcqRel);
            pending
                .lock()
                .expect("native scheduler tasks")
                .remove(&task);
            if deliver {
                commands.Push(EngineTask::Scheduler(task));
            }
        });
        match deadline {
            Some(when) => self.executor.ExecuteAfter(
                (when - self.executor.Now()).max(compositor_scheduler::TimeDelta::default()),
                delivery,
            ),
            None => self.executor.Execute(delivery),
        }
    }
    fn CancelTask(&self, task: SchedulerTask) {
        assert_eq!(task.observer_id, self.observer_id);
        if let Some(alive) = self
            .pending
            .lock()
            .expect("native scheduler tasks")
            .remove(&task)
        {
            alive.store(false, Ordering::Release);
        }
    }
    fn SlimSchedulerEnabled(&self) -> bool {
        self.config
            .lock()
            .expect("native scheduler features")
            .slim_scheduler
    }
    fn WebviewSchedulerStateMachineEnabled(&self) -> bool {
        self.config
            .lock()
            .expect("native scheduler features")
            .webview_scheduler
    }
    // The host id names the Scheduler's LayerTreeHost; this host serves that
    // one Engine, so the consumer needs only the value.
    fn NeedsBeginFrameChanged(&self, layer_tree_host_id: i32, needed: bool) {
        use browser_tracing::timeline as tl;
        tl::instant(tl::FRAMES, "NeedsBeginFrameChanged", &|| {
            tl::json!({"layerTreeId":layer_tree_host_id,"data":{"needsBeginFrame":needed}})
        });
        self.effects
            .0
            .lock()
            .expect("scheduler effect transport")
            .push_back(SchedulerEffect::NeedsBeginFrameChanged { needed });
    }
    fn HistogramDeadlineMode(&self, name: &'static str, mode: BeginImplFrameDeadlineMode) {
        self.events.HistogramCount(name, mode as u8 as f32);
    }
    fn BeginFrameTrace(&self, event: TraceEvent) {
        self.events.Emit("cc.begin_frame", format!("{event:?}"));
    }
    fn SchedulerStateTrace(&self, state: SchedulerTrace) {
        self.events.Emit("cc.scheduler.state", format!("{state:?}"));
    }
}
impl Drop for EngineSchedulerHost {
    fn drop(&mut self) {
        for (_, alive) in self.pending.lock().expect("native scheduler tasks").drain() {
            alive.store(false, Ordering::Release);
        }
    }
}

/// The one canonical timing history (cc/metrics/compositor_timing_history.h),
/// shared by the Scheduler and ProxyImpl::CommitDurationSampleCountForTesting.
/// The mutex is never held across a Scheduler/Host callback; no timestamps or
/// estimates are duplicated.
pub(crate) type TimingHistory =
    Mutex<crate::cc::metrics::compositor_timing_history::CompositorTimingHistory>;
struct TimingServices {
    executor: Arc<dyn CompositorExecutor>,
    events: Arc<EventSink>,
}
impl crate::cc::metrics::compositor_timing_history::TimingHistoryServices for TimingServices {
    fn Now(&self) -> compositor_scheduler::TimeTicks {
        self.executor.Now()
    }
    fn DrawIntervalHistogram(
        &self,
        name: &'static str,
        sample: compositor_scheduler::TimeDelta,
        buckets: &[i32],
    ) {
        self.events
            .HistogramCustomTimeBuckets(name, sample, buckets);
    }
    fn TraceClearHistory(&self) {
        self.events.Emit(
            "cc,benchmark",
            "CompositorTimingHistory::ClearHistory".to_string(),
        );
    }
}
pub(crate) fn CreateTimingHistory(
    category: crate::cc::metrics::compositor_timing_history::UMACategory,
    executor: Arc<dyn CompositorExecutor>,
    events: Arc<EventSink>,
) -> TimingHistory {
    Mutex::new(
        crate::cc::metrics::compositor_timing_history::CompositorTimingHistory::new(
            category,
            Arc::new(TimingServices { executor, events }),
        ),
    )
}
