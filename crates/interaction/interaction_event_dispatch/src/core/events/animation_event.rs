//! Chromium core/events/animation_event.{h,cc} (pinned
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the animationstart /
//! animationiteration / animationend / animationcancel event of a CSS
//! animation. `animation` (RuntimeEnabled=AnimationEventAnimation) and
//! `pseudoTarget` (RuntimeEnabled=EventPseudoTargetProperty) are not carried.
use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

pub struct AnimationEvent {
    event: Event,
    animation_name: String,
    /// AnimationTimeDelta elapsed_time_, in seconds.
    elapsed_time: f64,
    pseudo_element: String,
}

impl AnimationEvent {
    /// animation_event.cc:46-55: Bubbles::kYes, Cancelable::kYes.
    pub fn Create(
        event_type: impl Into<String>,
        animation_name: String,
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
            animation_name,
            elapsed_time,
            pseudo_element,
        }
    }
    /// animation_event.cc:36-44 AnimationEvent(type, initializer).
    pub fn WithInitializer(
        event_type: impl Into<String>,
        init: &EventInit,
        animation_name: String,
        elapsed_time: f64,
        pseudo_element: String,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            animation_name,
            elapsed_time,
            pseudo_element,
        }
    }
    pub fn animationName(&self) -> &str {
        &self.animation_name
    }
    /// animation_event.cc:63-65: elapsed_time_.InSecondsF().
    pub fn elapsedTime(&self) -> f64 {
        self.elapsed_time
    }
    pub fn pseudoElement(&self) -> &str {
        &self.pseudo_element
    }
}

impl EventInterface for AnimationEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    /// animation_event.cc:75-77.
    fn InterfaceName(&self) -> &str {
        "AnimationEvent"
    }
}
