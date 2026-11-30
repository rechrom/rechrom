//! Native Navigation API and History Web IDL projection
//! (core/navigation_api/navigation_api.cc, navigate_event.cc,
//! navigation_history_entry.cc, navigation_transition.cc,
//! navigation_activation.cc, navigation_destination.cc;
//! core/frame/history.cc). Algorithms and retained event state stay in
//! `interaction`; every operation borrows the facade's current script
//! invocation, which borrows the executing VM.
use crate::script_value::{host, value};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::default::core::frame::history::History;
use interaction::default::core::navigation_api::{
    navigate_event::{NavigateEventOwner, NavigationController, NavigationHandler},
    navigation_api::{NavigationApi, NavigationRestoreCallback, NavigationType},
};
use interaction::dispatch::bindings::script_invocation::{
    ScriptInvocation, ScriptNativeObject, ScriptPromise, Value,
};
use interaction::dispatch::core::dom::events::event::{EventRef, EventTimeStampContext};
use javascript::javascript_runtime::{
    HostObjectRef, HostObjectTraceChange as C, HostResult, HostValue, JavaScriptNull,
    JavaScriptUndefined,
};
use std::{
    any::Any,
    cell::RefCell,
    rc::{Rc, Weak},
};

mod binding;
pub use binding::NavigationBinding;
mod events;
pub use events::{IsNavigationEvent, NavigationEventBinding, NavigationEventImplements};

struct Handler {
    callback: Value,
    task_state: RefCell<Option<Rc<dyn Any>>>,
}
impl NavigationHandler for Handler {
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.callback.clone());
    }
    fn SetTaskState(&self, state: Option<Rc<dyn Any>>) {
        *self.task_state.borrow_mut() = state;
    }
    fn Invoke(
        &self,
        i: &dyn ScriptInvocation,
        event: &Rc<NavigateEventOwner>,
        controller: Option<Rc<NavigationController>>,
    ) -> Option<ScriptPromise> {
        let state = self.task_state.borrow().clone().and_then(|state| {
            state
                .downcast::<foundation::task_attribution::TaskAttributionInfo>()
                .ok()
        });
        let _task_scope = i.TaskAttributionTracker().and_then(|tracker| {
            tracker.SetCurrentTaskStateIfTopLevel(
                state,
                i.IsInContext(),
                foundation::task_attribution::TaskScopeType::Callback,
            )
        });
        let receiver = i.NativeObjectValue(event.clone());
        let args = controller
            .map(|c| vec![i.NativeObjectValue(c)])
            .unwrap_or_default();
        match i
            .Call(&self.callback, &receiver, &args)
            .and_then(|v| i.PromiseResolve(v))
        {
            Ok(promise) => Some(promise),
            Err(error) => {
                i.ReportException(&error);
                None
            }
        }
    }
}
struct Restore {
    callback: Value,
    navigation: Weak<NavigationApi>,
}
impl NavigationRestoreCallback for Restore {
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.callback.clone());
    }
    fn Invoke(&self, i: &dyn ScriptInvocation, api: &NavigationApi) {
        let receiver = self
            .navigation
            .upgrade()
            .map(|api| i.NativeObjectValue(api))
            .unwrap_or_else(|| i.Undefined());
        if let Err(error) = i.Call(&self.callback, &receiver, &[]) {
            i.ReportException(&error);
        }
        let _ = api;
    }
}
fn kind(v: NavigationType) -> HostValue {
    HostValue::String(
        match v {
            NavigationType::Push => "push",
            NavigationType::Replace => "replace",
            NavigationType::Reload => "reload",
            NavigationType::Traverse => "traverse",
        }
        .into(),
    )
}
/// The Window's Navigation owner
/// (LocalDOMWindow::navigation()) and the
/// time-stamp context of the events they dispatch.
#[derive(Default)]
pub struct NavigationState {
    navigation: RefCell<Option<Rc<NavigationApi>>>,
    time_stamp: RefCell<Option<Rc<dyn EventTimeStampContext>>>,
}
impl NavigationState {
    pub fn BindTimeStampContext(&self, context: Rc<dyn EventTimeStampContext>) {
        *self.time_stamp.borrow_mut() = Some(context);
    }
    /// The Window's Event::timeStamp context (its WindowPerformance), as
    /// bound by the Page; also read by the generated Event bindings.
    pub fn TimeStampContext(&self) -> Option<Rc<dyn EventTimeStampContext>> {
        self.time_stamp.borrow().clone()
    }
    /// Assemble the native Window owner before exposing its Web IDL getter.
    pub fn InstallNavigationApi(&self, store: &dyn FetchBindingsHost, api: Rc<NavigationApi>) {
        let id = store.EnsureObject(api.clone());
        let old = self.navigation.borrow_mut().replace(api.clone());
        assert!(old.is_none(), "one Navigation owner per Window");
        store.PublishChange(C::Root {
            id,
            reason: 9,
            rooted: true,
        });
        store.Trace(api);
    }
    /// ExecutionContext teardown releases the Navigation root.
    pub fn ContextDestroyed(&self, store: &dyn FetchBindingsHost) {
        if let Some(navigation) = self.navigation.borrow_mut().take() {
            if let Some(id) = store.WrapperId(navigation.ScriptIdentity()) {
                store.PublishChange(C::Root {
                    id,
                    reason: 9,
                    rooted: false,
                });
            }
        }
    }
    /// Run one `__navigation*` host operation in the facade's current
    /// script invocation `i`; `history` is the Window's History
    /// (`webapi_window::history::HistoryOwner`), read by PopStateEvent.state.
    pub fn Invoke(
        &self,
        store: &dyn FetchBindingsHost,
        i: &dyn ScriptInvocation,
        receiver: u64,
        member: &str,
        args: &[HostValue],
        history: Option<&Rc<History>>,
    ) -> HostResult {
        // Identity policy preserves state/info/callback identity. Project only
        // Web IDL's already-converted primitive metadata after borrowing the VM.
        let mut args = args
            .iter()
            .map(|arg| {
                let v = value(arg.clone());
                if i.IsUndefined(&v) {
                    HostValue::default()
                } else if let Some(units) = i.PrimitiveString(&v) {
                    String::from_utf16(&units)
                        .map(HostValue::String)
                        .unwrap_or_else(|_| HostValue::String16(units.into()))
                } else {
                    arg.clone()
                }
            })
            .collect::<Vec<_>>();
        let metadata: &[usize] = match member {
            "__navigationCreateNavigateEvent" => &[4, 5, 6, 10, 12, 13, 14],
            "__navigationCreateEntryChangeEvent" => &[3, 4, 5],
            _ => &[],
        };
        for &index in metadata {
            if let Some(arg) = args.get_mut(index) {
                *arg = HostValue::Boolean(i.ToInt32(&value(arg.clone())).is_ok_and(|n| n != 0));
            }
        }
        let args = args.as_slice();
        let result: Result<HostValue, Value> = (|| {
            if member == "__navigationCreateNavigateEvent" && receiver == 0 {
                use interaction::default::core::navigation_api::navigate_event::{
                    NavigateEventConstructorInit, NavigateEventData,
                };
                use interaction::default::core::navigation_api::navigation_destination::NavigationDestination;
                let destination = args
                    .get(2)
                    .and_then(|v| NativeFromValue::<NavigationDestination>(store, v))
                    .ok_or_else(|| {
                        i.TypeError(
                            &"destination must be a NavigationDestination"
                                .encode_utf16()
                                .collect::<Vec<_>>(),
                        )
                    })?;
                let signal = args
                    .get(3)
                    .and_then(|v| store.SignalFromValue(v))
                    .ok_or_else(|| {
                        i.TypeError(
                            &"signal must be an AbortSignal"
                                .encode_utf16()
                                .collect::<Vec<_>>(),
                        )
                    })?;
                let api = self
                    .navigation
                    .borrow()
                    .clone()
                    .expect("Window Navigation owner before script");
                let b = |n| matches!(args.get(n), Some(HostValue::Boolean(true)));
                let source_element = args.get(11).filter(|v| !i.IsNull(&value((*v).clone()))).cloned().map(|v| interaction::default::core::navigation_api::navigate_event::NavigateEventSourceElement::Script(value(v)));
                let form_data = args
                    .get(7)
                    .filter(|v| !i.IsNull(&value((*v).clone())))
                    .cloned()
                    .map(value);
                let download_request = args
                    .get(8)
                    .filter(|v| !i.IsNull(&value((*v).clone())))
                    .map(|v| string_arg(Some(v)));
                let event = api.CreateUntrustedNavigateEvent(
                    i,
                    &string_arg(args.first()),
                    NavigateEventConstructorInit {
                        event_init: interaction::dispatch::core::dom::events::event::EventInit {
                            bubbles: b(12),
                            cancelable: b(13),
                            composed: b(14),
                        },
                        navigation_type: navigation_type(&string_arg(args.get(1))),
                        destination,
                        signal,
                        data: NavigateEventData {
                            can_intercept: b(4),
                            user_initiated: b(5),
                            hash_change: b(6),
                            form_data,
                            download_request,
                            has_ua_visual_transition: b(10),
                            source_element,
                        },
                        info: args.get(9).cloned().map(value),
                    },
                );
                let id = store.BindConstructedEvent(&event.EventRef());
                store.StoreAt(id, event.clone());
                store.Trace(event);
                return Ok(store.NativeValue(id));
            }
            if member == "__navigationCreateEntryChangeEvent" && receiver == 0 {
                use interaction::default::core::navigation_api::navigation_history_entry::NavigationHistoryEntryOwner;
                use interaction::default::core::navigation_api::navigation_current_entry_change_event::NavigationCurrentEntryChangeEvent;
                let from = args
                    .get(2)
                    .and_then(|v| NativeFromValue::<NavigationHistoryEntryOwner>(store, v))
                    .ok_or_else(|| {
                        i.TypeError(
                            &"from must be a NavigationHistoryEntry"
                                .encode_utf16()
                                .collect::<Vec<_>>(),
                        )
                    })?;
                let b = |n| matches!(args.get(n), Some(HostValue::Boolean(true)));
                let clock = store.Clock().expect("Window EventClock");
                let native = EventRef::new(NavigationCurrentEntryChangeEvent { event: interaction::dispatch::core::dom::events::event::Event::CreateWithInitializer(&string_arg(args.first()), &interaction::dispatch::core::dom::events::event::EventInit { bubbles: b(3), cancelable: b(4), composed: b(5) }, clock.as_ref()), from: Some(from.clone()), navigation_type: args.get(1).filter(|v| !i.IsNull(&value((*v).clone()))).map(|v| navigation_type(&string_arg(Some(v)))) });
                let id = store.BindConstructedEvent(&native);
                let from_id = store.EnsureObject(from.clone());
                store.Trace(from);
                store.PublishChange(C::Reference {
                    owner: id,
                    slot: 0,
                    target: Some(from_id),
                });
                return Ok(store.NativeValue(id));
            }
            if member == "__navigationWindow" && receiver == 0 {
                return Ok(self
                    .navigation
                    .borrow()
                    .as_ref()
                    .map(|api| host(&i.NativeObjectValue(api.clone())))
                    .unwrap_or(HostValue::Undefined(JavaScriptUndefined)));
            }
            if member == "__navigationEventBase" {
                let native = store.BoundEvent(receiver).ok_or_else(|| {
                    i.TypeError(
                        &"Illegal Event invocation"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )
                })?;
                let event = native.borrow();
                let base = event.BaseEvent();
                return Ok(match string_arg(args.first()).as_str() {
                    "type" => HostValue::String(base.r#type().into()),
                    "bubbles" => HostValue::Boolean(base.bubbles()),
                    "cancelable" => HostValue::Boolean(base.cancelable()),
                    "composed" => HostValue::Boolean(base.composed()),
                    "isTrusted" => HostValue::Boolean(base.isTrusted()),
                    "defaultPrevented" => HostValue::Boolean(base.defaultPrevented()),
                    "timeStamp" => HostValue::Number(
                        base.timeStamp(self.time_stamp.borrow().as_deref()),
                    ),
                    _ => HostValue::default(),
                });
            }
            if member.starts_with("__navigationError") {
                let native = store.BoundEvent(receiver)
                    .expect("native ErrorEvent");
                let typed = native
                    .Typed::<interaction::dispatch::core::events::error_event::ErrorEvent>()
                    .expect("ErrorEvent");
                let event = typed.borrow();
                return Ok(match member {
                    "__navigationErrorMessage" => HostValue::String16(
                        (0..event.message().length())
                            .map(|n| event.message().CodeUnitAt(n))
                            .collect::<Vec<_>>()
                            .into(),
                    ),
                    "__navigationErrorFilename" => HostValue::String(event.filename().into()),
                    "__navigationErrorLine" => HostValue::Number(event.lineno() as f64),
                    "__navigationErrorColumn" => HostValue::Number(event.colno() as f64),
                    "__navigationErrorValue" => host(&event.Error(i)),
                    _ => HostValue::default(),
                });
            }
            if member.starts_with("__navigationPopState") {
                let native = store.BoundEvent(receiver).ok_or_else(|| {
                    i.TypeError(
                        &"Illegal PopStateEvent invocation"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )
                })?;
                let typed = native
                    .Typed::<interaction::dispatch::core::events::pop_state_event::PopStateEvent>()
                    .ok_or_else(|| {
                        i.TypeError(
                            &"Illegal PopStateEvent invocation"
                                .encode_utf16()
                                .collect::<Vec<_>>(),
                        )
                    })?;
                let event = typed.borrow();
                return Ok(match member {
                    "__navigationPopStateState" => {
                        let history = history.cloned().filter(|history| {
                            history.IsSameAsCurrentState(&event.SerializedState())
                        });
                        if let Some(history) = history {
                            let state = history.StateHelper(i)?;
                            store.Trace(history);
                            host(&state)
                        } else {
                            host(&event.State(i)?)
                        }
                    }
                    "__navigationPopStateHasUAVisualTransition" => {
                        HostValue::Boolean(event.hasUAVisualTransition())
                    }
                    _ => HostValue::default(),
                });
            }
            if member.starts_with("__navigationHashChange") {
                let native = store.BoundEvent(receiver).ok_or_else(|| {
                    i.TypeError(
                        &"Illegal HashChangeEvent invocation"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )
                })?;
                let typed = native.Typed::<interaction::dispatch::core::events::hash_change_event::HashChangeEvent>().ok_or_else(|| {
                    i.TypeError(&"Illegal HashChangeEvent invocation".encode_utf16().collect::<Vec<_>>())
                })?;
                let event = typed.borrow();
                return Ok(match member {
                    "__navigationHashChangeOldURL" => HostValue::String(event.oldURL().into()),
                    "__navigationHashChangeNewURL" => HostValue::String(event.newURL().into()),
                    _ => HostValue::default(),
                });
            }
            if member == "__navigationEntryChangeFrom" || member == "__navigationEntryChangeType" {
                let native = store.BoundEvent(receiver)
                    .expect("native currententrychange event");
                let typed = native.Typed::<interaction::default::core::navigation_api::navigation_current_entry_change_event::NavigationCurrentEntryChangeEvent>().expect("NavigationCurrentEntryChangeEvent");
                let event = typed.borrow();
                return Ok(if member == "__navigationEntryChangeType" {
                    event
                        .navigation_type
                        .map(kind)
                        .unwrap_or(HostValue::Null(JavaScriptNull))
                } else {
                    event
                        .from
                        .clone()
                        .map(|v| host(&i.NativeObjectValue(v)))
                        .unwrap_or(HostValue::Null(JavaScriptNull))
                });
            }
            // The generated Navigation API members run in `binding`; what is
            // left here is the members the pinned .idl files do not bind
            // (deferPageSwap, NavigationDeferPageSwapController) and the
            // NavigateEvent host members (`InvokeHost`).
            let object = store
                .ScriptObject(receiver)
                .ok_or_else(|| {
                    i.TypeError(
                        &"Illegal Navigation invocation"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )
                })?;
            if let Some(event) = object.AsAny().downcast_ref::<NavigateEventOwner>() {
                return Ok(match member {
                    "__navigationEventFormData" => event
                        .data
                        .form_data
                        .as_ref()
                        .map(host)
                        .unwrap_or(HostValue::Null(JavaScriptNull)),
                    "__navigationEventSourceElement" => match event.data.source_element.as_ref() {
                        Some(interaction::default::core::navigation_api::navigate_event::NavigateEventSourceElement::Script(element)) => host(element),
                        Some(interaction::default::core::navigation_api::navigate_event::NavigateEventSourceElement::Native(target)) => store.FindEventTarget(&mut |owner| { let candidate = owner.AsEventTargetRef(); Rc::ptr_eq(&candidate, target) }).map(|id| HostValue::Object(HostObjectRef { id })).unwrap_or(HostValue::Null(JavaScriptNull)),
                        None => HostValue::Null(JavaScriptNull),
                    },
                    "__navigationEventDeferPageSwap" => {
                        event.DeferPageSwap(
                            i,
                            Rc::new(Handler {
                                callback: value(args.first().cloned().unwrap_or_default()),
                                task_state: Default::default(),
                            }),
                        )?;
                        HostValue::default()
                    }
                    _ => {
                        return Err(i.TypeError(
                            &"Unknown NavigateEvent member"
                                .encode_utf16()
                                .collect::<Vec<_>>(),
                        ))
                    }
                });
            }
            if let Some(controller) = object.AsAny().downcast_ref::<NavigationController>() {
                if member != "__navigationControllerRestore" {
                    return Err(i.TypeError(
                        &"Unknown navigation controller member"
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    ));
                }
                controller.AddRestoreCallback(
                    i,
                    Rc::new(Restore {
                        callback: value(args.first().cloned().unwrap_or_default()),
                        navigation: self
                            .navigation
                            .borrow()
                            .as_ref()
                            .map(Rc::downgrade)
                            .unwrap_or_default(),
                    }),
                )?;
                return Ok(HostValue::default());
            }
            Err(i.TypeError(
                &"Illegal Navigation invocation"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))
        })();
        if let Some(object) = store.ScriptObject(receiver) {
            store.Trace(object);
        }
        match result {
            Ok(value) => HostResult {
                value,
                ..Default::default()
            },
            Err(error) => HostResult {
                thrown: Some(host(&error)),
                ..Default::default()
            },
        }
    }
}
fn string_arg(v: Option<&HostValue>) -> String {
    match v {
        Some(HostValue::String(v)) => v.clone(),
        Some(HostValue::String16(v)) => String::from_utf16_lossy(v),
        _ => String::new(),
    }
}

fn navigation_type(v: &str) -> NavigationType {
    match v {
        "reload" => NavigationType::Reload,
        "replace" => NavigationType::Replace,
        "traverse" => NavigationType::Traverse,
        _ => NavigationType::Push,
    }
}
