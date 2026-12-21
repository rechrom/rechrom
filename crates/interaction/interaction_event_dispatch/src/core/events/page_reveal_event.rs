// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/view_transition/page_reveal_event.cc:16-45
// Source: third_party/blink/renderer/core/view_transition/page_swap_event.cc:23-98
// Rust embedding of the base Event replaces inheritance. The events'
// DOMViewTransition (dom_view_transition_) and NavigationActivation
// (activation_) are script wrappers the bindings keep with the Event wrapper
// (webapi_events `BoundEvents::ObjectMember`): no ViewTransition exists in
// this engine and NavigationActivation is the fetch area's.

use std::ops::{Deref, DerefMut};

use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

/// PageRevealEvent (page_reveal_event.h).
pub struct PageRevealEvent {
    event: Event,
}

impl PageRevealEvent {
    // Source: page_reveal_event.cc:16-18: the `pagereveal` event
    // (Bubbles::kNo, Cancelable::kNo).
    pub fn new(clock: &dyn EventClock) -> Self {
        Self {
            event: Event::new(
                "pagereveal",
                Bubbles::kNo,
                Cancelable::kNo,
                ComposedMode::kScoped,
                clock.Now(),
            ),
        }
    }
    // Source: page_reveal_event.cc:20-25
    pub fn WithInitializer(event_type: &str, init: &EventInit, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
        }
    }
}

impl Deref for PageRevealEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for PageRevealEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}

impl EventInterface for PageRevealEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: page_reveal_event.cc:29-31
    fn InterfaceName(&self) -> &str {
        "PageRevealEvent"
    }
}

/// PageSwapEvent (page_swap_event.h).
pub struct PageSwapEvent {
    event: Event,
}

impl PageSwapEvent {
    // Source: page_swap_event.cc:73-78
    pub fn WithInitializer(event_type: &str, init: &EventInit, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
        }
    }
}

impl Deref for PageSwapEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for PageSwapEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}

impl EventInterface for PageSwapEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: page_swap_event.cc:82-84
    fn InterfaceName(&self) -> &str {
        "PageSwapEvent"
    }
}
