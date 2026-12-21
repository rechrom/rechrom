// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/display_lock/content_visibility_auto_state_change_event.cc:12-39
// Rust embedding of the base Event replaces inheritance.

use std::ops::{Deref, DerefMut};

use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

pub struct ContentVisibilityAutoStateChangeEvent {
    event: Event,
    skipped_: bool,
}

impl ContentVisibilityAutoStateChangeEvent {
    // Source: content_visibility_auto_state_change_event.cc:18-21
    pub fn WithInitializer(
        event_type: &str,
        init: &EventInit,
        skipped: bool,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            skipped_: skipped,
        }
    }
    // Source: content_visibility_auto_state_change_event.cc:23-26: the
    // event DisplayLockContext fires (Bubbles::kYes, Cancelable::kYes).
    pub fn new(event_type: &str, skipped: bool, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::new(
                event_type,
                Bubbles::kYes,
                Cancelable::kYes,
                ComposedMode::kScoped,
                clock.Now(),
            ),
            skipped_: skipped,
        }
    }
    // Source: content_visibility_auto_state_change_event.cc:28-30
    pub fn skipped(&self) -> bool {
        self.skipped_
    }
}

impl Deref for ContentVisibilityAutoStateChangeEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for ContentVisibilityAutoStateChangeEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}

impl EventInterface for ContentVisibilityAutoStateChangeEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: content_visibility_auto_state_change_event.cc:32-35
    fn InterfaceName(&self) -> &str {
        "ContentVisibilityAutoStateChangeEvent"
    }
}
