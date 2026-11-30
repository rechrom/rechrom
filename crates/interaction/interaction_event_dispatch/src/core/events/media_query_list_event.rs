//! Chromium core/css/media_query_list_event.h:17-80. Blink's trusted
//! event keeps its MediaQueryList (`media_query_list_`) and reads media()
//! / matches() through it. The MediaQueryList is a WebAPI window-area
//! object this engine cannot name, so the dispatcher passes the list's
//! media text and its matches value at dispatch (MediaQueryList::
//! MediaFeaturesChanged updated `matches_` right before queueing the
//! event, media_query_list.cc:118-127, and nothing re-evaluates it before
//! the listeners run). A script-constructed event keeps its
//! MediaQueryListEventInit values (`media_` / `matches_`).
use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

pub struct MediaQueryListEvent {
    event: Event,
    media: String,
    matches: bool,
}

impl MediaQueryListEvent {
    /// media_query_list_event.h:24-27 MediaQueryListEvent(list): a
    /// `change` event, Bubbles::kNo, Cancelable::kNo.
    pub fn Create(media: String, matches: bool, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::new(
                "change",
                Bubbles::kNo,
                Cancelable::kNo,
                ComposedMode::kScoped,
                clock.Now(),
            ),
            media,
            matches,
        }
    }
    /// media_query_list_event.h:29-39: absent members keep "" / false.
    pub fn WithInitializer(
        event_type: impl Into<String>,
        init: &EventInit,
        media: Option<String>,
        matches: Option<bool>,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            media: media.unwrap_or_default(),
            matches: matches.unwrap_or(false),
        }
    }
    pub fn media(&self) -> &str {
        &self.media
    }
    pub fn matches(&self) -> bool {
        self.matches
    }
}

impl EventInterface for MediaQueryListEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    fn InterfaceName(&self) -> &str {
        "MediaQueryListEvent"
    }
}
