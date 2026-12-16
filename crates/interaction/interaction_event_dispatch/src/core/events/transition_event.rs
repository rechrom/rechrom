//! Chromium core/events/transition_event.{h,cc} (pinned
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the transitionrun /
//! transitionstart / transitionend / transitioncancel event of a CSS
//! transition. `animation` (RuntimeEnabled=AnimationEventAnimation) and
//! `pseudoTarget` (RuntimeEnabled=EventPseudoTargetProperty) are not carried.
use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

pub struct TransitionEvent {
    event: Event,
    property_name: String,
    /// AnimationTimeDelta elapsed_time_, in seconds.
    elapsed_time: f64,
    pseudo_element: String,
}

impl TransitionEvent {
    /// transition_event.cc:36-45: Bubbles::kYes, Cancelable::kYes.
    pub fn Create(
        event_type: impl Into<String>,
        property_name: String,
        elapsed_time: f64,
        pseudo_element: String,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::new(
                event_type,
                Bubbles::kYes,
                Cancelable::kYes,
                ComposedMode::kScoped,
                clock.Now(),
            ),
            property_name,
            elapsed_time,
            pseudo_element,
        }
    }
    /// transition_event.cc:47-54 TransitionEvent(type, initializer).
    pub fn WithInitializer(
        event_type: impl Into<String>,
        init: &EventInit,
        property_name: String,
        elapsed_time: f64,
        pseudo_element: String,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            property_name,
            elapsed_time,
            pseudo_element,
        }
    }
    pub fn propertyName(&self) -> &str {
        &self.property_name
    }
    /// transition_event.cc:62-64: elapsed_time_.InSecondsF().
    pub fn elapsedTime(&self) -> f64 {
        self.elapsed_time
    }
    pub fn pseudoElement(&self) -> &str {
        &self.pseudo_element
    }
}

impl EventInterface for TransitionEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    /// transition_event.cc:74-76.
    fn InterfaceName(&self) -> &str {
        "TransitionEvent"
    }
}
