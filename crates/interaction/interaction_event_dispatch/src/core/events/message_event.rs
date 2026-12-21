//! Chromium core/events/message_event.{h,cc} (message_event.cc:93-138,
//! 140-162, 243-269, 329-445) for the same-realm MessageEvents Rechrom
//! has: script-constructed events (MessageEventInit) and the `message`
//! events a MessagePort dispatches with a SerializedScriptValue.
//!
//! `data` keeps Blink's two representations: a script value
//! (kDataTypeScriptValue, returned as is) or a serialized value
//! (kDataTypeSerializedScriptValue), deserialized in the reading world and
//! cached per world there (the binding's [CachedAttribute=IsDataDirty]).
//! `source` and `ports` are the wrappers the init dictionary or the
//! dispatcher supplied, retained as traced script values. The origin is
//! the potentially invalid origin serialization (originForBindings): the
//! empty string when none was given (MessagePort messages).
use crate::{
    bindings::script_invocation::{ScriptInvocation, ScriptNativeObject, SerializedScriptValue, Value},
    core::dom::events::event::{Bubbles, Cancelable, ComposedMode, Event, EventClock, EventInit, EventInterface},
};
use std::{cell::RefCell, rc::Rc};

/// MessageEvent::DataType for the representations Rechrom creates.
pub enum MessageEventData {
    /// kDataTypeScriptValue: `None` is the empty value (read back as null).
    ScriptValue(Option<Value>),
    /// kDataTypeSerializedScriptValue.
    Serialized(Rc<dyn SerializedScriptValue>),
}

pub struct MessageEvent {
    event: Event,
    data: MessageEventData,
    /// The deserialized data per world (ScriptState identity).
    deserialized: RefCell<Vec<(u64, Value)>>,
    /// potentially_invalid_origin_serialization_ (None: no origin).
    origin: Option<String>,
    last_event_id: String,
    source: Option<Value>,
    ports: Vec<Value>,
    user_activation: Option<Value>,
}

impl MessageEvent {
    /// message_event.cc:93-125 MessageEvent(type, initializer). `data` is
    /// the init's data unless null or undefined (Blink keeps it empty then).
    #[allow(clippy::too_many_arguments)]
    pub fn WithInitializer(
        event_type: impl Into<String>,
        init: &EventInit,
        data: Option<Value>,
        origin: String,
        last_event_id: String,
        source: Option<Value>,
        ports: Vec<Value>,
        user_activation: Option<Value>,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            data: MessageEventData::ScriptValue(data),
            deserialized: RefCell::new(Vec::new()),
            origin: Some(origin),
            last_event_id,
            source,
            ports,
            user_activation,
        }
    }
    /// message_event.cc:140-162 MessageEvent(data, origin, ...): the
    /// `message` event a MessagePort dispatches (Bubbles::kNo,
    /// Cancelable::kNo), without an origin (MessagePort::Accept).
    pub fn CreateSerialized(
        data: Rc<dyn SerializedScriptValue>,
        ports: Vec<Value>,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::new(
                "message",
                Bubbles::kNo,
                Cancelable::kNo,
                ComposedMode::kScoped,
                clock.Now(),
            ),
            data: MessageEventData::Serialized(data),
            deserialized: RefCell::new(Vec::new()),
            origin: None,
            last_event_id: String::new(),
            source: None,
            ports,
            user_activation: None,
        }
    }
    /// message_event.cc:140-162 MessageEvent(data, origin, last_event_id,
    /// source, ports, ...) as LocalDOMWindow::SchedulePostMessage creates it
    /// (local_dom_window.cc:1306-1314): a Window's posted message, with the
    /// source Window's origin serialization, an empty lastEventId and the
    /// source Window's script value (Bubbles::kNo, Cancelable::kNo).
    pub fn CreatePosted(
        data: Rc<dyn SerializedScriptValue>,
        origin: String,
        source: Option<Value>,
        ports: Vec<Value>,
        clock: &dyn EventClock,
    ) -> Self {
        let mut event = Self::CreateSerialized(data, ports, clock);
        event.origin = Some(origin);
        event.source = source;
        event
    }
    /// message_event.cc:243-269 initMessageEvent (script-value data): a
    /// no-op while the event is being dispatched.
    #[allow(clippy::too_many_arguments)]
    pub fn initMessageEvent(
        &mut self,
        event_type: impl Into<String>,
        bubbles: bool,
        cancelable: bool,
        data: Value,
        origin: String,
        last_event_id: String,
        source: Option<Value>,
        ports: Vec<Value>,
    ) {
        if self.event.IsBeingDispatched() {
            return;
        }
        self.event.initEvent(event_type, bubbles, cancelable);
        self.data = MessageEventData::ScriptValue(Some(data));
        self.deserialized.borrow_mut().clear();
        self.origin = Some(origin);
        self.last_event_id = last_event_id;
        self.source = source;
        self.ports = ports;
    }
    /// message_event.cc:329-407 MessageEvent::data.
    pub fn Data(&self, invocation: &dyn ScriptInvocation) -> Result<Value, Value> {
        match &self.data {
            MessageEventData::ScriptValue(None) => Ok(invocation.Null()),
            MessageEventData::ScriptValue(Some(value)) => Ok(value.clone()),
            MessageEventData::Serialized(serialized) => {
                let world = invocation.WorldIdentity();
                if let Some((_, value)) =
                    self.deserialized.borrow().iter().find(|(w, _)| *w == world)
                {
                    return Ok(value.clone());
                }
                // SerializedScriptValue::DeserializeOptions options;
                // options.message_ports = ports_.
                let value = invocation.DeserializeWithMessagePorts(serialized, &self.ports)?;
                self.deserialized.borrow_mut().push((world, value.clone()));
                Ok(value)
            }
        }
    }
    /// message_event.cc:409-432 originForBindings (no SecurityOrigin is
    /// parsed: the serialization is returned as given).
    pub fn originForBindings(&self) -> &str {
        self.origin.as_deref().unwrap_or("")
    }
    pub fn lastEventId(&self) -> &str {
        &self.last_event_id
    }
    pub fn source(&self) -> Option<Value> {
        self.source.clone()
    }
    /// message_event.cc:438-445 ports(): a copy of the array.
    pub fn ports(&self) -> Vec<Value> {
        self.ports.clone()
    }
    pub fn userActivation(&self) -> Option<Value> {
        self.user_activation.clone()
    }
}

impl EventInterface for MessageEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // message_event.cc:434-436
    fn InterfaceName(&self) -> &str {
        "MessageEvent"
    }
}

// message_event.cc:474-483 MessageEvent::Trace.
impl ScriptNativeObject for RefCell<MessageEvent> {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "MessageEvent"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        // The wrapper store numbers trace slots in visiting order and the
        // event is re-traced for each listener, so the fields fixed at
        // construction come first and the per-world deserialized cache,
        // which grows while listeners read `data`, comes last: a value never
        // moves to another slot (moving would overwrite the strong edge of
        // the value that held the slot, e.g. `source`).
        let event = self.borrow();
        if let MessageEventData::ScriptValue(Some(data)) = &event.data {
            visit(data.clone());
        }
        event.source.iter().chain(event.ports.iter()).chain(event.user_activation.iter()).for_each(|value| visit(value.clone()));
        for (_, value) in event.deserialized.borrow().iter() {
            visit(value.clone());
        }
    }
}
