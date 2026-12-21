// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/modules/websockets/close_event.h:45-79
// Source: third_party/blink/renderer/modules/websockets/close_event.cc:9-18
// Rust embedding of the base Event replaces inheritance. Only the interface
// exists here (no WebSocket fires it yet).

use std::ops::{Deref, DerefMut};

use crate::core::dom::events::event::{Event, EventClock, EventInit, EventInterface};

// Source: close_event.h:45-79
pub struct CloseEvent {
    event: Event,
    was_clean_: bool,
    code_: u16,
    reason_: String,
}

impl CloseEvent {
    // Source: close_event.h:49-56 CloseEvent(bool was_clean, int code,
    // const String& reason): the `close` event DOMWebSocket dispatches
    // (Event(event_type_names::kClose, Bubbles::kNo, Cancelable::kNo)).
    pub fn Create(was_clean: bool, code: u16, reason: String, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::CreateWithType("close", clock),
            was_clean_: was_clean,
            code_: code,
            reason_: reason,
        }
    }
    // Source: close_event.cc:9-18 CloseEvent(type, CloseEventInit): absent
    // members keep false / 0 / the empty string.
    pub fn WithInitializer(
        event_type: &str,
        init: &EventInit,
        was_clean: Option<bool>,
        code: Option<u16>,
        reason: Option<String>,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            was_clean_: was_clean.unwrap_or(false),
            code_: code.unwrap_or(0),
            reason_: reason.unwrap_or_default(),
        }
    }
    // Source: close_event.h:64-66
    pub fn wasClean(&self) -> bool {
        self.was_clean_
    }
    pub fn code(&self) -> u16 {
        self.code_
    }
    pub fn reason(&self) -> &str {
        &self.reason_
    }
}

impl Deref for CloseEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for CloseEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}

impl EventInterface for CloseEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: close_event.h:69-71
    fn InterfaceName(&self) -> &str {
        "CloseEvent"
    }
}
