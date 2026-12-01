//! Chromium core/events/animation_playback_event.{h,cc} (pinned
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the `finish` / `cancel` /
//! `remove` event of an Animation. CSSNumberish is trimmed to `double`
//! (Rechrom has no CSS Typed OM; document timelines only produce times in
//! milliseconds).
use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

pub struct AnimationPlaybackEvent {
    event: Event,
    current_time: Option<f64>,
    timeline_time: Option<f64>,
}

impl AnimationPlaybackEvent {
    /// animation_playback_event.cc:14-19: Bubbles::kNo, Cancelable::kNo.
    pub fn Create(
        event_type: impl Into<String>,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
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
            current_time,
            timeline_time,
        }
    }
    /// animation_playback_event.cc:21-26 (an absent member is null).
    pub fn WithInitializer(
        event_type: impl Into<String>,
        init: &EventInit,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            current_time,
            timeline_time,
        }
    }
    pub fn currentTime(&self) -> Option<f64> {
        self.current_time
    }
    pub fn timelineTime(&self) -> Option<f64> {
        self.timeline_time
    }
}

impl EventInterface for AnimationPlaybackEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    fn InterfaceName(&self) -> &str {
        "AnimationPlaybackEvent"
    }
}
