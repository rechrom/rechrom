//! Chromium core/events/progress_event.{h,cc} (progress_event.h:37-73,
//! progress_event.cc:32-55). XMLHttpRequest and its upload dispatch the
//! trusted form (XMLHttpRequestProgressEventThrottle); script constructs
//! the ProgressEventInit form.
use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

/// ProgressEventInit (progress_event_init.idl) after its EventInit part.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProgressEventInit {
    pub length_computable: bool,
    pub loaded: f64,
    pub total: f64,
}

pub struct ProgressEvent {
    event: Event,
    length_computable: bool,
    loaded: f64,
    total: f64,
}

impl ProgressEvent {
    /// progress_event.cc:35-40 ProgressEvent(type, initializer).
    pub fn WithInitializer(
        event_type: impl Into<String>,
        init: &EventInit,
        progress: ProgressEventInit,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            length_computable: progress.length_computable,
            loaded: progress.loaded,
            total: progress.total,
        }
    }
    /// progress_event.cc:42-49 ProgressEvent(type, length_computable,
    /// loaded, total): Bubbles::kNo, Cancelable::kNo.
    pub fn Create(
        event_type: impl Into<String>,
        length_computable: bool,
        loaded: f64,
        total: f64,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::new(
                event_type,
                Bubbles::kNo,
                Cancelable::kNo,
                ComposedMode::kScoped,
                clock.Now(),
            ),
            length_computable,
            loaded,
            total,
        }
    }
    pub fn lengthComputable(&self) -> bool {
        self.length_computable
    }
    pub fn loaded(&self) -> f64 {
        self.loaded
    }
    pub fn total(&self) -> f64 {
        self.total
    }
}

impl EventInterface for ProgressEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // progress_event.cc:51-53
    fn InterfaceName(&self) -> &str {
        "ProgressEvent"
    }
}
