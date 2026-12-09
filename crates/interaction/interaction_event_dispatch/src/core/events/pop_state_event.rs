//! Chromium pop_state_event.cc:69-104; pop_state_event.h:70-91.
//! The serialized value remains attached to the canonical native event. The
//! binding caches `state` in its own world, as the IDL CachedAttribute requires.
//! History's Window binding supplies StateHelper when the serialization is
//! still current; retained events otherwise deserialize their original state.
use crate::{
    bindings::script_invocation::{ScriptInvocation, SerializedScriptValue, Value},
    core::dom::events::event::{Event, EventClock, EventInterface},
};
use navigation_history::UserNavigationInvolvement;
use std::rc::Rc;

pub struct PopStateEvent {
    event: Event,
    /// pop_state_event.h `state_` (WorldSafeV8Reference): the
    /// PopStateEventInit state of a script-constructed event (null when
    /// absent), returned as is by state().
    state: Option<Value>,
    /// The binding's [CachedAttribute=IsStateDirty] value of `state`
    /// (pop_state_event.idl): IsStateDirty() is always false
    /// (pop_state_event.h), so the first read stays the wrapper's value.
    cached_state: Option<Value>,
    serialized_state: Option<Rc<dyn SerializedScriptValue>>,
    has_ua_visual_transition: bool,
    involvement: UserNavigationInvolvement,
}
impl PopStateEvent {
    /// pop_state_event.cc:62-73 PopStateEvent(script_state, type,
    /// initializer). `state` is the init's state, already defaulted to
    /// null by the caller when absent (Blink sets v8::Null).
    pub fn WithInitializer(
        event_type: impl Into<std::string::String>,
        init: &crate::core::dom::events::event::EventInit,
        state: Value,
        has_ua_visual_transition: bool,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            state: Some(state),
            cached_state: None,
            serialized_state: None,
            has_ua_visual_transition,
            involvement: UserNavigationInvolvement::None,
        }
    }
    /// The retained script state of a script-constructed event
    /// (pop_state_event.cc:89-90: returned before any serialized state).
    pub fn ScriptState(&self) -> Option<Value> {
        self.state.clone()
    }
    pub fn Create(
        state: Option<Rc<dyn SerializedScriptValue>>,
        has_ua_visual_transition: bool,
        involvement: UserNavigationInvolvement,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithType("popstate", clock),
            state: None,
            cached_state: None,
            serialized_state: state,
            has_ua_visual_transition,
            involvement,
        }
    }
    /// pop_state_event.cc:85-106 without the History branch (the binding
    /// checks History::IsSameAsCurrentState first, after the script state).
    pub fn State(&self, invocation: &dyn ScriptInvocation) -> Result<Value, Value> {
        if let Some(state) = self.state.clone() {
            return Ok(state);
        }
        self.serialized_state.as_ref().map_or_else(
            || Ok(invocation.Null()),
            |state| invocation.Deserialize(state),
        )
    }
    /// The wrapper's cached `state` ([CachedAttribute=IsStateDirty]).
    pub fn CachedState(&self) -> Option<Value> {
        self.cached_state.clone()
    }
    /// Caches the first `state` read; IsStateDirty() never invalidates it.
    pub fn SetCachedState(&mut self, state: Value) {
        self.cached_state = Some(state);
    }
    pub fn SerializedState(&self) -> Option<Rc<dyn SerializedScriptValue>> {
        self.serialized_state.clone()
    }
    pub fn hasUAVisualTransition(&self) -> bool {
        self.has_ua_visual_transition
    }
    pub fn IsUserInitiated(&self) -> bool {
        self.involvement != UserNavigationInvolvement::None
    }
}
impl EventInterface for PopStateEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    fn InterfaceName(&self) -> &str {
        "PopStateEvent"
    }
}

// pop_state_event.cc:108-112 PopStateEvent::Trace traces `state_`.
impl crate::bindings::script_invocation::ScriptNativeObject for std::cell::RefCell<PopStateEvent> {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "PopStateEvent"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        let (state, cached) = {
            let event = self.borrow();
            (event.state.clone(), event.cached_state.clone())
        };
        if let Some(state) = state {
            visit(state);
        }
        if let Some(cached) = cached {
            visit(cached);
        }
    }
}
