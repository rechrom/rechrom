//! PopStateEvent, ErrorEvent and NavigationCurrentEntryChangeEvent behind
//! their generated `*Impl` traits (idl/pop_state_event.idl,
//! error_event.idl, navigation_current_entry_change_event.idl and their
//! `*Init` dictionaries).
//!
//! Chromium core/events/pop_state_event.cc, error_event.cc and
//! core/navigation_api/navigation_current_entry_change_event.cc. These
//! Event subclasses retain script values (`state_`, `error_` with its
//! world) or Navigation API natives (`from_`), so they bind here, in the
//! Window's navigation script invocation (Blink's [CallWith=ScriptState]),
//! next to History and the Navigation API, instead of in the events area.
//! The facade routes them (`bindings::DispatchNavigationEvent`).
//!
//! Receivers are Event wrappers of the Window's store
//! (`NativeEventWrappers::BoundEvent`): trusted events the Page dispatched
//! and script-constructed ones alike. A script-constructed PopStateEvent
//! or ErrorEvent is also stored as its native object (`StoreAt`) so the
//! store traces its retained script value.

use super::NavigationState;
use crate::idl::{
    self, ErrorEventImpl, NavigationCurrentEntryChangeEventImpl, PopStateEventImpl,
    PromiseRejectionEventImpl,
};
use crate::script_value::{host, value};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::events::{
    ErrorEvent, Event as NativeEvent, EventInit as NativeEventInit, EventRef, PopStateEvent,
    PromiseRejectionEvent,
};
use interaction::navigation::{
    History, NavigationCurrentEntryChangeEvent, NavigationHistoryEntryOwner, NavigationType,
};
use interaction::script::{ScriptInvocation, ScriptNativeObject, ScriptSourceLocation, Value};
use javascript::javascript_runtime::{HostObjectRef, HostObjectTraceChange as C, HostValue};
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult, ScriptException};

/// The generated Event subclasses this module binds.
pub fn IsNavigationEvent(interface: &str) -> bool {
    matches!(
        interface,
        "PopStateEvent"
            | "ErrorEvent"
            | "PromiseRejectionEvent"
            | "NavigationCurrentEntryChangeEvent"
    )
}

/// Whether Event wrapper `receiver` is a `interface` (the translated
/// Event's InterfaceName, as Blink's DowncastTraits compare it).
pub fn NavigationEventImplements(
    store: &dyn FetchBindingsHost,
    interface: &str,
    receiver: u64,
) -> bool {
    IsNavigationEvent(interface)
        && store
            .BoundEvent(receiver)
            .is_some_and(|event| event.borrow().InterfaceName() == interface)
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

fn Type(navigation_type: NavigationType) -> idl::NavigationType {
    match navigation_type {
        NavigationType::Push => idl::NavigationType::Push,
        NavigationType::Replace => idl::NavigationType::Replace,
        NavigationType::Reload => idl::NavigationType::Reload,
        NavigationType::Traverse => idl::NavigationType::Traverse,
    }
}

fn NativeType(navigation_type: idl::NavigationType) -> NavigationType {
    match navigation_type {
        idl::NavigationType::Push => NavigationType::Push,
        idl::NavigationType::Replace => NavigationType::Replace,
        idl::NavigationType::Reload => NavigationType::Reload,
        idl::NavigationType::Traverse => NavigationType::Traverse,
    }
}

/// The receiver of one generated navigation-event member: Event wrapper
/// `receiver` of the Window's store (0 for a constructor), the current
/// script invocation and the Window's History (PopStateEvent.state reads
/// History::StateHelper while the serialized state is current).
pub struct NavigationEventBinding<'a> {
    pub state: &'a NavigationState,
    pub store: &'a dyn FetchBindingsHost,
    pub invocation: &'a dyn ScriptInvocation,
    pub history: Option<&'a Rc<History>>,
    pub receiver: u64,
}

impl NavigationEventBinding<'_> {
    /// The receiver's translated Event as `T` (the generated receiver
    /// check selected the interface, so a miss is an illegal invocation).
    fn Typed<T: interaction::events::EventInterface + 'static>(
        &self,
    ) -> IDLResult<Rc<RefCell<T>>> {
        self.store
            .BoundEvent(self.receiver)
            .and_then(|event| event.Typed::<T>())
            .ok_or_else(Illegal)
    }
    fn Thrown(&self, error: Value) -> IDLException {
        IDLException::Script(ScriptException {
            thrown: Some(host(&error)),
            exception: None,
        })
    }
    fn Clock(&self) -> IDLResult<Rc<dyn interaction::events::EventClock>> {
        self.store.Clock().ok_or_else(Illegal)
    }
    /// Binds a script-constructed event, stores `native` (when it retains
    /// script values) and returns its wrapper.
    fn BindConstructed(
        &self,
        event: &EventRef,
        native: Option<Rc<dyn ScriptNativeObject>>,
    ) -> HostObjectRef {
        let id = self.store.BindConstructedEvent(event);
        if let Some(native) = native {
            self.store.StoreAt(id, native.clone());
            self.store.Trace(native);
        }
        HostObjectRef { id }
    }
}

fn EventInit(bubbles: bool, cancelable: bool, composed: bool) -> NativeEventInit {
    NativeEventInit {
        bubbles,
        cancelable,
        composed,
    }
}

// cpp: third_party/blink/renderer/core/events/pop_state_event.cc
impl PopStateEventImpl for NavigationEventBinding<'_> {
    /// pop_state_event.cc:85-106 PopStateEvent::state: the script state,
    /// then History's current state while the serialization is current,
    /// then the deserialized state (null without one). [CachedAttribute=
    /// IsStateDirty] is the binding's per-world cache, which the facade's
    /// wrapper keeps (`state` is not dirty-tracked natively yet).
    fn state(&self) -> IDLResult<HostValue> {
        let typed = self.Typed::<PopStateEvent>()?;
        let state = {
            let event = typed.borrow();
            if let Some(state) = event.ScriptState() {
                return Ok(host(&state));
            }
            // [CachedAttribute=IsStateDirty]: PopStateEvent::IsStateDirty()
            // is always false (pop_state_event.h), so the wrapper keeps the
            // value its first read returned, even after History's state
            // moved on (replaceState).
            if let Some(state) = event.CachedState() {
                return Ok(host(&state));
            }
            let current = self
                .history
                .cloned()
                .filter(|history| history.IsSameAsCurrentState(&event.SerializedState()));
            if let Some(history) = current {
                let state = history
                    .StateHelper(self.invocation)
                    .map_err(|error| self.Thrown(error))?;
                self.store.Trace(history);
                state
            } else {
                event
                    .State(self.invocation)
                    .map_err(|error| self.Thrown(error))?
            }
        };
        typed.borrow_mut().SetCachedState(state.clone());
        // The cached value lives on the event's wrapper (the binding's
        // private property): a trusted event's wrapper takes its native
        // PopStateEvent, as a script-constructed one already holds it.
        if self.store.ScriptObject(self.receiver).is_none() {
            self.store.StoreAt(self.receiver, typed.clone());
        }
        self.store.Trace(typed);
        Ok(host(&state))
    }
    fn hasUAVisualTransition(&self) -> IDLResult<bool> {
        let typed = self.Typed::<PopStateEvent>()?;
        let event = typed.borrow();
        Ok(event.hasUAVisualTransition())
    }
    /// pop_state_event.cc:62-73: the init's state (null when absent, the
    /// dictionary default) is retained as is.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::PopStateEventInit,
    ) -> IDLResult<HostObjectRef> {
        let clock = self.Clock()?;
        let event = PopStateEvent::WithInitializer(
            kind.ToText(),
            &EventInit(init.bubbles, init.cancelable, init.composed),
            value(init.state),
            init.hasUAVisualTransition,
            clock.as_ref(),
        );
        let typed = Rc::new(RefCell::new(event));
        let native = EventRef::FromShared(typed.clone());
        Ok(self.BindConstructed(&native, Some(typed)))
    }
}

// cpp: third_party/blink/renderer/core/events/error_event.cc
impl ErrorEventImpl for NavigationEventBinding<'_> {
    fn message(&self) -> IDLResult<DOMString> {
        let typed = self.Typed::<ErrorEvent>()?;
        let event = typed.borrow();
        let message = event.message();
        let units: Vec<u16> = (0..message.length()).map(|n| message.CodeUnitAt(n)).collect();
        Ok(DOMString::FromUnits(&units))
    }
    fn filename(&self) -> IDLResult<DOMString> {
        let typed = self.Typed::<ErrorEvent>()?;
        let event = typed.borrow();
        Ok(DOMString::Text(event.filename().into()))
    }
    fn lineno(&self) -> IDLResult<u32> {
        let typed = self.Typed::<ErrorEvent>()?;
        let event = typed.borrow();
        Ok(event.lineno())
    }
    fn colno(&self) -> IDLResult<u32> {
        let typed = self.Typed::<ErrorEvent>()?;
        let event = typed.borrow();
        Ok(event.colno())
    }
    /// error_event.cc:113-124: null in another world or without a value.
    fn error(&self) -> IDLResult<HostValue> {
        let typed = self.Typed::<ErrorEvent>()?;
        let event = typed.borrow();
        Ok(host(&event.Error(self.invocation)))
    }
    /// error_event.cc:59-81: an absent `error` member retains undefined; a
    /// present null / undefined one retains nothing (read back as null).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::ErrorEventInit,
    ) -> IDLResult<HostObjectRef> {
        let clock = self.Clock()?;
        let error = match init.error {
            None => Some(self.invocation.Undefined()),
            Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => None,
            Some(error) => Some(value(error)),
        };
        let event = ErrorEvent::WithInitializer(
            kind.ToText(),
            &EventInit(init.bubbles, init.cancelable, init.composed),
            init.message.ToText().into(),
            ScriptSourceLocation {
                url: init.filename.ToText(),
                line: init.lineno,
                column: init.colno,
            },
            error,
            self.invocation.WorldId(),
            clock.as_ref(),
        );
        let typed = Rc::new(RefCell::new(event));
        let native = EventRef::FromShared(typed.clone());
        Ok(self.BindConstructed(&native, Some(typed)))
    }
}

// cpp: third_party/blink/renderer/core/events/promise_rejection_event.cc
impl PromiseRejectionEventImpl for NavigationEventBinding<'_> {
    /// promise_rejection_event.cc:29-36.
    fn promise(&self) -> IDLResult<HostValue> {
        let typed = self.Typed::<PromiseRejectionEvent>()?;
        let event = typed.borrow();
        Ok(host(&event.promise(self.invocation)))
    }
    /// promise_rejection_event.cc:38-47.
    fn reason(&self) -> IDLResult<HostValue> {
        let typed = self.Typed::<PromiseRejectionEvent>()?;
        let event = typed.borrow();
        Ok(host(&event.reason(self.invocation)))
    }
    /// promise_rejection_event.cc:14-25: the required promise, the reason
    /// when the init has one, and the constructing world.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::PromiseRejectionEventInit,
    ) -> IDLResult<HostObjectRef> {
        let clock = self.Clock()?;
        let event = PromiseRejectionEvent::WithInitializer(
            kind.ToText(),
            &EventInit(init.bubbles, init.cancelable, init.composed),
            value(init.promise),
            init.reason.map(value),
            self.invocation.WorldId(),
            clock.as_ref(),
        );
        let typed = Rc::new(RefCell::new(event));
        let native = EventRef::FromShared(typed.clone());
        Ok(self.BindConstructed(&native, Some(typed)))
    }
}

// cpp: third_party/blink/renderer/core/navigation_api/
//      navigation_current_entry_change_event.cc
impl NavigationCurrentEntryChangeEventImpl for NavigationEventBinding<'_> {
    fn navigationType(&self) -> IDLResult<Option<idl::NavigationType>> {
        let typed = self.Typed::<NavigationCurrentEntryChangeEvent>()?;
        let event = typed.borrow();
        Ok(event.navigation_type.map(Type))
    }
    fn from(&self) -> IDLResult<HostObjectRef> {
        let from = {
            let typed = self.Typed::<NavigationCurrentEntryChangeEvent>()?;
            let event = typed.borrow();
            event.from.clone().ok_or_else(Illegal)?
        };
        let object: Rc<dyn ScriptNativeObject> = from;
        let id = self.store.EnsureObject(object.clone());
        self.store.Trace(object);
        Ok(HostObjectRef { id })
    }
    /// navigation_current_entry_change_event.cc:15-23: `from` is the
    /// required NavigationHistoryEntry, navigationType the nullable type.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::NavigationCurrentEntryChangeEventInit,
    ) -> IDLResult<HostObjectRef> {
        let from = NativeFromValue::<NavigationHistoryEntryOwner>(
            self.store,
            &HostValue::Object(init.from),
        )
        .ok_or_else(|| {
            IDLException::TypeError(
                "Failed to read the 'from' property from 'NavigationCurrentEntryChangeEventInit': Failed to convert value to 'NavigationHistoryEntry'."
                    .into(),
            )
        })?;
        let clock = self.Clock()?;
        let native = EventRef::new(NavigationCurrentEntryChangeEvent {
            event: NativeEvent::CreateWithInitializer(
                kind.ToText(),
                &EventInit(init.bubbles, init.cancelable, init.composed),
                clock.as_ref(),
            ),
            from: Some(from.clone()),
            navigation_type: init.navigationType.map(NativeType),
        });
        let object = self.BindConstructed(&native, None);
        // NavigationCurrentEntryChangeEvent::Trace traces `from_`.
        let from_id = self.store.EnsureObject(from.clone());
        self.store.Trace(from);
        self.store.PublishChange(C::Reference {
            owner: object.id,
            slot: 0,
            target: Some(from_id),
        });
        Ok(object)
    }
}

impl NavigationState {
    /// The Window's Navigation owner, for a restore callback's receiver.
    pub(super) fn NavigationOwner(
        &self,
    ) -> Option<Rc<interaction::navigation::NavigationApi>> {
        self.navigation.borrow().clone()
    }
}
