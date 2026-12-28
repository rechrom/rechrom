//! A realm's Events in dispatch: the Event wrapper table of one host-object
//! namespace, EventTarget::FireEventListeners' script invocation and
//! EventTarget::dispatchEventForBindings (moved from the facade's
//! `dom_bindings/services.rs`).
//!
//! The listener selection and its order are the translated
//! `interaction::events` EventTarget's (event_target.cc
//! FireEventListeners, through `FireEventListenersWithInvoker`); this
//! module binds the dispatched Event to its wrapper, invokes each selected
//! JSBasedEventListener (`event_listener_invocation`) with every host and
//! document borrow released, and records the wrapper's dispatch view. The
//! realm (the facade) answers the `RealmEventHost` port: its listener
//! targets, its bootstrap helpers, its native EventTargets and the Page's
//! synthetic dispatch door.
use std::cell::RefCell;
use std::rc::Rc;

use interaction::events::{
    EventListenerInvocation, EventListenerRef, EventListenerResult, EventPhase, EventRef,
    EventTarget, ExecutionContext, PassiveMode, ScopedEventListenerInvoker,
};
use javascript::javascript_runtime::{
    HostContinuation, HostMethodRef, HostObjectId, HostObjectRef, HostResult, HostValue,
    JavaScriptException, JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNull,
};
use webapi_bindings::host_result::{type_error, unhandled, value};

use crate::bound_events::{BoundEvent, BoundEvents, ToV8Identity, SyntheticDispatch};
use crate::event_listener_invocation;
use crate::event_listeners::Listener;
use crate::script_event::ScriptEventHost;

/// Dispatches a script-dispatched Blink Event at its target (the embedder's
/// Node::DispatchEvent for EventTarget::dispatchEventForBindings).
pub type SyntheticEventHandler = Rc<dyn Fn(EventRef, HostObjectId, &mut dyn JavaScriptHostRuntime)>;

/// One realm's Event wrappers: the wrapper table (`BoundEvents`), the
/// script-dispatched Event in flight, the bootstrap's event-state helper
/// and the wrapper id allocation.
pub struct RealmEvents {
    synthetic: Rc<RefCell<Option<SyntheticDispatch>>>,
    // The final helper is looked up after listeners, and listeners may replace
    // it through `__idlRegister`. Share this slot with the detached continuation.
    pub event_state: Rc<RefCell<Option<JavaScriptFunction>>>,
    pub events: Rc<RefCell<BoundEvents>>,
    next_event_object_id: HostObjectId,
}

impl Default for RealmEvents {
    fn default() -> Self {
        Self {
            synthetic: Rc::new(RefCell::new(None)),
            event_state: Rc::new(RefCell::new(None)),
            events: Default::default(),
            next_event_object_id: 1 << 63,
        }
    }
}

impl RealmEvents {
    pub fn ActiveSyntheticDispatch(&self) -> Option<(HostValue, HostObjectId)> {
        self.synthetic
            .borrow()
            .as_ref()
            .map(|dispatch| (dispatch.handle.clone(), dispatch.target))
    }
    /// `ActiveSyntheticDispatch`, read when a binding call enters its
    /// ScriptState after the realm's bindings borrow is released (the
    /// script-dispatched Event's dispatch through the frame's Interaction).
    pub fn SyntheticDispatchSource(&self) -> Rc<dyn Fn() -> Option<(HostValue, HostObjectId)>> {
        let state = self.synthetic.clone();
        Rc::new(move || {
            state
                .borrow()
                .as_ref()
                .map(|dispatch| (dispatch.handle.clone(), dispatch.target))
        })
    }
    fn AllocateId(&mut self) -> HostObjectId {
        let id = self.next_event_object_id;
        self.next_event_object_id += 1;
        id
    }
    pub fn BindInputEvent(&mut self, event: EventRef) -> HostObjectId {
        let id = self.AllocateId();
        self.events.borrow_mut().BindConstructedNative(&event, || id)
    }
    /// The wrapper type of Event wrapper `id` (the WrapperTypeInfo
    /// DEFINE_WRAPPERTYPEINFO gives each Event class). It is the Event's
    /// InterfaceName except for a PointerEvent: pointer_event.h:19 defines
    /// its own wrapper type but inherits MouseEvent::InterfaceName.
    pub fn EventInterfaceName(&self, id: HostObjectId) -> Option<String> {
        self.events.borrow().Record(id).map(|event| {
            let native = event.native.borrow();
            if native.IsPointerEvent() {
                "PointerEvent".to_owned()
            } else {
                native.InterfaceName().to_owned()
            }
        })
    }
    pub fn MemoryCounts(&self) -> (usize, usize) {
        self.events.borrow().Counts()
    }
    pub fn IsEvent(&self, id: HostObjectId) -> bool {
        self.events.borrow().Record(id).is_some()
    }
}

/// The realm's port for Event dispatch (implemented by the facade).
pub trait RealmEventHost: ScriptEventHost {
    fn RealmEvents(&self) -> &RealmEvents;
    fn RealmEventsMut(&mut self) -> &mut RealmEvents;
    /// The focused node the dispatching Page reports with the invocation.
    fn SetDispatchFocusedNode(&mut self, id: Option<HostObjectId>);
    /// The realm's listener target of a wrapper id, if it has one.
    fn ExistingListenerTarget(&self, id: HostObjectId) -> Option<Rc<EventTarget>>;
    /// A helper function the bootstrap registered (`__idlRegister`).
    fn BootstrapHelper(&self, name: &str) -> Option<JavaScriptFunction>;
    /// The realm's `window.event` slot.
    fn CurrentEventSlot(&self) -> Rc<RefCell<Option<HostValue>>>;
    /// Whether `receiver` is one of the realm's native EventTargets
    /// (AbortSignal, MessagePort, ... in the Window wrapper store).
    fn IsNativeEventTarget(&self, receiver: HostObjectId) -> bool;
    /// Dispatch at a native EventTarget (the Window store's dispatch).
    #[allow(clippy::too_many_arguments)]
    fn PrepareNativeTargetDispatch(
        &self,
        receiver: HostObjectId,
        kind: String,
        bubbles: bool,
        cancelable: bool,
        composed: bool,
        handle: HostValue,
        native: Option<EventRef>,
        initialized: bool,
        constructed: bool,
    ) -> HostContinuation;
    /// The Page's dispatch of a script Event at a DOM target.
    fn SyntheticDispatcher(&self) -> Option<SyntheticEventHandler>;
    /// Whether the realm's runtime is still alive.
    fn RealmIsValid(&self) -> bool;
}

// cpp: webapi/dom_bindings.cc:1102-1208
// All host/document borrows end before calling JavaScript. The wrapper,
// listener and synthetic-event logic are the same for every entry point.
pub fn DispatchEventListeners<H: RealmEventHost>(
    bindings: &Rc<RefCell<H>>,
    invocation: &EventListenerInvocation<'_>,
    runtime: &RefCell<&mut dyn JavaScriptHostRuntime>,
    report_error: &mut dyn FnMut(&JavaScriptException),
) -> EventListenerResult {
    let (target, event_id) = {
        let mut this = bindings.borrow_mut();
        this.SetDispatchFocusedNode(invocation.focused_node_id);
        let Some(target) = this.ExistingListenerTarget(invocation.current_target_node_id) else {
            return EventListenerResult::default();
        };
        let realm = this.RealmEventsMut();
        // The wrapper's identity is the dispatched Event's own.
        let existing = realm
            .events
            .borrow()
            .BindingForIdentity(invocation.event.Identity());
        let id = existing.unwrap_or_else(|| realm.AllocateId());
        realm.events.borrow_mut().Insert(
            id,
            BoundEvent {
                native: invocation.event.clone(),
                target: invocation.target_node_id,
                current_target: invocation.current_target_node_id,
                phase: invocation.phase,
                dispatching: true,
                passive_listener: false,
                stop_propagation: false,
                stop_immediate_propagation: false,
            },
        );
        (target, id)
    };
    let synthetic = {
        let this = bindings.borrow();
        let state = this.RealmEvents().synthetic.borrow();
        state
            .as_ref()
            .filter(|active| active.identity == invocation.event.Identity())
            .map(|active| active.handle.clone())
    };
    let argument = synthetic
        .clone()
        .unwrap_or(HostValue::Object(HostObjectRef { id: event_id }));
    struct Invoker<'a> {
        invoke: RefCell<&'a mut dyn FnMut(&EventListenerRef, &EventRef)>,
    }
    impl ScopedEventListenerInvoker for Invoker<'_> {
        fn Invoke(&self, listener: &EventListenerRef, _: Option<&dyn ExecutionContext>, event: &EventRef) {
            (self.invoke.borrow_mut())(listener, event);
        }
    }
    let native = invocation.event;
    let mut invoke = |selected: &EventListenerRef, native: &EventRef| {
        let listener = Listener::From(selected.as_ref());
        let mut report = |runtime: &mut dyn JavaScriptHostRuntime, error: &HostValue, site: Option<&JavaScriptException>| {
            if runtime.DispatchException(error, site) {
                return;
            }
            let diagnostic = runtime.ExceptionMessage(error);
            if let Some(site) = site.filter(|s| !s.source_name.is_empty()) {
                report_error(&JavaScriptException {
                    message: String::from_utf16_lossy(&diagnostic.message),
                    ..site.clone()
                });
                return;
            }
            let location = diagnostic.location;
            report_error(&JavaScriptException {
                message: String::from_utf16_lossy(&diagnostic.message),
                source_name: location
                    .as_ref()
                    .map_or_else(String::new, |location| location.source_name.clone()),
                line: location.as_ref().map_or(0, |location| location.line as usize),
                column: location.as_ref().map_or(0, |location| location.column as usize),
                ..Default::default()
            });
        };
        // JSEventHandler::InvokeInternal step 1 (js_event_handler.cc:62-65):
        // getting the current value of a content attribute handler compiles
        // it first; a handler that does not compile is null and not invoked.
        listener.EnsureCompiled(&mut **runtime.borrow_mut(), &mut |host, error| {
            report(host, error, None)
        });
        let Some(callback) = listener.callback.Resolve() else {
            return;
        };
        let passive = !matches!(
            native.borrow().BaseEvent().HandlingPassive(),
            PassiveMode::kNotPassive | PassiveMode::kNotPassiveDefault
        );
        {
            let this = bindings.borrow();
            let mut events = this.RealmEvents().events.borrow_mut();
            let bound = events.RecordMut(event_id).unwrap();
            bound.passive_listener = passive;
        }
        if synthetic.is_some() {
            let update = bindings.borrow().BootstrapHelper("__eventState");
            if let Some(update) = update {
                runtime.borrow_mut().Call(
                    &update,
                    &HostValue::Object(HostObjectRef { id: 0 }),
                    &[
                        argument.clone(),
                        HostValue::Object(HostObjectRef {
                            id: invocation.target_node_id,
                        }),
                        HostValue::Object(HostObjectRef {
                            id: invocation.current_target_node_id,
                        }),
                        HostValue::Number(invocation.phase as u8 as f64),
                        HostValue::Boolean(passive),
                        HostValue::Object(HostObjectRef { id: event_id }),
                    ],
                );
            }
        }
        let handler_wrapper = listener
            .attribute
            .then(|| bindings.borrow().BootstrapHelper("__callEventHandler"))
            .flatten();
        let receiver = HostValue::Object(HostObjectRef {
            id: invocation.current_target_node_id,
        });
        let current_event = bindings.borrow().CurrentEventSlot();
        let event_type = native.borrow().BaseEvent().r#type().to_owned();
        let special_error_event = listener.attribute
            && invocation.current_target_node_id == 0
            && event_type == "error"
            && native.Typed::<interaction::events::ErrorEvent>().is_some();
        event_listener_invocation::Invocation {
            listener,
            callback: &callback,
            runtime,
            receiver,
            argument: argument.clone(),
            handler_wrapper,
            special_error_event,
            before_unload_handler: listener.IsOnBeforeUnloadEventHandler(&event_type),
            current_event,
            report_error: RefCell::new(&mut report),
        }
        .Invoke(native);
    };
    target.FireEventListenersWithInvoker(
        native,
        Some(&Invoker {
            invoke: RefCell::new(&mut invoke),
        }),
    );
    let this = bindings.borrow();
    let mut events = this.RealmEvents().events.borrow_mut();
    let bound = events.RecordMut(event_id).unwrap();
    bound.dispatching = false;
    bound.phase = EventPhase::kNone;
    bound.passive_listener = false;
    let prevent_default = bound.native.borrow().BaseEvent().defaultPrevented();
    EventListenerResult {
        prevent_default,
        stop_propagation: bound.stop_propagation,
        stop_immediate_propagation: bound.stop_immediate_propagation,
    }
}

/// The translated Event a dispatchEvent argument carries: a bound wrapper's
/// or one lent with its native owner from another host namespace.
fn ArgumentEvent<H: RealmEventHost + ?Sized>(host: &H, value: &HostValue) -> Option<EventRef> {
    match value {
        HostValue::Object(object) => host.RealmEvents().events.borrow().NativeEvent(object.id),
        HostValue::Retained(..) => {
            webapi_bindings::native_reference::RetainedNativeOwner::<EventRef>(value)
                .map(|event| event.as_ref().clone())
        }
        _ => None,
    }
}

/// EventTarget.dispatchEvent of the generated bindings
/// (event_target.cc:841 dispatchEventForBindings): the wrapper's
/// translated Event, lent as it crossed (a wrapper id, or a retained
/// native reference of another namespace), goes through the realm's
/// synthetic dispatch, which keeps the uninitialized-Event
/// InvalidStateError and the "being dispatched" check.
pub fn PrepareGeneratedDispatch<H: RealmEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    event: &HostValue,
) -> HostContinuation {
    let Some(native) = ArgumentEvent(host, event) else {
        return Box::new(|_: &mut dyn JavaScriptHostRuntime| {
            type_error(
                "Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.",
            )
        });
    };
    let arguments = {
        let owner = native.borrow();
        let base = owner.BaseEvent();
        [
            HostValue::String(base.r#type().into()),
            HostValue::Boolean(base.bubbles()),
            HostValue::Boolean(base.cancelable()),
            HostValue::Boolean(base.composed()),
            event.clone(),
            HostValue::default(),
            HostValue::Boolean(true),
            HostValue::Boolean(false),
        ]
    };
    PrepareSyntheticDispatch(host, receiver, &arguments)
}

// cpp: webapi/dom_bindings.cc:634-653
pub fn PrepareSyntheticDispatch<H: RealmEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    arguments: &[HostValue],
) -> HostContinuation {
    let invalid = || {
        Box::new(|_: &mut dyn JavaScriptHostRuntime| type_error("Invalid event dispatch"))
            as HostContinuation
    };
    let [HostValue::String(kind), HostValue::Boolean(bubbles), HostValue::Boolean(cancelable), HostValue::Boolean(composed), handle, ..] =
        arguments
    else {
        return invalid();
    };
    // EventTarget::dispatchEventForBindings (event_target.cc): an Event
    // that was never initialized throws InvalidStateError.
    let handle_native = ArgumentEvent(host, handle);
    let uninitialized = handle_native
        .as_ref()
        .is_some_and(|native| !native.borrow().BaseEvent().WasInitialized());
    if uninitialized {
        return Box::new(|_: &mut dyn JavaScriptHostRuntime| {
            webapi_bindings::dom_exception::DOMExceptionRecord(
                "InvalidStateError",
                "The event provided is uninitialized.",
            )
        });
    }
    if host.IsNativeEventTarget(receiver) {
        let native = arguments
            .get(5)
            .filter(|value| !matches!(value, HostValue::Undefined(_) | HostValue::Null(_)))
            .or_else(|| matches!(handle, HostValue::Object(_)).then_some(handle))
            .and_then(|value| ArgumentEvent(host, value));
        return host.PrepareNativeTargetDispatch(
            receiver,
            kind.clone(),
            *bubbles,
            *cancelable,
            *composed,
            handle.clone(),
            native,
            arguments
                .get(6)
                .is_none_or(|value| !matches!(value, HostValue::Boolean(false))),
            arguments
                .get(7)
                .map_or(!matches!(handle, HostValue::Object(_)), |value| {
                    matches!(value, HostValue::Boolean(true))
                }),
        );
    }
    let Some(dispatch) = host.SyntheticDispatcher() else {
        return invalid();
    };
    if !host.RealmIsValid() {
        return invalid();
    }
    // EventTarget::dispatchEventForBindings (event_target.cc): the script's
    // own Event is dispatched, marked untrusted. A bound wrapper that is
    // still being dispatched throws InvalidStateError.
    if let HostValue::Object(object) = handle {
        if let Some(bound) = host.RealmEvents().events.borrow().Record(object.id) {
            if bound.dispatching {
                return invalid();
            }
            let native = bound.native.clone();
            return Box::new(move |runtime| {
                {
                    let mut owner = native.borrow_mut();
                    let base = owner.BaseEventMut();
                    base.SetTrusted(false);
                    base.SetStopPropagation(false);
                    base.SetStopImmediatePropagation(false);
                }
                dispatch(native.clone(), receiver, runtime);
                let canceled = native.borrow().BaseEvent().defaultPrevented();
                value(HostValue::Boolean(!canceled))
            });
        }
    }
    // A handle that is not a bound wrapper: its retained native Event, or
    // (for a JavaScript object with no native Event) a plain Event of the
    // script-given type and flags. Listeners receive the script handle.
    let native = handle_native.unwrap_or_else(|| {
        use interaction::events::{
            Bubbles, Cancelable, ComposedMode, Event as NativeEvent,
        };
        let timestamp = host
            .EventClock()
            .expect("DOM bindings retain their embedding event clock")
            .Now();
        EventRef::new(NativeEvent::new(
            kind.clone(),
            if *bubbles { Bubbles::kYes } else { Bubbles::kNo },
            if *cancelable { Cancelable::kYes } else { Cancelable::kNo },
            if *composed { ComposedMode::kComposed } else { ComposedMode::kScoped },
            timestamp,
        ))
    });
    let realm = host.RealmEvents();
    let state = realm.synthetic.clone();
    let handle = handle.clone();
    let event_state = realm.event_state.clone();
    Box::new(move |runtime| {
        native.borrow_mut().BaseEventMut().SetTrusted(false);
        let previous = state.borrow_mut().replace(SyntheticDispatch {
            identity: native.Identity(),
            handle: handle.clone(),
            target: receiver,
        });
        dispatch(native.clone(), receiver, runtime);
        let update = event_state.borrow().clone();
        if let Some(update) = update {
            let final_target = native
                .borrow()
                .BaseEvent()
                .target()
                .as_ref()
                .and_then(ToV8Identity);
            runtime.Call(
                &update,
                &HostValue::Object(HostObjectRef { id: 0 }),
                &[
                    handle,
                    final_target.map_or(HostValue::Null(JavaScriptNull), |id| {
                        HostValue::Object(HostObjectRef { id })
                    }),
                    HostValue::Null(JavaScriptNull),
                    HostValue::Number(0.0),
                    HostValue::Boolean(false),
                ],
            );
        }
        *state.borrow_mut() = previous;
        let canceled = native.borrow().BaseEvent().defaultPrevented();
        value(HostValue::Boolean(!canceled))
    })
}

// cpp: webapi/dom_bindings.cc:319-351
/// A bound Event wrapper's member read: the translated Event's attributes
/// (`script_event::NativeEventMember`), then the binding's dispatch view.
/// `None` when `receiver` is no bound Event.
pub fn GetBoundEvent<H: RealmEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    member: &str,
) -> Option<HostResult> {
    let events = host.RealmEvents().events.borrow();
    let bound = events.Record(receiver)?;
    // Event, UIEvent, MouseEvent, KeyboardEvent, WheelEvent, InputEvent
    // and CompositionEvent attributes read the translated Event.
    if let Some(result) = crate::script_event::NativeEventMember(host, receiver, &bound.native, member) {
        return Some(result);
    }
    // Every bound Event has its translated owner (BindNative); members
    // not answered from it above are the binding's own dispatch state.
    let result = match member {
        "preventDefault" | "stopPropagation" | "stopImmediatePropagation" => {
            HostValue::Method(HostMethodRef {
                receiver,
                name: member.into(),
            })
        }
        "target" => bound
            .Target()
            .map_or(HostValue::Null(JavaScriptNull), |id| HostValue::Object(HostObjectRef { id })),
        "currentTarget" => {
            if bound.dispatching {
                HostValue::Object(HostObjectRef {
                    id: bound.current_target,
                })
            } else {
                HostValue::Null(JavaScriptNull)
            }
        }
        "eventPhase" => HostValue::Number(bound.phase as u8 as f64),
        _ => return Some(unhandled()),
    };
    Some(value(result))
}

// cpp: webapi/dom_bindings.cc:685-699
/// Event.preventDefault / stopPropagation / stopImmediatePropagation on a
/// bound Event wrapper. `None` when `receiver` is no bound Event.
pub fn CallBoundEvent<H: RealmEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    member: &str,
) -> Option<HostResult> {
    let mut events = host.RealmEvents().events.borrow_mut();
    let bound = events.RecordMut(receiver)?;
    // Event::preventDefault itself honours cancelable and the passive
    // listener mode.
    match member {
        "preventDefault" => {}
        "stopPropagation" => bound.stop_propagation = true,
        "stopImmediatePropagation" => {
            bound.stop_propagation = true;
            bound.stop_immediate_propagation = true;
        }
        _ => return Some(type_error("unknown Event method")),
    }
    // Event methods update the source owner synchronously, before the
    // author callback can reenter dispatch or default actions.
    let mut owner = bound.native.borrow_mut();
    let event = owner.BaseEventMut();
    match member {
        "preventDefault" => event.preventDefault(),
        "stopPropagation" => event.stopPropagation(),
        "stopImmediatePropagation" => event.stopImmediatePropagation(),
        _ => unreachable!(),
    }
    Some(HostResult::default())
}
