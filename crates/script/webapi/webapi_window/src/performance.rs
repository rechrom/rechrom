//! The retained Window clock and performance time origin shared by its
//! bindings (core/timing/window_performance.cc, performance.cc), and the
//! Event Timing entries WindowPerformance reports to script (moved from
//! crates/script/webapi/webapi/src/window_bindings/window_performance_timing.rs and
//! window_event_timing.rs).
//!
//! WindowPerformance's typed outputs enter the owning Window task source.
//! Entries retain their source timing/interaction identity; no EventRef or
//! native performance model is copied into the JavaScript timeline.
//!
//! Wave B2 (routed): [`PerformanceTimeline`] (`timeline`) is Blink's
//! Performance entry owner (performance.cc: the User Timing maps, the
//! resource and Event Timing buffers, first-input, the registered and
//! active PerformanceObservers and their delivery task). The Window
//! store installs it on the clock object when selected. `entry`
//! holds PerformanceEntry and its subclasses, `observer`
//! PerformanceObserver and PerformanceObserverEntryList, and `binding` the
//! generated `Performance*Impl` traits over them. Ready Event Timing
//! entries reach the timeline through [`BindEventTimingEffects`]'s record
//! ([`ReportEventTimingRecord`]).
pub const TIMELINE_AVAILABLE: bool = match option_env!("RECHROM_WEB_PERFORMANCE_TIMELINE") {
    Some(value) => match value.as_bytes() {
        b"0" => false,
        b"1" => true,
        _ => panic!("RECHROM_WEB_PERFORMANCE_TIMELINE must be 0 or 1"),
    },
    None => true,
};

pub use crate::idl::{
    PERFORMANCE_MEMBERS_BOOTSTRAP_SOURCE, PERFORMANCE_TIMELINE_BOOTSTRAP_SOURCE,
    PERFORMANCE_TIMELINE_INTERFACES,
};

mod binding;
mod entry;
mod event_counts;
mod observer;
mod report;
mod resource_timing;
mod timeline;
pub use binding::*;
pub use entry::*;
pub use event_counts::*;
pub use observer::*;
pub use report::*;
pub use resource_timing::*;
pub use timeline::*;

use interaction::events::{EventClock, TimeTicks};
use interaction::performance::{
    EventTimingEnvironment, PerformanceRandom, WindowPerformance, WindowPerformanceEffect,
};
use javascript::javascript_runtime::{HostObjectRef, HostValue, JavaScriptNull};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct SystemPerformanceRandom;
impl PerformanceRandom for SystemPerformanceRandom {
    fn RandIntInclusive(&self, min: u64, max: u64) -> u64 {
        assert!(min <= max);
        let range = max - min + 1;
        let limit = u64::MAX - (u64::MAX % range);
        loop {
            let mut bytes = [0; 8];
            getrandom::fill(&mut bytes).expect("WindowPerformance entropy");
            let value = u64::from_ne_bytes(bytes);
            if value < limit {
                return min + value % range;
            }
        }
    }
}

/// The facts of the Window's committed navigation that Blink's
/// PerformanceNavigation and PerformanceNavigationTiming read from the
/// Window's DocumentLoader (`DomWindow()->document()->Loader()`:
/// GetNavigationType, GetTiming().RedirectCount(), the response's status
/// and MIME type; performance_navigation.cc:45-71,
/// performance_navigation_timing.cc:47-71). The Page pushes them when the
/// frame's DocumentLoader commits the Window's Document
/// (LocalFrameClient::DidCommitNavigation).
#[derive(Clone, Debug)]
pub struct WindowNavigationTiming {
    /// The committed URL (the navigation entry's name).
    pub url: String,
    /// DocumentLoader::GetNavigationType.
    pub navigation_type: navigation_history::WebNavigationType,
    /// DocumentLoadTiming::RedirectCount (0 after a cross-origin redirect).
    pub redirect_count: u16,
    /// The navigation response's HTTP status (0 when unknown).
    pub response_status: u16,
    /// The navigation response's MIME type.
    pub content_type: String,
}

pub struct WindowPerformanceTiming {
    start: Instant,
    time_origin: f64,
    event_timing: OnceCell<Rc<WindowPerformance>>,
    /// The Window's committed navigation (`None` before the first commit,
    /// as for the initial empty Document).
    navigation: RefCell<Option<WindowNavigationTiming>>,
    /// Bumped per commit: a reused Window's timeline creates a new
    /// navigation entry (WindowPerformance::CreateNavigationTimingInstance
    /// replaces `navigation_timing_`, window_performance.cc:461-480).
    navigation_generation: Cell<u64>,
    /// `GetPage()->IsPageVisible()` when the Window's Performance was
    /// created (WindowPerformance's constructor adds it as the first
    /// visibility-state entry, window_performance.cc:315-316). The Page
    /// sets it when it binds the Window's event timing.
    initial_page_visible: Cell<bool>,
}
impl WindowPerformanceTiming {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            time_origin: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system performance epoch")
                .as_secs_f64()
                * 1000.0,
            event_timing: OnceCell::new(),
            navigation: RefCell::new(None),
            navigation_generation: Cell::new(0),
            initial_page_visible: Cell::new(true),
        }
    }
    /// The Page's visibility when the Window's Performance was created.
    pub fn SetInitialPageVisible(&self, visible: bool) {
        self.initial_page_visible.set(visible);
    }
    pub fn InitialPageVisible(&self) -> bool {
        self.initial_page_visible.get()
    }
    /// Performance::MonotonicTimeToDOMHighResTimeStamp of a TimeTicks of
    /// the Page's clock (presentation feedback, input timestamps), through
    /// the Window's WindowPerformance (its time origin and clamping); 0
    /// before the Page bound it, as for a null TimeTicks.
    pub fn TicksToDOMHighResTimeStamp(&self, time: TimeTicks) -> f64 {
        if time.is_null() {
            return 0.0;
        }
        self.event_timing
            .get()
            .map_or(0.0, |performance| performance.MonotonicTimeToDOMHighResTimeStamp(time))
    }
    /// The DocumentLoader of the Window's Document committed `navigation`.
    pub fn DidCommitNavigation(&self, navigation: WindowNavigationTiming) {
        *self.navigation.borrow_mut() = Some(navigation);
        self.navigation_generation
            .set(self.navigation_generation.get() + 1);
    }
    /// The Window's committed navigation and its commit generation.
    pub fn CommittedNavigation(&self) -> Option<(u64, WindowNavigationTiming)> {
        self.navigation
            .borrow()
            .clone()
            .map(|navigation| (self.navigation_generation.get(), navigation))
    }
    /// PerformanceNavigation::type (performance_navigation.cc:45-59): the
    /// TYPE_* constant of the DocumentLoader's navigation type
    /// (TYPE_NAVIGATE without a committed navigation).
    pub fn PerformanceNavigationType(&self) -> u16 {
        use navigation_history::WebNavigationType as T;
        match self.navigation.borrow().as_ref().map(|n| n.navigation_type) {
            Some(T::Reload | T::FormResubmittedReload) => 1,
            Some(T::BackForward | T::FormResubmittedBackForward) => 2,
            _ => 0,
        }
    }
    /// PerformanceNavigation::redirectCount (performance_navigation.cc:
    /// 61-71).
    pub fn RedirectCount(&self) -> u16 {
        self.navigation
            .borrow()
            .as_ref()
            .map_or(0, |navigation| navigation.redirect_count)
    }
    pub fn BindEventTimingEnvironment(
        &self,
        clock: Rc<dyn EventClock>,
        environment: Rc<dyn EventTimingEnvironment>,
        time_origin: TimeTicks,
        cross_origin_isolated: bool,
    ) {
        let performance = WindowPerformance::new(
            clock,
            environment,
            Rc::new(SystemPerformanceRandom),
            time_origin,
            cross_origin_isolated,
        );
        performance.BindEffectSink(Rc::new(ConsumeWithoutRealm));
        assert!(
            self.event_timing.set(performance).is_ok(),
            "bind one WindowPerformance to a Window"
        );
    }
    pub fn EventTimingSource(&self) -> Rc<WindowPerformance> {
        self.event_timing
            .get()
            .expect("WindowPerformance environment is bound before event dispatch")
            .clone()
    }
    pub fn ExistingEventTimingSource(&self) -> Option<Rc<WindowPerformance>> {
        self.event_timing.get().cloned()
    }
    pub fn TimeOrigin(&self) -> f64 {
        self.time_origin
    }
    pub fn MonotonicOrigin(&self) -> Instant {
        self.start
    }
    pub fn MonotonicElapsed(&self) -> Duration {
        self.start.elapsed()
    }
    pub fn MonotonicTimeToDOMHighResTimeStamp(&self, time: Instant) -> f64 {
        if let Some(performance) = self.event_timing.get() {
            let origin = performance.GetTimeOriginInternal().ToInternalValue();
            let delta = if let Some(delta) = time.checked_duration_since(self.start) {
                delta.as_micros().min(i64::MAX as u128) as i64
            } else {
                -(self
                    .start
                    .duration_since(time)
                    .as_micros()
                    .min(i64::MAX as u128) as i64)
            };
            return performance.MonotonicTimeToDOMHighResTimeStamp(TimeTicks::FromInternalValue(
                origin.saturating_add(delta),
            ));
        }
        if let Some(delta) = time.checked_duration_since(self.start) {
            delta.as_secs_f64() * 1000.0
        } else {
            -self.start.duration_since(time).as_secs_f64() * 1000.0
        }
    }
    pub fn Now(&self) -> f64 {
        self.MonotonicTimeToDOMHighResTimeStamp(Instant::now())
    }
}

pub fn ConsumeWithoutRealm(effect: WindowPerformanceEffect) {
    match effect {
        WindowPerformanceEffect::InputDelay {
            creation_time,
            processing_start,
            ..
        } => {
            browser_tracing::instant(
                "event_timing",
                "InputDelay",
                &[(
                    "delay_us",
                    processing_start
                        .ToInternalValue()
                        .saturating_sub(creation_time.ToInternalValue()) as f64,
                )],
            );
        }
        WindowPerformanceEffect::UserInteraction(metric) => {
            browser_tracing::instant(
                "event_timing",
                "UserInteraction",
                &[
                    (
                        "interaction_id",
                        metric.interaction_id.web_exposed_id as f64,
                    ),
                    (
                        "latency_us",
                        metric
                            .end_time
                            .ToInternalValue()
                            .saturating_sub(metric.creation_time.ToInternalValue())
                            as f64,
                    ),
                    ("frame_index", metric.frame_index as f64),
                ],
            );
        }
        WindowPerformanceEffect::ArtificialPointerupOrClick => {
            browser_tracing::instant("event_timing", "ArtificialPointerupOrClick", &[]);
        }
        WindowPerformanceEffect::EventTimingReady { .. } => {}
    }
}

/// Route this Window's WindowPerformance effects: every effect except a ready
/// PerformanceEventTiming entry is traced (`ConsumeWithoutRealm`); a ready
/// entry is projected to its script record and handed to `deliver`, which
/// queues the bound Event Timing callback on the Window task source.
pub fn BindEventTimingEffects(timing: &WindowPerformanceTiming, deliver: Rc<dyn Fn(HostValue)>) {
    let Some(performance) = timing.ExistingEventTimingSource() else {
        return;
    };
    let source = Rc::downgrade(&performance);
    let origin = timing.MonotonicOrigin();
    let frame = browser_tracing::timeline::frame().id;
    performance.BindEffectSink(Rc::new(move |effect| {
        let WindowPerformanceEffect::EventTimingReady { entry, .. } = effect else {
            ConsumeWithoutRealm(effect);
            return;
        };
        let Some(performance) = source.upgrade() else {
            return;
        };
        let info = *entry.reporting_info.borrow();
        // window_performance.cc:1341-1350. The entry is ready only once its
        // interaction id and presentation (or real fallback) are known.
        if browser_tracing::enabled() {
            use browser_tracing::timeline as tl;
            let ticks = performance.GetTimeOriginInternal().ToInternalValue();
            let instant = |t: TimeTicks| {
                let delta = t.ToInternalValue().checked_sub(ticks)?;
                let d = Duration::from_micros(delta.unsigned_abs());
                if delta < 0 { origin.checked_sub(d) } else { origin.checked_add(d) }
            };
            if let (Some(start), Some(end)) = (instant(entry.GetStartTime()), instant(entry.GetEndTime())) {
                tl::async_interval("EventTiming", start, end, &|| {
                    let stamp = |time| performance.MonotonicTimeToDOMHighResTimeStamp(time);
                    let id = entry.GetInteractionIdInfo().expect("ready entry has an interaction id");
                    let node = entry.Target().and_then(|target| target.ToNode().map(|node| node.Id()));
                    tl::json!({"data":{
                        "frame":frame.to_string(), "type":entry.name, "cancelable":entry.cancelable,
                        "duration":end.saturating_duration_since(start).as_secs_f64()*1000.0,
                        "timeStamp":stamp(info.creation_time),"nodeId":node.unwrap_or(0),
                        "processingStart":stamp(info.processing_start_time),"processingEnd":stamp(info.processing_end_time),
                        "enqueuedToMainThreadTime":stamp(info.enqueued_to_main_thread_time),
                        "commitFinishTime":stamp(info.commit_finish_time),
                        "interactionId":id.web_exposed_id,"interactionOffset":id.non_web_exposed_id
                    }})
                });
            }
        }
        let stamp = |time| HostValue::Number(performance.MonotonicTimeToDOMHighResTimeStamp(time));
        let record = HostValue::Record(vec![
            ("name".into(), HostValue::String(entry.name.clone())),
            ("entryType".into(), HostValue::String("event".into())),
            ("startTime".into(), stamp(info.creation_time)),
            (
                "duration".into(),
                HostValue::Number(entry.DurationMilliseconds()),
            ),
            ("processingStart".into(), stamp(info.processing_start_time)),
            ("processingEnd".into(), stamp(info.processing_end_time)),
            ("cancelable".into(), HostValue::Boolean(entry.cancelable)),
            (
                "interactionId".into(),
                HostValue::Number(
                    entry
                        .GetInteractionIdInfo()
                        .map_or(0, |id| id.web_exposed_id) as f64,
                ),
            ),
            (
                "target".into(),
                entry
                    .Target()
                    .filter(|target| target.IsConnected())
                    .and_then(|target| target.ToNode().map(|node| node.Id()))
                    .map_or(HostValue::Null(JavaScriptNull), |id| {
                        HostValue::Object(HostObjectRef { id })
                    }),
            ),
        ]);
        deliver(record);
    }));
}
