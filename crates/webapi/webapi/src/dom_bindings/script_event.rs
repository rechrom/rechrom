//! Script-constructed Events backed by translated Blink Events
//! (`crates/interaction/README.md`, "Script Events backed by Blink Events",
//! phase a). `new Event()`, `new UIEvent()` and `new MouseEvent()` create the
//! translated Event of that interface here, exactly as Blink's
//! `Event::Create` / `UIEvent::Create` / `MouseEvent::Create` do, and every
//! member reads it. Subclasses that extend Event in JavaScript inherit the
//! native base through `super()`.
//! Chromium core/dom/events/event.{idl,cc}, core/events/ui_event.{idl,cc},
//! core/events/mouse_event.{idl,cc}, mouse_event_init.idl,
//! event_modifier_init.idl.
use super::*;
use interaction::dispatch::core::{
    dom::events::{
        event::{Event as NativeEvent, EventInit, EventRef},
        event_modifier_init::EventModifierInit,
    },
    events::{
        mouse_event::{MouseCoordinateContext, MouseEvent, SyntheticEventType},
        mouse_event_init::MouseEventInit,
        ui_event::UIEvent,
        ui_event_init::UIEventInit,
    },
};

fn Bool(value: Option<&HostValue>) -> bool {
    matches!(value, Some(HostValue::Boolean(true)))
}
fn Number(value: Option<&HostValue>) -> f64 {
    match value {
        Some(HostValue::Number(number)) => *number,
        _ => 0.0,
    }
}

impl DOMJavaScriptBindings {
    /// The native EventTarget a script value names (a Node or the Window).
    fn ScriptEventTarget(
        &self,
        value: Option<&HostValue>,
    ) -> Option<interaction::dispatch::core::dom::events::event::EventTargetRef> {
        let Some(HostValue::Object(object)) = value else {
            return None;
        };
        self.services
            .host
            .resolve_event_target
            .as_ref()
            .and_then(|resolve| resolve(object.id))
    }

    /// `__eventCreate(interface, type, bubbles, cancelable, composed, ...)`.
    pub(super) fn CreateScriptEvent(&mut self, arguments: &[HostValue]) -> HostResult {
        let [HostValue::String(interface), HostValue::String(kind), rest @ ..] = arguments else {
            return Self::type_error("Invalid Event initializer");
        };
        let event_init = EventInit {
            bubbles: Bool(rest.first()),
            cancelable: Bool(rest.get(1)),
            composed: Bool(rest.get(2)),
        };
        let fallback = services::StandaloneEventClock::new();
        let now = {
            let clock = self
                .services
                .host
                .event_clock
                .as_deref()
                .unwrap_or(&fallback);
            clock.Now()
        };
        let ui_init = |this: &Self, view: Option<&HostValue>, detail: Option<&HostValue>| {
            let view = match view {
                None | Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => Ok(None),
                Some(value) => this
                    .native_abort
                    .InputViewFromValue(value)
                    .map(Some)
                    .ok_or("UIEvent view requires a nullable Window"),
            }?;
            Ok::<_, &str>(UIEventInit {
                event_init: event_init.clone(),
                view,
                detail: Number(detail) as i32,
                ..Default::default()
            })
        };
        let (event, view) = match interface.as_str() {
            // event.cc:58-66
            "Event" => (EventRef::new(NativeEvent::WithInitializer(kind.clone(), &event_init, now)), None),
            // event.cc:54-56 (Document::createEvent)
            "Uninitialized" => (EventRef::new(NativeEvent::Uninitialized(now)), None),
            // ui_event.cc:49-55
            "UIEvent" => {
                let init = match ui_init(self, rest.get(3), rest.get(4)) {
                    Ok(init) => init,
                    Err(message) => return Self::type_error(message),
                };
                let view = init.view.clone();
                (EventRef::new(UIEvent::WithInitializer(kind.clone(), &init, now)), view)
            }
            // mouse_event.cc:140-180
            "MouseEvent" => {
                let ui = match ui_init(self, rest.get(3), rest.get(4)) {
                    Ok(init) => init,
                    Err(message) => return Self::type_error(message),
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
                    related_target: self.ScriptEventTarget(rest.get(23)),
                    ..Default::default()
                };
                (
                    EventRef::new(MouseEvent::new(
                        kind.clone(),
                        &init,
                        now,
                        SyntheticEventType::kRealOrIndistinguishable,
                        interaction::dispatch::core::events::mouse_event::MenuSourceType::kNone,
                        None,
                        MouseCoordinateContext::default(),
                    )),
                    view,
                )
            }
            _ => return Self::type_error("Unknown Event interface"),
        };
        let id = self.services.BindInputEvent(event);
        if let Some(view) = view {
            self.native_abort.InputViewValue(id, &view);
        }
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// UIEvent.initUIEvent (ui_event.cc:68-84) on any UIEvent subclass.
    pub(super) fn InitScriptUIEvent(&mut self, receiver: HostObjectId, arguments: &[HostValue]) -> HostResult {
        let [HostValue::String(kind), HostValue::Boolean(bubbles), HostValue::Boolean(cancelable), view, detail, ..] =
            arguments
        else {
            return Self::type_error("Invalid UIEvent initializer");
        };
        let view = match view {
            HostValue::Null(_) | HostValue::Undefined(_) => None,
            value => match self.native_abort.InputViewFromValue(value) {
                Some(view) => Some(view),
                None => return Self::type_error("UIEvent view requires a nullable Window"),
            },
        };
        let Some(native) = self.services.events.borrow().NativeEvent(receiver) else {
            return Self::type_error("Illegal UIEvent invocation");
        };
        let mut owner = native.borrow_mut();
        let Some(ui) = owner.AsUIEventMut() else {
            return Self::type_error("Illegal UIEvent invocation");
        };
        if ui.IsBeingDispatched() {
            return HostResult::default();
        }
        ui.initUIEvent(kind.clone(), *bubbles, *cancelable, view.clone(), Number(Some(detail)) as i32);
        drop(owner);
        if let Some(view) = view {
            self.native_abort.InputViewValue(receiver, &view);
        }
        HostResult::default()
    }

    /// MouseEvent.initMouseEvent (mouse_event.cc:218-247).
    pub(super) fn InitScriptMouseEvent(&mut self, receiver: HostObjectId, arguments: &[HostValue]) -> HostResult {
        let [HostValue::String(kind), rest @ ..] = arguments else {
            return Self::type_error("Invalid MouseEvent initializer");
        };
        let view = match rest.get(2) {
            None | Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => None,
            Some(value) => match self.native_abort.InputViewFromValue(value) {
                Some(view) => Some(view),
                None => return Self::type_error("MouseEvent view requires a nullable Window"),
            },
        };
        let related = self.ScriptEventTarget(rest.get(13));
        let Some(native) = self.services.events.borrow().NativeEvent(receiver) else {
            return Self::type_error("Illegal MouseEvent invocation");
        };
        let mut owner = native.borrow_mut();
        let Some(mouse) = owner.AsMouseEventMut() else {
            return Self::type_error("Illegal MouseEvent invocation");
        };
        mouse.initMouseEvent(
            None,
            kind.clone(),
            Bool(rest.first()),
            Bool(rest.get(1)),
            view.clone(),
            Number(rest.get(3)) as i32,
            Number(rest.get(4)) as i32,
            Number(rest.get(5)) as i32,
            Number(rest.get(6)) as i32,
            Number(rest.get(7)) as i32,
            Bool(rest.get(8)),
            Bool(rest.get(9)),
            Bool(rest.get(10)),
            Bool(rest.get(11)),
            Number(rest.get(12)) as i16,
            related,
            0,
        );
        drop(owner);
        if let Some(view) = view {
            self.native_abort.InputViewValue(receiver, &view);
        }
        HostResult::default()
    }

    /// UIEvent and MouseEvent members of a bound Event, read from the
    /// translated Event. None leaves the member to the wrapper.
    pub(super) fn ScriptUIEventMember(
        &self,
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
                    .and_then(|target| target.NodeId())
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
                return Some(HostValue::Boolean(keys.getModifierState(key)));
            }
        }
        let ui = owner.AsUIEvent()?;
        match member {
            "detail" => Some(HostValue::Number(ui.detail() as f64)),
            "view" => {
                let view = ui.view();
                drop(owner);
                Some(self.ProjectInputEventView(receiver, view).value)
            }
            _ => None,
        }
    }
}
