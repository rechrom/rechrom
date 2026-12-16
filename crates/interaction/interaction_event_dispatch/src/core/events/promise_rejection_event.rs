//! Chromium core/events/promise_rejection_event.{h,cc}: the Event of
//! `unhandledrejection` / `rejectionhandled`, retaining the rejected
//! promise and its reason in the world that created them.
use crate::{
    bindings::script_invocation::{ScriptInvocation, ScriptNativeObject, Value},
    core::dom::events::event::{Event, EventClock, EventInit, EventInterface},
};

pub struct PromiseRejectionEvent {
    event: Event,
    /// promise_rejection_event.h `world_`.
    world: i32,
    /// `promise_` (TraceWrapperV8Reference<v8::Promise>).
    promise: Value,
    /// `reason_`: empty unless the initializer has a reason.
    reason: Option<Value>,
}

impl PromiseRejectionEvent {
    /// promise_rejection_event.cc:14-25 PromiseRejectionEvent(script_state,
    /// type, initializer): the creating world, the init's promise and, when
    /// the init has one, its reason.
    pub fn WithInitializer(
        event_type: impl Into<std::string::String>,
        init: &EventInit,
        promise: Value,
        reason: Option<Value>,
        world: i32,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            world,
            promise,
            reason,
        }
    }

    /// promise_rejection_event.cc:29-36: null in another world.
    pub fn promise(&self, invocation: &dyn ScriptInvocation) -> Value {
        if self.world == invocation.WorldId() {
            self.promise.clone()
        } else {
            invocation.Null()
        }
    }

    /// promise_rejection_event.cc:38-47: undefined without a reason or in
    /// another world.
    pub fn reason(&self, invocation: &dyn ScriptInvocation) -> Value {
        match &self.reason {
            Some(reason) if self.world == invocation.WorldId() => reason.clone(),
            _ => invocation.Undefined(),
        }
    }
}

impl EventInterface for PromiseRejectionEvent {
    // promise_rejection_event.cc:53-57.
    fn CanBeDispatchedInWorld(&self, world_id: i32) -> bool {
        self.world == world_id
    }
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    // promise_rejection_event.cc:49-51.
    fn InterfaceName(&self) -> &str {
        "PromiseRejectionEvent"
    }
}

// promise_rejection_event.cc:59-64 Trace traces `promise_` and `reason_`.
impl ScriptNativeObject for std::cell::RefCell<PromiseRejectionEvent> {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "PromiseRejectionEvent"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        let (promise, reason) = {
            let event = self.borrow();
            (event.promise.clone(), event.reason.clone())
        };
        visit(promise);
        if let Some(reason) = reason {
            visit(reason);
        }
    }
}
