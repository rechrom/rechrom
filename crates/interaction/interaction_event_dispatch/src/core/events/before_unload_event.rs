// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/events/before_unload_event.h:34-67
// Source: third_party/blink/renderer/core/events/before_unload_event.cc:28-38
// Rust embedding of the base Event replaces inheritance and GC tracing.

use std::ops::{Deref, DerefMut};

use crate::core::dom::events::event::{Event, EventClock, EventInterface};

// Source: before_unload_event.h:34-67
pub struct BeforeUnloadEvent {
    event: Event,
    return_value_: String,
}

impl BeforeUnloadEvent {
    // Source: before_unload_event.h:38-42; before_unload_event.cc:28: an
    // uninitialized Event (Document::createEvent("BeforeUnloadEvent")).
    pub fn Create(clock: &dyn EventClock) -> Self {
        Self {
            event: Event::Uninitialized(clock.Now()),
            return_value_: String::new(),
        }
    }
    // Source: before_unload_event.h:47-50
    pub fn setReturnValue(&mut self, return_value: String) {
        self.return_value_ = return_value;
    }
    pub fn returnValue(&self) -> &str {
        &self.return_value_
    }
}

impl Deref for BeforeUnloadEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for BeforeUnloadEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}

impl EventInterface for BeforeUnloadEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: before_unload_event.h:52-54
    fn InterfaceName(&self) -> &str {
        "BeforeUnloadEvent"
    }
    // Source: before_unload_event.cc:32-34
    fn IsBeforeUnloadEvent(&self) -> bool {
        true
    }
    // Source: before_unload_event.h:59-61
    fn ShouldDispatchEvenWhenExecutionContextIsPaused(&self) -> bool {
        true
    }
}
