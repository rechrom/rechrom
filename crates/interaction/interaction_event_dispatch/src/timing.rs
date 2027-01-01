//! Blink event_timing.cc. The dispatcher owns the duration of a UI event.
//! The Window decides which events to measure and how to report them.

use crate::core::dom::events::event::EventRef;
use crate::performance_event_timing::PerformanceEventTiming;
use interaction_input::base::time::time::TimeTicks;
use std::rc::Rc;

// Chromium performance_timeline_entry_id_generator.h.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PerformanceTimelineEntryIdInfo {
    pub web_exposed_id: u64,
    pub non_web_exposed_id: u64,
}
impl PerformanceTimelineEntryIdInfo {
    pub const NONE: Self = Self {
        web_exposed_id: 0,
        non_web_exposed_id: 0,
    };
    pub const MIN_ID: u64 = 100;
    pub const MAX_ID: u64 = (1 << 53) - 1;
    pub const MAX_ID_FOR_RESET: u64 = 10000;
    pub const ID_INCREMENT: u64 = 7;
}

// Kept: Blink WindowPerformance entry points, implemented in interaction_event_timing.
pub trait IEventTimingEngine: 'static {
    fn BeginUIEventTiming(&self, event: &EventRef) -> Option<Rc<PerformanceEventTiming>>;
    fn EndUIEventTiming(&self, entry: &Rc<PerformanceEventTiming>, event: &EventRef);
    fn SetCurrentInteractionEventQueuedTimestamp(&self, time: TimeTicks);
    fn ResetAutoscroll(&self);
}

/// Listener reentry can replace the Window. Finish on the instance that
/// started this exact entry, even when the original frame has detached.
pub(crate) struct UIEventTiming {
    engine: Rc<dyn IEventTimingEngine>,
    entry: Rc<PerformanceEventTiming>,
    event: EventRef,
}

impl UIEventTiming {
    pub(crate) fn new(engine: Rc<dyn IEventTimingEngine>, event: &EventRef) -> Option<Self> {
        let entry = engine.BeginUIEventTiming(event)?;
        Some(Self {
            engine,
            entry,
            event: event.clone(),
        })
    }
}

impl Drop for UIEventTiming {
    fn drop(&mut self) {
        self.engine.EndUIEventTiming(&self.entry, &self.event);
    }
}
