//! Script-constructed Events backed by translated Blink Events
//! (`crates/interaction/README.md`, "Script Events backed by Blink Events",
//! phase a), moved from crates/script/webapi/webapi/src/dom_bindings/script_event.rs
//! and the native-member reads of `realm_events::GetBoundEvent`.
//! `new Event()`, `new UIEvent()` and `new MouseEvent()` create the
//! translated Event of that interface here, exactly as Blink's
//! `Event::Create` / `UIEvent::Create` / `MouseEvent::Create` do, and every
//! member reads it. Subclasses that extend Event in JavaScript inherit the
//! native base through `super()`.
//! Chromium core/dom/events/event.{idl,cc}, core/events/ui_event.{idl,cc},
//! core/events/mouse_event.{idl,cc}, mouse_event_init.idl,
//! event_modifier_init.idl.
use std::cell::RefCell;
use std::rc::Rc;

use dom::DOM;
use interaction::events::{
    AbstractViewRef, DataTransferRef, Event as NativeEvent, EventClock, EventInit,
    EventModifierInit, EventRef, EventTargetRef, InputDeviceCapabilitiesRef,
    MouseCoordinateContext, MouseEvent, MouseEventInit, SyntheticEventType, UIEvent, UIEventInit,
};
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostObjectTraceChange, HostResult, HostValue, JavaScriptNull,
    GLOBAL_HOST_OBJECT_ID,
};
use webapi_bindings::host_result::{type_error, value};

use crate::event_clock::StandaloneEventClock;

/// What the Event bindings need from the rest of the realm's bindings. The
/// facade implements it: the Window view projection belongs to the Window
/// area, the DataTransfer and InputDeviceCapabilities wrappers to their
/// native binding owners and the trace graph to the host graph; the Event
/// wrapper table is the facade's `DOMServices`.
pub trait ScriptEventHost {
    /// The embedding's Event time-stamp clock (None: a standalone clock).
    fn EventClock(&self) -> Option<&dyn EventClock>;
    /// The bound Document's view for coordinate reads, empty in a standalone realm.
    fn MouseCoordinateContext(&self) -> MouseCoordinateContext;
    /// The existing Interaction dispatch target of a wrapper id (0: Window).
    fn ResolveEventTarget(&self, id: HostObjectId) -> Option<EventTargetRef>;
    /// The translated Event of a bound Event wrapper.
    fn NativeEvent(&self, id: HostObjectId) -> Option<EventRef>;
    /// Binds a script-constructed Event to a new wrapper id.
    fn BindEvent(&mut self, event: EventRef) -> HostObjectId;
    /// Window brand conversion of a UIEvent `view` value.
    fn ViewFromValue(&self, value: &HostValue) -> Option<AbstractViewRef>;
    /// The canonical Window binding of `view`, traced from Event `event`.
    fn EventViewValue(&self, event: HostObjectId, view: &AbstractViewRef) -> Option<HostValue>;
    /// Retains `script` as the canonical binding of `view`.
    fn BindView(&self, view: AbstractViewRef, script: HostValue) -> HostValue;
    /// The LocalFrame's existing Window/proxy binding for `view`.
    fn ProjectWindowView(&self, view: &AbstractViewRef) -> Option<HostValue>;
    fn DataTransferFromValue(&self, value: &HostValue) -> Option<DataTransferRef>;
    fn EventDataTransferValue(&self, event: HostObjectId, transfer: DataTransferRef) -> HostValue;
    fn CapabilitiesFromValue(&self, value: &HostValue) -> Option<InputDeviceCapabilitiesRef>;
    fn EventCapabilitiesValue(
        &self,
        event: HostObjectId,
        capabilities: InputDeviceCapabilitiesRef,
    ) -> HostValue;
    /// The original Document owner of this realm.
    fn Document(&self) -> &Rc<RefCell<DOM>>;
    /// Publishes binding trace edges to the realm's host graph.
    fn PublishTraceChanges(&self, changes: Vec<HostObjectTraceChange>);
}

pub(crate) fn Bool(value: Option<&HostValue>) -> bool {
    matches!(value, Some(HostValue::Boolean(true)))
}
pub(crate) fn Number(value: Option<&HostValue>) -> f64 {
    match value {
        Some(HostValue::Number(number)) => *number,
        _ => 0.0,
    }
}

/// The native EventTarget a script value names (a Node or the Window).
pub(crate) fn ScriptEventTarget<H: ScriptEventHost + ?Sized>(
    host: &H,
    value: Option<&HostValue>,
) -> Option<EventTargetRef> {
    let Some(HostValue::Object(object)) = value else {
        return None;
    };
    host.ResolveEventTarget(object.id)
}

/// Runs `create` with the embedding's Event clock, or a standalone clock
/// when the realm has none.
pub(crate) fn WithEventClock<H: ScriptEventHost + ?Sized, R>(
    host: &H,
    create: impl FnOnce(&dyn EventClock) -> R,
) -> R {
    let fallback = StandaloneEventClock::new();
    let clock = host.EventClock().unwrap_or(&fallback);
    create(clock)
}

/// The Window of a nullable `Window?` value (native_value_traits_impl.h:
/// 1417-1437). `Err` when the value is not a Window.
pub(crate) fn ScriptView<H: ScriptEventHost + ?Sized>(
    host: &H,
    value: Option<&HostValue>,
) -> Result<Option<AbstractViewRef>, ()> {
    match value {
        None | Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => Ok(None),
        Some(value) => host.ViewFromValue(value).map(Some).ok_or(()),
    }
}

/// Binds a script-constructed Event to its wrapper and retains its view's
/// canonical Window binding.
pub(crate) fn BindScriptEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    event: EventRef,
    view: Option<&AbstractViewRef>,
) -> HostObjectRef {
    let id = host.BindEvent(event);
    if let Some(view) = view {
        host.EventViewValue(id, view);
    }
    HostObjectRef { id }
}

/// `__eventCreate(interface, type, bubbles, cancelable, composed, ...)`.
pub fn CreateScriptEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    arguments: &[HostValue],
) -> HostResult {
    let [HostValue::String(interface), HostValue::String(kind), rest @ ..] = arguments else {
        return type_error("Invalid Event initializer");
    };
    let event_init = EventInit {
        bubbles: Bool(rest.first()),
        cancelable: Bool(rest.get(1)),
        composed: Bool(rest.get(2)),
    };
    let now = WithEventClock(&*host, |clock| clock.Now());
    let ui_init = |host: &H, view: Option<&HostValue>, detail: Option<&HostValue>| {
        let view = ScriptView(host, view).map_err(|()| "UIEvent view requires a nullable Window")?;
        Ok::<_, &str>(UIEventInit {
            event_init: event_init.clone(),
            view,
            detail: Number(detail) as i32,
            ..Default::default()
        })
    };
    let (event, view) = match interface.as_str() {
        // event.cc:58-66
        "Event" => (
            EventRef::new(NativeEvent::WithInitializer(kind.clone(), &event_init, now)),
            None,
        ),
        // event.cc:54-56 (Document::createEvent)
        "Uninitialized" => (EventRef::new(NativeEvent::Uninitialized(now)), None),
        // ui_event.cc:49-55
        "UIEvent" => {
            let init = match ui_init(&*host, rest.get(3), rest.get(4)) {
                Ok(init) => init,
                Err(message) => return type_error(message),
            };
            let view = init.view.clone();
            (EventRef::new(UIEvent::WithInitializer(kind.clone(), &init, now)), view)
        }
        // mouse_event.cc:140-180
        "MouseEvent" => {
            let ui = match ui_init(&*host, rest.get(3), rest.get(4)) {
                Ok(init) => init,
                Err(message) => return type_error(message),
            };
            let view = ui.view.clone();
            let flag = |index: usize| Bool(rest.get(index));
            let init = MouseEventInit {
                event_modifier_init: EventModifierInit {
                    ui_event_init: ui,
                    ctrl_key: flag(9),
                    shift_key: flag(10),
                    alt_key: flag(11),
                    meta_key: flag(12),
                    modifier_alt_graph: flag(13),
                    modifier_caps_lock: flag(14),
                    modifier_fn: flag(15),
                    modifier_num_lock: flag(16),
                    modifier_scroll_lock: flag(17),
                    modifier_symbol: flag(18),
                },
                screen_x: Number(rest.get(5)),
                screen_y: Number(rest.get(6)),
                client_x: Number(rest.get(7)),
                client_y: Number(rest.get(8)),
                button: Number(rest.get(19)) as i16,
                buttons: Number(rest.get(20)) as u16,
                movement_x: Number(rest.get(21)) as i32,
                movement_y: Number(rest.get(22)) as i32,
                related_target: ScriptEventTarget(&*host, rest.get(23)),
                ..Default::default()
            };
            (
                EventRef::new(MouseEvent::new(
                    kind.clone(),
                    &init,
                    now,
                    SyntheticEventType::kRealOrIndistinguishable,
                    interaction::events::MenuSourceType::kNone,
                    None,
                    host.MouseCoordinateContext(),
                )),
                view,
            )
        }
        _ => return type_error("Unknown Event interface"),
    };
    value(HostValue::Object(BindScriptEvent(host, event, view.as_ref())))
}

/// UIEvent.initUIEvent (ui_event.cc:68-84) on any UIEvent subclass.
pub fn InitScriptUIEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    arguments: &[HostValue],
) -> HostResult {
    let [HostValue::String(kind), HostValue::Boolean(bubbles), HostValue::Boolean(cancelable), view, detail, ..] =
        arguments
    else {
        return type_error("Invalid UIEvent initializer");
    };
    let Ok(view) = ScriptView(&*host, Some(view)) else {
        return type_error("UIEvent view requires a nullable Window");
    };
    match InitUIEventOn(
        host,
        receiver,
        kind.clone(),
        *bubbles,
        *cancelable,
        view,
        Number(Some(detail)) as i32,
    ) {
        Ok(()) => HostResult::default(),
        Err(message) => type_error(message),
    }
}

/// UIEvent::initUIEvent (ui_event.cc:68-84) on the UIEvent of wrapper
/// `receiver`, with the arguments already converted.
pub(crate) fn InitUIEventOn<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    kind: String,
    bubbles: bool,
    cancelable: bool,
    view: Option<AbstractViewRef>,
    detail: i32,
) -> Result<(), &'static str> {
    let Some(native) = host.NativeEvent(receiver) else {
        return Err("Illegal UIEvent invocation");
    };
    let mut owner = native.borrow_mut();
    let Some(ui) = owner.AsUIEventMut() else {
        return Err("Illegal UIEvent invocation");
    };
    if ui.IsBeingDispatched() {
        return Ok(());
    }
    ui.initUIEvent(kind, bubbles, cancelable, view.clone(), detail);
    drop(owner);
    if let Some(view) = view {
        host.EventViewValue(receiver, &view);
    }
    Ok(())
}

/// MouseEvent.initMouseEvent (mouse_event.cc:218-247).
pub fn InitScriptMouseEvent<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    arguments: &[HostValue],
) -> HostResult {
    let [HostValue::String(kind), rest @ ..] = arguments else {
        return type_error("Invalid MouseEvent initializer");
    };
    let Ok(view) = ScriptView(&*host, rest.get(2)) else {
        return type_error("MouseEvent view requires a nullable Window");
    };
    let related = ScriptEventTarget(&*host, rest.get(13));
    let arguments = MouseEventInitArguments {
        kind: kind.clone(),
        bubbles: Bool(rest.first()),
        cancelable: Bool(rest.get(1)),
        view,
        detail: Number(rest.get(3)) as i32,
        screen_x: Number(rest.get(4)) as i32,
        screen_y: Number(rest.get(5)) as i32,
        client_x: Number(rest.get(6)) as i32,
        client_y: Number(rest.get(7)) as i32,
        ctrl_key: Bool(rest.get(8)),
        alt_key: Bool(rest.get(9)),
        shift_key: Bool(rest.get(10)),
        meta_key: Bool(rest.get(11)),
        button: Number(rest.get(12)) as i16,
        related_target: related,
    };
    match InitMouseEventOn(host, receiver, arguments) {
        Ok(()) => HostResult::default(),
        Err(message) => type_error(message),
    }
}

/// The converted arguments of MouseEvent.initMouseEvent
/// (mouse_event.idl:44-58).
pub(crate) struct MouseEventInitArguments {
    pub kind: String,
    pub bubbles: bool,
    pub cancelable: bool,
    pub view: Option<AbstractViewRef>,
    pub detail: i32,
    pub screen_x: i32,
    pub screen_y: i32,
    pub client_x: i32,
    pub client_y: i32,
    pub ctrl_key: bool,
    pub alt_key: bool,
    pub shift_key: bool,
    pub meta_key: bool,
    pub button: i16,
    pub related_target: Option<EventTargetRef>,
}

/// MouseEvent::initMouseEvent (mouse_event.cc:218-247) on the MouseEvent of
/// wrapper `receiver`.
pub(crate) fn InitMouseEventOn<H: ScriptEventHost + ?Sized>(
    host: &mut H,
    receiver: HostObjectId,
    arguments: MouseEventInitArguments,
) -> Result<(), &'static str> {
    let Some(native) = host.NativeEvent(receiver) else {
        return Err("Illegal MouseEvent invocation");
    };
    let mut owner = native.borrow_mut();
    let Some(mouse) = owner.AsMouseEventMut() else {
        return Err("Illegal MouseEvent invocation");
    };
    let view = arguments.view;
    mouse.initMouseEvent(
        None,
        arguments.kind,
        arguments.bubbles,
        arguments.cancelable,
        view.clone(),
        arguments.detail,
        arguments.screen_x,
        arguments.screen_y,
        arguments.client_x,
        arguments.client_y,
        arguments.ctrl_key,
        arguments.alt_key,
        arguments.shift_key,
        arguments.meta_key,
        arguments.button,
        arguments.related_target,
        0,
    );
    drop(owner);
    if let Some(view) = view {
        host.EventViewValue(receiver, &view);
    }
    Ok(())
}

/// UIEvent.view (ui_event.idl:26): the canonical Window binding of the
/// Event's view, projected once through the LocalFrame and then retained.
/// Window conversion: native_value_traits_impl.h:1417-1437; projection:
/// core/frame/dom_window.cc:248-260.
pub fn ProjectEventView<H: ScriptEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    view: Option<AbstractViewRef>,
) -> HostResult {
    match EventViewValue(host, receiver, view) {
        Ok(script) => value(script),
        Err(message) => type_error(message),
    }
}

/// The script value of UIEvent.view (ProjectEventView): null, or the
/// retained canonical Window binding of `view`.
pub(crate) fn EventViewValue<H: ScriptEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    view: Option<AbstractViewRef>,
) -> Result<HostValue, &'static str> {
    let Some(view) = view else {
        return Ok(HostValue::Null(JavaScriptNull));
    };
    if let Some(script) = host.EventViewValue(receiver, &view) {
        return Ok(script);
    }
    let current = host
        .ResolveEventTarget(GLOBAL_HOST_OBJECT_ID)
        .and_then(|target| target.AsAbstractView());
    let script = if current
        .as_ref()
        .is_some_and(|current| Rc::ptr_eq(current, &view))
    {
        Some(HostValue::Object(HostObjectRef {
            id: GLOBAL_HOST_OBJECT_ID,
        }))
    } else {
        host.ProjectWindowView(&view)
    };
    let Some(script) = script else {
        return Err("UIEvent Window wrapper is unavailable");
    };
    host.BindView(view.clone(), script);
    Ok(host
        .EventViewValue(receiver, &view)
        .expect("retained native Window binding"))
}

/// UIEvent and MouseEvent members of a bound Event, read from the
/// translated Event. None leaves the member to the wrapper.
pub fn ScriptUIEventMember<H: ScriptEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    native: &EventRef,
    member: &str,
) -> Option<HostValue> {
    let owner = native.borrow();
    if let Some(mouse) = owner.AsMouseEvent() {
        let value = match member {
            "screenX" => Some(HostValue::Number(mouse.screenX())),
            "screenY" => Some(HostValue::Number(mouse.screenY())),
            "pageX" => Some(HostValue::Number(mouse.pageX())),
            "pageY" => Some(HostValue::Number(mouse.pageY())),
            "x" => Some(HostValue::Number(mouse.x())),
            "y" => Some(HostValue::Number(mouse.y())),
            "offsetX" => Some(HostValue::Number(mouse.offsetX())),
            "offsetY" => Some(HostValue::Number(mouse.offsetY())),
            "movementX" => Some(HostValue::Number(mouse.movementX() as f64)),
            "movementY" => Some(HostValue::Number(mouse.movementY() as f64)),
            "layerX" => Some(HostValue::Number(mouse.layerX() as f64)),
            "layerY" => Some(HostValue::Number(mouse.layerY() as f64)),
            "buttons" => Some(HostValue::Number(mouse.buttons() as f64)),
            "relatedTarget" => mouse
                .relatedTarget()
                .and_then(|target| target.ToNode().map(|node| node.Id()))
                .map(|id| HostValue::Object(HostObjectRef { id })),
            _ => None,
        };
        if value.is_some() {
            return value;
        }
    }
    if let Some(keys) = owner.AsUIEventWithKeyState() {
        let key = match member {
            "modifierAltGraph" => Some("AltGraph"),
            "modifierCapsLock" => Some("CapsLock"),
            "modifierFn" => Some("Fn"),
            "modifierNumLock" => Some("NumLock"),
            "modifierScrollLock" => Some("ScrollLock"),
            "modifierSymbol" => Some("Symbol"),
            _ => None,
        };
        if let Some(key) = key {
            return Some(HostValue::Boolean(keys.NamedModifierState(key)));
        }
    }
    let ui = owner.AsUIEvent()?;
    match member {
        "detail" => Some(HostValue::Number(ui.detail() as f64)),
        "view" => {
            let view = ui.view();
            drop(owner);
            Some(ProjectEventView(host, receiver, view).value)
        }
        _ => None,
    }
}

/// The members of a bound Event answered by its translated Event (Event,
/// UIEvent, MouseEvent, KeyboardEvent, WheelEvent, InputEvent,
/// CompositionEvent and SubmitEvent attributes). None leaves the member to
/// the binding's own dispatch state (target, currentTarget, eventPhase and
/// the stop/prevent methods), which the facade's wrapper table owns.
// cpp: webapi/dom_bindings.cc:319-351
pub fn NativeEventMember<H: ScriptEventHost + ?Sized>(
    host: &H,
    receiver: HostObjectId,
    native: &EventRef,
    member: &str,
) -> Option<HostResult> {
    let owner = native.borrow();
    let base = owner.BaseEvent();
    let result = match member {
        "type" => Some(HostValue::String(base.r#type().into())),
        "bubbles" => Some(HostValue::Boolean(base.bubbles())),
        "cancelable" => Some(HostValue::Boolean(base.cancelable())),
        "composed" => Some(HostValue::Boolean(base.composed())),
        "isTrusted" => Some(HostValue::Boolean(base.isTrusted())),
        "defaultPrevented" => Some(HostValue::Boolean(base.defaultPrevented())),
        _ => None,
    };
    if let Some(result) = result {
        return Some(value(result));
    }
    if let Some(result) = ScriptUIEventMember(host, receiver, native, member) {
        return Some(value(result));
    }
    // KeyboardEvent, MouseEvent, WheelEvent and UIEventWithKeyState
    // members read the dispatched Event itself.
    let result = match member {
        "submitter" => owner.Submitter().map(|target| {
            target.ToNode().map(|node| node.Id()).map_or(HostValue::Null(JavaScriptNull), |id| {
                HostValue::Object(HostObjectRef { id })
            })
        }),
        "altKey" => owner.AsUIEventWithKeyState().map(|keys| HostValue::Boolean(keys.altKey())),
        "ctrlKey" => owner.AsUIEventWithKeyState().map(|keys| HostValue::Boolean(keys.ctrlKey())),
        "metaKey" => owner.AsUIEventWithKeyState().map(|keys| HostValue::Boolean(keys.metaKey())),
        "shiftKey" => owner.AsUIEventWithKeyState().map(|keys| HostValue::Boolean(keys.shiftKey())),
        // pointer_event.h:58 overrides MouseEvent::button with RawButton().
        "button" => owner
            .AsPointerEvent()
            .map(|pointer| HostValue::Number(pointer.button() as f64))
            .or_else(|| owner.AsMouseEvent().map(|mouse| HostValue::Number(mouse.button() as f64))),
        "clientX" => owner.AsMouseEvent().map(|mouse| HostValue::Number(mouse.clientX())),
        "clientY" => owner.AsMouseEvent().map(|mouse| HostValue::Number(mouse.clientY())),
        "deltaX" => owner.AsWheelEvent().map(|wheel| HostValue::Number(wheel.deltaX())),
        "deltaY" => owner.AsWheelEvent().map(|wheel| HostValue::Number(wheel.deltaY())),
        "key" => owner.AsKeyboardEvent().map(|key| HostValue::String(key.key().into())),
        "code" => owner.AsKeyboardEvent().map(|key| HostValue::String(key.code().into())),
        "location" => owner.AsKeyboardEvent().map(|key| HostValue::Number(key.location() as f64)),
        "keyCode" => owner.AsKeyboardEvent().map(|key| HostValue::Number(key.keyCode() as f64)),
        "which" => owner
            .AsKeyboardEvent()
            .map(|key| HostValue::Number(key.which() as f64))
            .or_else(|| owner.AsMouseEvent().map(|mouse| HostValue::Number(mouse.which() as f64))),
        "charCode" => owner.AsKeyboardEvent().map(|key| HostValue::Number(key.charCode() as f64)),
        "repeat" => owner.AsKeyboardEvent().map(|key| HostValue::Boolean(key.repeat())),
        "isComposing" => owner.AsKeyboardEvent().map(|key| HostValue::Boolean(key.isComposing())),
        _ => None,
    };
    if let Some(result) = result {
        return Some(value(result));
    }
    if let Some(input) = owner.AsInputEvent() {
        if member == "view" {
            return Some(ProjectEventView(host, receiver, input.view()));
        }
        let result = match member {
            "data" => Some(
                input
                    .dataUTF16()
                    .map_or(HostValue::Null(JavaScriptNull), HostValue::String16),
            ),
            "inputType" => Some(HostValue::String(input.inputType().into())),
            "isComposing" => Some(HostValue::Boolean(input.isComposing())),
            "detail" => Some(HostValue::Number(input.detail() as f64)),
            "sourceCapabilities" => Some(input.sourceCapabilities().map_or(
                HostValue::Null(JavaScriptNull),
                |capabilities| host.EventCapabilitiesValue(receiver, capabilities),
            )),
            "dataTransfer" => Some(
                input
                    .dataTransfer()
                    .map_or(HostValue::Null(JavaScriptNull), |transfer| {
                        host.EventDataTransferValue(receiver, transfer)
                    }),
            ),
            _ => None,
        };
        if let Some(result) = result {
            return Some(value(result));
        }
    }
    if let Some(composition) = owner.AsCompositionEvent() {
        if member == "data" {
            return Some(value(HostValue::String16(composition.dataUTF16())));
        }
    }
    None
}
