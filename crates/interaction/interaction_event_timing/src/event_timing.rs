//! Chromium event_timing.h:30-103, .cc:29-167.
use super::{
    performance_event_timing::PerformanceEventTiming,
    performance_timeline_entry_id_generator::PerformanceTimelineEntryIdInfo,
    window_performance::WindowPerformance,
};
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::timing::IEventTimingEngine;
use interaction_input::base::time::time::TimeTicks;
use std::rc::Rc;

/// Stack scope retains its original WindowPerformance even if dispatch removes
/// the frame or installs another Document/Window.
pub struct EventTiming {
    performance: Rc<WindowPerformance>,
    event: EventRef,
    entry: Rc<PerformanceEventTiming>,
}
impl EventTiming {
    pub fn new(performance: Rc<WindowPerformance>, event: EventRef) -> Option<Self> {
        let entry = performance.BeginEventTiming(&event)?;
        // event_timing.cc: SoftNavigationHeuristics::MaybeCreateTaskScopeForEvent.
        // The soft-navigation heuristics are not connected (no heuristics owner
        // exists), so no task scope is created.
        Some(Self {
            performance,
            event,
            entry,
        })
    }
    pub fn GetInteractionIdInfo(&self) -> Option<PerformanceTimelineEntryIdInfo> {
        self.entry.GetInteractionIdInfo()
    }
    pub fn GetEntry(&self) -> Rc<PerformanceEventTiming> {
        self.entry.clone()
    }
}
impl Drop for EventTiming {
    fn drop(&mut self) {
        self.performance
            .EventTimingProcessingEnd(&self.entry, &self.event);
    }
}
pub struct NavigationEventTiming {
    timing: Option<EventTiming>,
}
impl NavigationEventTiming {
    /// Source EventTiming.cc:113-115: an executing context without a frame
    /// has no performance entry, even for a user-initiated navigation event.
    pub fn ForAbsentFrame() -> Self {
        Self { timing: None }
    }

    /// The caller projects actual NavigateEvent/PopStateEvent/HashChangeEvent
    /// userInitiated from its canonical subclass; trust is intentionally not a
    /// gate here (event_timing.cc:64-87, before dispatch marks it trusted).
    pub fn new(performance: Rc<WindowPerformance>, event: EventRef, user_initiated: bool) -> Self {
        Self {
            timing: if user_initiated {
                EventTiming::new(performance, event)
            } else {
                None
            },
        }
    }
    pub fn GetInteractionIdInfo(&self) -> Option<PerformanceTimelineEntryIdInfo> {
        self.timing.as_ref()?.GetInteractionIdInfo()
    }
}

impl WindowPerformance {
    fn BeginEventTiming(&self, event: &EventRef) -> Option<Rc<PerformanceEventTiming>> {
        let e = self.Environment();
        if !e.HasFrame()
            || e.IsContextDestroyed()
            || e.IsContextPaused()
            || self.GetCurrentEventTimingEvent() == Some(event.Identity())
        {
            return None;
        }
        Some(self.EventTimingProcessingStart(event))
    }
}

impl IEventTimingEngine for WindowPerformance {
    fn BeginUIEventTiming(&self, event: &EventRef) -> Option<Rc<PerformanceEventTiming>> {
        let measured = {
            let e = event.borrow();
            let name = e.BaseEvent().r#type();
            name == "compositionend"
                || (e.BaseEvent().IsFullyTrusted()
                    && !matches!(
                        name,
                        "mousemove"
                            | "pointermove"
                            | "touchmove"
                            | "pointerrawupdate"
                            | "wheel"
                            | "drag"
                    )
                    && (e.IsMouseEvent()
                        || e.IsPointerEvent()
                        || e.IsTouchEvent()
                        || e.IsKeyboardEvent()
                        || e.IsWheelEvent()
                        || e.IsInputEvent()
                        || e.IsCompositionEvent()
                        || e.IsDragEvent()))
        };
        if !measured {
            return None;
        }
        self.BeginEventTiming(event)
    }

    fn EndUIEventTiming(&self, entry: &Rc<PerformanceEventTiming>, event: &EventRef) {
        self.EventTimingProcessingEnd(entry, event);
    }

    fn SetCurrentInteractionEventQueuedTimestamp(&self, time: TimeTicks) {
        self.ResponsivenessMetrics()
            .borrow_mut()
            .SetCurrentInteractionEventQueuedTimestamp(time);
    }

    fn ResetAutoscroll(&self) {
        self.ResetAutoscroll();
    }
}
