// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/modules/storage/storage_event.h
// Source: third_party/blink/renderer/modules/storage/storage_event.cc:34-107
// Rust embedding of the base Event replaces inheritance and GC tracing. The
// event's StorageArea (storage_area_) is a script wrapper the bindings keep
// with the Event wrapper (webapi_events `BoundEvents::ObjectMember`), since
// the Storage owners are the Window area's; the native Event keeps the
// string members.

use std::ops::{Deref, DerefMut};

use crate::core::dom::events::event::{
    Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface,
};

// Source: storage_event.h (key_, old_value_, new_value_, url_; a null
// String is None).
pub struct StorageEvent {
    event: Event,
    key_: Option<String>,
    old_value_: Option<String>,
    new_value_: Option<String>,
    url_: String,
}

impl StorageEvent {
    // Source: storage_event.cc:34-38: an uninitialized Event
    // (Document::createEvent("StorageEvent")).
    pub fn Create(clock: &dyn EventClock) -> Self {
        Self {
            event: Event::Uninitialized(clock.Now()),
            key_: None,
            old_value_: None,
            new_value_: None,
            url_: String::new(),
        }
    }

    // Source: storage_event.cc:42-68: the event a Storage change fires
    // (Bubbles::kNo, Cancelable::kNo).
    pub fn new(
        event_type: &str,
        key: Option<String>,
        old_value: Option<String>,
        new_value: Option<String>,
        url: String,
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
            key_: key,
            old_value_: old_value,
            new_value_: new_value,
            url_: url,
        }
    }

    // Source: storage_event.cc:70-83 StorageEvent(type, StorageEventInit).
    pub fn WithInitializer(
        event_type: &str,
        init: &EventInit,
        key: Option<String>,
        old_value: Option<String>,
        new_value: Option<String>,
        url: String,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            key_: key,
            old_value_: old_value,
            new_value_: new_value,
            url_: url,
        }
    }

    // Source: storage_event.cc:85-103 initStorageEvent. Returns whether the
    // event was (re)initialized; the caller replaces the storage area only
    // then.
    #[allow(clippy::too_many_arguments)]
    pub fn initStorageEvent(
        &mut self,
        event_type: &str,
        bubbles: bool,
        cancelable: bool,
        key: Option<String>,
        old_value: Option<String>,
        new_value: Option<String>,
        url: String,
    ) -> bool {
        if self.event.IsBeingDispatched() {
            return false;
        }
        self.event.initEvent(event_type, bubbles, cancelable);
        self.key_ = key;
        self.old_value_ = old_value;
        self.new_value_ = new_value;
        self.url_ = url;
        true
    }

    // Source: storage_event.h key() / oldValue() / newValue() / url().
    pub fn key(&self) -> Option<&str> {
        self.key_.as_deref()
    }
    pub fn oldValue(&self) -> Option<&str> {
        self.old_value_.as_deref()
    }
    pub fn newValue(&self) -> Option<&str> {
        self.new_value_.as_deref()
    }
    pub fn url(&self) -> &str {
        &self.url_
    }
}

impl Deref for StorageEvent {
    type Target = Event;
    fn deref(&self) -> &Event {
        &self.event
    }
}
impl DerefMut for StorageEvent {
    fn deref_mut(&mut self) -> &mut Event {
        &mut self.event
    }
}

impl EventInterface for StorageEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // Source: storage_event.cc:105-107
    fn InterfaceName(&self) -> &str {
        "StorageEvent"
    }
}
