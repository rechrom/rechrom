// Copyright 2019 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/submit_event.h:1-40
// Source: third_party/blink/renderer/core/html/forms/submit_event.cc:1-36
// Source: third_party/blink/renderer/core/html/forms/submit_event_init.idl:1-9

use crate::core::dom::events::event::{Event, EventClock, EventInit, EventInterface, EventTargetRef};

// Source: submit_event_init.idl:6-9.
#[derive(Clone, Default)]
pub struct SubmitEventInit {
    pub event_init: EventInit,
    pub submitter: Option<EventTargetRef>,
}

// Source: submit_event.h:15-36. The submitter is the retained HTMLElement
// EventTarget (Blink `Member<HTMLElement> submitter_`).
pub struct SubmitEvent {
    event: Event,
    submitter_: Option<EventTargetRef>,
}
impl SubmitEvent {
    // Source: submit_event.cc:12-22.
    pub fn Create(event_type: &str, init: &SubmitEventInit, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, &init.event_init, clock),
            submitter_: init.submitter.clone(),
        }
    }
    // Source: submit_event.h:26.
    pub fn submitter(&self) -> Option<EventTargetRef> {
        self.submitter_.clone()
    }
}
impl EventInterface for SubmitEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: submit_event.cc:30-32.
    fn InterfaceName(&self) -> &str {
        "SubmitEvent"
    }
    fn Submitter(&self) -> Option<EventTargetRef> {
        self.submitter_.clone()
    }
}
