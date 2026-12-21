//! The UI Events, clipboard, form and lifecycle Event subclasses behind
//! their generated `<Name>Impl` traits: KeyboardEvent's constructor and
//! initKeyboardEvent, WheelEvent, CompositionEvent, DragEvent,
//! ClipboardEvent, SubmitEvent, TextEvent, TouchEvent, StorageEvent,
//! CloseEvent, BeforeUnloadEvent, CommandEvent,
//! SecurityPolicyViolationEvent, SnapEvent, PageRevealEvent, PageSwapEvent
//! and ContentVisibilityAutoStateChangeEvent (idl/*.idl, copied from
//! Chromium core/events, core/input, core/html/forms, modules/storage,
//! modules/websockets, core/view_transition, core/scroll and
//! core/display_lock at 6c1d401f).
//!
//! Every attribute reads the translated Blink Event of the wrapper, the
//! same object the Interaction engine dispatches (a trusted `wheel` is a
//! WheelEvent, `keydown` a KeyboardEvent, `compositionstart` a
//! CompositionEvent, `dragstart` a DragEvent, `copy` a ClipboardEvent,
//! `submit` a SubmitEvent, `textInput` a TextEvent, `touchstart` a
//! TouchEvent), so a native event's wrapper takes its interface's prototype
//! (`realm_events::RealmEvents::EventInterfaceName`). Constructors build
//! that Blink Event from the init dictionary, as each `Create(type,
//! initializer)` does. Platform-object members owned by other areas
//! (StorageEvent.storageArea, PageRevealEvent / PageSwapEvent's
//! viewTransition and activation) are kept with the Event wrapper
//! (`BoundEvents::ObjectMember`), traced from it.

use std::rc::Rc;

use interaction::events::{
    BeforeUnloadEvent, ClipboardEvent, CloseEvent, CommandEvent, CompositionEvent,
    CompositionEventInit as NativeCompositionEventInit, ContentVisibilityAutoStateChangeEvent,
    DomEventTargets, DragEvent, EventInit as NativeEventInit,
    EventModifierInit as NativeEventModifierInit, EventRef, KeyboardEvent,
    KeyboardEventInit as NativeKeyboardEventInit, MouseCoordinateContext,
    MouseEventInit as NativeMouseEventInit, PageRevealEvent,
    PageSwapEvent, SecurityPolicyViolationEvent, SnapEvent, StorageEvent, SubmitEvent,
    SubmitEventInit as NativeSubmitEventInit, SyntheticEventType, TextEvent, TouchEvent,
    TouchRef, WheelEvent, WheelEventInit as NativeWheelEventInit,
};
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use super::ScriptEventBinding;
use crate::bindings::EventBindingHost;
use crate::bound_events::{
    PAGE_EVENT_VIEW_TRANSITION, PAGE_SWAP_EVENT_ACTIVATION, STORAGE_EVENT_STORAGE_AREA,
    TOUCH_EVENT_CHANGED_TOUCHES, TOUCH_EVENT_TARGET_TOUCHES, TOUCH_EVENT_TOUCHES,
};
use crate::idl;
use crate::script_event::{BindScriptEvent, ScriptEventTarget, WithEventClock};

/// The EventModifierInit members of a generated `*Init` dictionary
/// (event_modifier_init.idl) over the native UIEventInit `$ui`.
macro_rules! native_modifier_init {
    ($ui:expr, $init:expr) => {
        NativeEventModifierInit {
            ui_event_init: $ui,
            ctrl_key: $init.ctrlKey,
            shift_key: $init.shiftKey,
            alt_key: $init.altKey,
            meta_key: $init.metaKey,
            modifier_alt_graph: $init.modifierAltGraph,
            modifier_caps_lock: $init.modifierCapsLock,
            modifier_fn: $init.modifierFn,
            modifier_num_lock: $init.modifierNumLock,
            modifier_scroll_lock: $init.modifierScrollLock,
            modifier_symbol: $init.modifierSymbol,
        }
    };
}

fn EventInit(bubbles: bool, cancelable: bool, composed: bool) -> NativeEventInit {
    NativeEventInit {
        bubbles,
        cancelable,
        composed,
    }
}

/// A DOMString's code units (unpaired surrogates kept).
fn Units(value: &DOMString) -> Rc<[u16]> {
    match value.Units() {
        Some(units) => units.to_vec().into(),
        None => value.ToText().encode_utf16().collect::<Vec<_>>().into(),
    }
}

fn Text(value: &str) -> DOMString {
    DOMString::Text(value.into())
}

impl<H: EventBindingHost + ?Sized> ScriptEventBinding<'_, H> {
    /// `read` of the receiver's translated Event as Blink subclass `T`
    /// (DynamicTo<T>); a miss declines.
    fn Subclass<T: interaction::events::EventInterface + 'static, R>(
        &self,
        read: impl FnOnce(&T) -> R,
    ) -> IDLResult<R> {
        let native = self.Native()?;
        let typed = native.Typed::<T>().ok_or(IDLException::NotImplemented)?;
        let owner = typed.borrow();
        Ok(read(&*owner))
    }

    /// `update` of the receiver's translated Event as Blink subclass `T`.
    fn SubclassMut<T: interaction::events::EventInterface + 'static, R>(
        &self,
        update: impl FnOnce(&mut T) -> R,
    ) -> IDLResult<R> {
        let native = self.Native()?;
        let typed = native.Typed::<T>().ok_or(IDLException::NotImplemented)?;
        let mut owner = typed.borrow_mut();
        Ok(update(&mut *owner))
    }

    /// Binds a script-constructed Event without a view.
    fn BindPlain(&mut self, event: EventRef) -> HostObjectRef {
        BindScriptEvent(&mut *self.host, event, None)
    }

    /// The wrapper of an EventTarget member: a Node's wrapper (Node
    /// targets only, as MouseEvent.relatedTarget).
    fn NodeValue(target: Option<interaction::events::EventTargetRef>) -> Option<HostObjectRef> {
        target
            .and_then(|target| target.ToNode().map(|node| node.Id()))
            .map(|id| HostObjectRef { id })
    }

    /// The receiver's DataTransfer member as its canonical wrapper.
    fn DataTransferValue(
        &self,
        transfer: Option<interaction::events::DataTransferRef>,
    ) -> IDLResult<Option<HostObjectRef>> {
        match transfer {
            None => Ok(None),
            Some(transfer) => {
                Self::ObjectValue(self.host.EventDataTransferValue(self.receiver, transfer))
            }
        }
    }

    /// A `DataTransfer?` init member as its native DataTransfer.
    fn DataTransferOf(
        &self,
        value: Option<HostObjectRef>,
        interface: &str,
    ) -> IDLResult<Option<interaction::events::DataTransferRef>> {
        match value {
            None => Ok(None),
            Some(object) => self
                .host
                .DataTransferFromValue(&HostValue::Object(object))
                .map(Some)
                .ok_or_else(|| {
                    IDLException::TypeError(format!("{interface} requires a DataTransfer"))
                }),
        }
    }

    /// The Touches of a `sequence<Touch>` TouchEventInit member.
    fn TouchesOf(&self, values: Vec<HostObjectRef>, member: &str) -> IDLResult<Vec<TouchRef>> {
        values
            .into_iter()
            .map(|object| {
                self.host.TouchFromValue(&HostValue::Object(object)).ok_or_else(|| {
                    IDLException::TypeError(format!(
                        "Failed to read the '{member}' property from 'TouchEventInit': The provided value is not of type 'Touch'."
                    ))
                })
            })
            .collect()
    }

    /// A TouchEvent TouchList member's wrapper.
    fn TouchListValue(
        &self,
        slot: u64,
        list: impl FnOnce(&TouchEvent) -> interaction::events::TouchListRef,
    ) -> IDLResult<HostObjectRef> {
        let list = self.Subclass(list)?;
        Self::ObjectValue(self.host.EventTouchListValue(self.receiver, slot, list))?
            .ok_or(IDLException::NotImplemented)
    }

    /// The wrapper the receiver holds at member `slot`.
    fn ObjectMember(&self, slot: u64) -> Option<HostObjectRef> {
        self.host.BoundEvents().borrow().ObjectMember(self.receiver, slot)
    }

    fn SetObjectMember(&self, event: HostObjectRef, slot: u64, value: Option<HostObjectRef>) {
        self.host
            .BoundEvents()
            .borrow_mut()
            .SetObjectMember(event.id, slot, value);
    }

    /// The Event path's targets for retargeting a member (Event::Retarget
    /// through the Document's TreeScopes).
    fn Targets(&self) -> Rc<DomEventTargets> {
        DomEventTargets::new(self.host.Document().clone())
    }
}

// cpp: third_party/blink/renderer/core/events/keyboard_event.cc (the
// constructor and initKeyboardEvent; the attributes are the parent
// module's KeyboardEventImpl members).
impl<H: EventBindingHost + ?Sized> ScriptEventBinding<'_, H> {
    // keyboard_event.cc:87-96, 144-157 KeyboardEvent::Create(ScriptState,
    // type, KeyboardEventInit): the main world (no isolated-world modifier
    // bookkeeping).
    pub(super) fn ConstructKeyboardEvent(
        &mut self,
        kind: DOMString,
        init: idl::KeyboardEventInit,
    ) -> IDLResult<HostObjectRef> {
        let ui = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "KeyboardEvent",
        )?;
        let native_init = NativeKeyboardEventInit {
            event_modifier_init: native_modifier_init!(ui.clone(), init),
            key: init.key.ToText(),
            code: init.code.ToText(),
            location: init.location,
            repeat: init.repeat,
            is_composing: init.isComposing,
            char_code: init.charCode,
            key_code: init.keyCode,
        };
        let event = WithEventClock(&*self.host, |clock| {
            KeyboardEvent::CreateWithInitializer(false, kind.ToText(), &native_init, clock)
        });
        Ok(self.Bind(EventRef::new(event), &ui))
    }

    // keyboard_event.cc:161-184
    #[allow(clippy::too_many_arguments)]
    pub(super) fn InitKeyboardEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        view: Option<HostObjectRef>,
        key_identifier: DOMString,
        location: u32,
        ctrl_key: bool,
        alt_key: bool,
        shift_key: bool,
        meta_key: bool,
    ) -> IDLResult<()> {
        let view = self.View(view, "KeyboardEvent view requires a nullable Window")?;
        let key_identifier = key_identifier.ToText();
        let event_view = view.clone();
        self.SubclassMut(|event: &mut KeyboardEvent| {
            event.initKeyboardEvent(
                false,
                kind.ToText(),
                bubbles,
                cancelable,
                event_view,
                &key_identifier,
                location,
                ctrl_key,
                alt_key,
                shift_key,
                meta_key,
            )
        })?;
        if let Some(view) = view {
            self.host.EventViewValue(self.receiver, &view);
        }
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/events/wheel_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::WheelEventImpl for ScriptEventBinding<'_, H> {
    fn deltaX(&self) -> IDLResult<f64> {
        self.Wheel(WheelEvent::deltaX)
    }
    fn deltaY(&self) -> IDLResult<f64> {
        self.Wheel(WheelEvent::deltaY)
    }
    fn deltaZ(&self) -> IDLResult<f64> {
        self.Wheel(WheelEvent::deltaZ)
    }
    fn deltaMode(&self) -> IDLResult<u32> {
        self.Wheel(WheelEvent::deltaMode)
    }
    fn momentum(&self) -> IDLResult<bool> {
        self.Wheel(WheelEvent::momentum)
    }
    fn wheelDeltaX(&self) -> IDLResult<i32> {
        self.Wheel(WheelEvent::wheelDeltaX)
    }
    fn wheelDeltaY(&self) -> IDLResult<i32> {
        self.Wheel(WheelEvent::wheelDeltaY)
    }
    fn wheelDelta(&self) -> IDLResult<i32> {
        self.Wheel(WheelEvent::wheelDelta)
    }
    // wheel_event.cc:84-101 WheelEvent(type, WheelEventInit).
    fn Constructor(&mut self, kind: DOMString, init: idl::WheelEventInit) -> IDLResult<HostObjectRef> {
        let (delta_x, delta_y, delta_z, delta_mode, momentum, wheel_delta_x, wheel_delta_y) = (
            init.deltaX,
            init.deltaY,
            init.deltaZ,
            init.deltaMode,
            init.momentum,
            init.wheelDeltaX,
            init.wheelDeltaY,
        );
        let (ui, mouse_event_init) = native_mouse_event_init!(self, init, "WheelEvent");
        let native_init = NativeWheelEventInit {
            mouse_event_init,
            delta_x,
            delta_y,
            delta_z,
            delta_mode,
            momentum,
            wheel_delta_x,
            wheel_delta_y,
        };
        let event = WithEventClock(&*self.host, |clock| {
            WheelEvent::CreateWithInitializer(
                kind.ToText(),
                &native_init,
                clock,
                MouseCoordinateContext::default(),
                None,
            )
        });
        Ok(self.Bind(EventRef::new(event), &ui))
    }
}

impl<H: EventBindingHost + ?Sized> ScriptEventBinding<'_, H> {
    fn Wheel<T>(&self, read: impl FnOnce(&WheelEvent) -> T) -> IDLResult<T> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner.AsWheelEvent().map(read).ok_or(IDLException::NotImplemented)
    }
}

// cpp: third_party/blink/renderer/core/events/composition_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::CompositionEventImpl for ScriptEventBinding<'_, H> {
    fn data(&self) -> IDLResult<DOMString> {
        let native = self.Native()?;
        let owner = native.borrow();
        let composition = owner.AsCompositionEvent().ok_or(IDLException::NotImplemented)?;
        Ok(DOMString::Units(composition.dataUTF16()))
    }
    // composition_event.cc initCompositionEvent.
    fn initCompositionEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        view: Option<HostObjectRef>,
        data: DOMString,
    ) -> IDLResult<()> {
        let view = self.View(view, "CompositionEvent view requires a nullable Window")?;
        let event_view = view.clone();
        self.SubclassMut(|event: &mut CompositionEvent| {
            event.initCompositionEvent(kind.ToText(), bubbles, cancelable, event_view, data.ToText())
        })?;
        if let Some(view) = view {
            self.host.EventViewValue(self.receiver, &view);
        }
        Ok(())
    }
    // composition_event.cc CompositionEvent(type, CompositionEventInit).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::CompositionEventInit,
    ) -> IDLResult<HostObjectRef> {
        let ui = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "CompositionEvent",
        )?;
        let native_init = NativeCompositionEventInit {
            ui_event_init: ui.clone(),
            data: init.data.ToText(),
            data_utf16: Some(Units(&init.data)),
        };
        let event = WithEventClock(&*self.host, |clock| {
            CompositionEvent::WithInitializer(kind.ToText(), &native_init, clock)
        });
        Ok(self.Bind(EventRef::new(event), &ui))
    }
}

// cpp: third_party/blink/renderer/core/events/drag_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::DragEventImpl for ScriptEventBinding<'_, H> {
    // drag_event.h getDataTransfer().
    fn dataTransfer(&self) -> IDLResult<Option<HostObjectRef>> {
        let transfer = {
            let native = self.Native()?;
            let owner = native.borrow();
            owner.AsDragEvent().ok_or(IDLException::NotImplemented)?.dataTransfer()
        };
        self.DataTransferValue(transfer)
    }
    // drag_event.cc DragEvent(type, DragEventInit): the MouseEvent members
    // and initializer->getDataTransferOr(nullptr).
    fn Constructor(&mut self, kind: DOMString, init: idl::DragEventInit) -> IDLResult<HostObjectRef> {
        let data_transfer = self.DataTransferOf(init.dataTransfer, "DragEvent dataTransfer")?;
        let (ui, mouse_event_init) = native_mouse_event_init!(self, init, "DragEvent");
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = DragEvent::new(
            kind.ToText(),
            &mouse_event_init,
            data_transfer,
            now,
            SyntheticEventType::kRealOrIndistinguishable,
            MouseCoordinateContext::default(),
        );
        Ok(self.Bind(EventRef::new(event), &ui))
    }
}

// cpp: third_party/blink/renderer/core/events/clipboard_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::ClipboardEventImpl for ScriptEventBinding<'_, H> {
    fn clipboardData(&self) -> IDLResult<Option<HostObjectRef>> {
        let transfer = {
            let native = self.Native()?;
            let owner = native.borrow();
            owner
                .AsClipboardEvent()
                .ok_or(IDLException::NotImplemented)?
                .clipboardData()
        };
        self.DataTransferValue(transfer)
    }
    // clipboard_event.cc ClipboardEvent(type, ClipboardEventInit).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::ClipboardEventInit,
    ) -> IDLResult<HostObjectRef> {
        let data = self.DataTransferOf(init.clipboardData, "ClipboardEvent clipboardData")?;
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let event = WithEventClock(&*self.host, |clock| {
            ClipboardEvent::WithInitializer(&kind.ToText(), data, &event_init, clock)
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/html/forms/submit_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::SubmitEventImpl for ScriptEventBinding<'_, H> {
    fn submitter(&self) -> IDLResult<Option<HostObjectRef>> {
        let native = self.Native()?;
        let owner = native.borrow();
        if owner.InterfaceName() != "SubmitEvent" {
            return Err(IDLException::NotImplemented);
        }
        Ok(Self::NodeValue(owner.Submitter()))
    }
    // submit_event.cc SubmitEvent(type, SubmitEventInit).
    fn Constructor(&mut self, kind: DOMString, init: idl::SubmitEventInit) -> IDLResult<HostObjectRef> {
        let submitter = init.submitter.map(HostValue::Object);
        let native_init = NativeSubmitEventInit {
            event_init: EventInit(init.bubbles, init.cancelable, init.composed),
            submitter: ScriptEventTarget(&*self.host, submitter.as_ref()),
        };
        let event = WithEventClock(&*self.host, |clock| {
            SubmitEvent::Create(&kind.ToText(), &native_init, clock)
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/text_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::TextEventImpl for ScriptEventBinding<'_, H> {
    fn data(&self) -> IDLResult<DOMString> {
        let native = self.Native()?;
        let owner = native.borrow();
        let text = owner.AsTextEvent().ok_or(IDLException::NotImplemented)?;
        Ok(DOMString::Units(text.dataUTF16()))
    }
    // text_event.cc:111-123
    fn initTextEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        view: Option<HostObjectRef>,
        data: DOMString,
    ) -> IDLResult<()> {
        let view = self.View(view, "TextEvent view requires a nullable Window")?;
        let event_view = view.clone();
        let data = Units(&data);
        self.SubclassMut(|event: &mut TextEvent| {
            event.initTextEvent(kind.ToText(), bubbles, cancelable, event_view, &data)
        })?;
        if let Some(view) = view {
            self.host.EventViewValue(self.receiver, &view);
        }
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/events/touch_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::TouchEventImpl for ScriptEventBinding<'_, H> {
    fn touches(&self) -> IDLResult<HostObjectRef> {
        self.TouchListValue(TOUCH_EVENT_TOUCHES, |event| event.touches().clone())
    }
    fn targetTouches(&self) -> IDLResult<HostObjectRef> {
        self.TouchListValue(TOUCH_EVENT_TARGET_TOUCHES, |event| event.targetTouches().clone())
    }
    fn changedTouches(&self) -> IDLResult<HostObjectRef> {
        self.TouchListValue(TOUCH_EVENT_CHANGED_TOUCHES, |event| event.changedTouches().clone())
    }
    fn altKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.altKey())
    }
    fn metaKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.metaKey())
    }
    fn ctrlKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.ctrlKey())
    }
    fn shiftKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.shiftKey())
    }
    // touch_event.cc:92-98 TouchEvent(type, TouchEventInit).
    fn Constructor(&mut self, kind: DOMString, init: idl::TouchEventInit) -> IDLResult<HostObjectRef> {
        let ui = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "TouchEvent",
        )?;
        let modifiers = native_modifier_init!(ui.clone(), init);
        let touches = self.TouchesOf(init.touches, "touches")?;
        let target_touches = self.TouchesOf(init.targetTouches, "targetTouches")?;
        let changed_touches = self.TouchesOf(init.changedTouches, "changedTouches")?;
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = TouchEvent::WithInitializer(
            kind.ToText(),
            &modifiers,
            Rc::new(touches),
            Rc::new(target_touches),
            Rc::new(changed_touches),
            now,
        );
        Ok(self.Bind(EventRef::new(event), &ui))
    }
}

// cpp: third_party/blink/renderer/modules/storage/storage_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::StorageEventImpl for ScriptEventBinding<'_, H> {
    fn key(&self) -> IDLResult<Option<DOMString>> {
        self.Subclass(|event: &StorageEvent| event.key().map(Text))
    }
    fn oldValue(&self) -> IDLResult<Option<DOMString>> {
        self.Subclass(|event: &StorageEvent| event.oldValue().map(Text))
    }
    fn newValue(&self) -> IDLResult<Option<DOMString>> {
        self.Subclass(|event: &StorageEvent| event.newValue().map(Text))
    }
    fn url(&self) -> IDLResult<DOMString> {
        self.Subclass(|event: &StorageEvent| Text(event.url()))
    }
    fn storageArea(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Subclass(|_: &StorageEvent| ())?;
        Ok(self.ObjectMember(STORAGE_EVENT_STORAGE_AREA))
    }
    // storage_event.cc:85-103
    #[allow(clippy::too_many_arguments)]
    fn initStorageEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        key: Option<DOMString>,
        old_value: Option<DOMString>,
        new_value: Option<DOMString>,
        url: DOMString,
        storage_area: Option<HostObjectRef>,
    ) -> IDLResult<()> {
        let initialized = self.SubclassMut(|event: &mut StorageEvent| {
            event.initStorageEvent(
                &kind.ToText(),
                bubbles,
                cancelable,
                key.map(|key| key.ToText()),
                old_value.map(|value| value.ToText()),
                new_value.map(|value| value.ToText()),
                url.ToText(),
            )
        })?;
        if initialized {
            self.SetObjectMember(
                HostObjectRef { id: self.receiver },
                STORAGE_EVENT_STORAGE_AREA,
                storage_area,
            );
        }
        Ok(())
    }
    // storage_event.cc:70-83 StorageEvent(type, StorageEventInit).
    fn Constructor(&mut self, kind: DOMString, init: idl::StorageEventInit) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let key = init.key.map(|key| key.ToText());
        let old_value = init.oldValue.map(|value| value.ToText());
        let new_value = init.newValue.map(|value| value.ToText());
        let url = init.url.ToText();
        let event = WithEventClock(&*self.host, |clock| {
            StorageEvent::WithInitializer(
                &kind.ToText(),
                &event_init,
                key,
                old_value,
                new_value,
                url,
                clock,
            )
        });
        let object = self.BindPlain(EventRef::new(event));
        if init.storageArea.is_some() {
            self.SetObjectMember(object, STORAGE_EVENT_STORAGE_AREA, init.storageArea);
        }
        Ok(object)
    }
}

// cpp: third_party/blink/renderer/modules/websockets/close_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::CloseEventImpl for ScriptEventBinding<'_, H> {
    fn wasClean(&self) -> IDLResult<bool> {
        self.Subclass(CloseEvent::wasClean)
    }
    fn code(&self) -> IDLResult<u16> {
        self.Subclass(CloseEvent::code)
    }
    fn reason(&self) -> IDLResult<DOMString> {
        self.Subclass(|event: &CloseEvent| Text(event.reason()))
    }
    // close_event.cc:9-18
    fn Constructor(&mut self, kind: DOMString, init: idl::CloseEventInit) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let reason = init.reason.map(|reason| reason.ToText());
        let (was_clean, code) = (init.wasClean, init.code);
        let event = WithEventClock(&*self.host, |clock| {
            CloseEvent::WithInitializer(&kind.ToText(), &event_init, was_clean, code, reason, clock)
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/before_unload_event.h:47-50
impl<H: EventBindingHost + ?Sized> idl::BeforeUnloadEventImpl for ScriptEventBinding<'_, H> {
    fn returnValue(&self) -> IDLResult<DOMString> {
        self.Subclass(|event: &BeforeUnloadEvent| Text(event.returnValue()))
    }
    fn setReturnValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SubclassMut(|event: &mut BeforeUnloadEvent| event.setReturnValue(value.ToText()))
    }
}

// cpp: third_party/blink/renderer/core/events/command_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::CommandEventImpl for ScriptEventBinding<'_, H> {
    // command_event.cc source(): the source retargeted against the current
    // target's TreeScope.
    fn source(&self) -> IDLResult<Option<HostObjectRef>> {
        let targets = self.Targets();
        self.Subclass(|event: &CommandEvent| Self::NodeValue(event.source(&targets)))
    }
    fn command(&self) -> IDLResult<DOMString> {
        self.Subclass(|event: &CommandEvent| Text(event.command()))
    }
    // command_event.cc CommandEvent(type, CommandEventInit).
    fn Constructor(&mut self, kind: DOMString, init: idl::CommandEventInit) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let command = init.command.ToText();
        let source = init.source.map(HostValue::Object);
        let source = ScriptEventTarget(&*self.host, source.as_ref());
        let event = WithEventClock(&*self.host, |clock| {
            CommandEvent::WithInitializer(
                &kind.ToText(),
                &event_init,
                &command,
                source,
                foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled(),
                clock,
            )
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
}

// cpp: third_party/blink/renderer/core/events/security_policy_violation_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::SecurityPolicyViolationEventImpl
    for ScriptEventBinding<'_, H>
{
    fn documentURI(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(&data.document_uri))
    }
    fn referrer(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(data.referrer.as_deref().unwrap_or("")))
    }
    fn blockedURI(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(&data.blocked_uri))
    }
    fn violatedDirective(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(&data.violated_directive))
    }
    fn effectiveDirective(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(&data.effective_directive))
    }
    fn originalPolicy(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(&data.original_policy))
    }
    // security_policy_violation_event.cc disposition().
    fn disposition(&self) -> IDLResult<idl::SecurityPolicyViolationEventDisposition> {
        self.Violation(|data| match data.disposition() {
            "report" => idl::SecurityPolicyViolationEventDisposition::Report,
            _ => idl::SecurityPolicyViolationEventDisposition::Enforce,
        })
    }
    fn sourceFile(&self) -> IDLResult<DOMString> {
        self.Violation(|data| Text(data.sourceFile()))
    }
    fn statusCode(&self) -> IDLResult<u16> {
        self.Violation(|data| data.statusCode())
    }
    fn lineNumber(&self) -> IDLResult<i32> {
        self.Violation(|data| data.lineNumber())
    }
    fn columnNumber(&self) -> IDLResult<i32> {
        self.Violation(|data| data.columnNumber())
    }
    fn sample(&self) -> IDLResult<DOMString> {
        self.Violation(|data| DOMString::Units(data.sample.clone().into()))
    }
    // security_policy_violation_event.cc:33-36 SecurityPolicyViolationEvent(type).
    fn Constructor(&mut self, kind: DOMString) -> IDLResult<HostObjectRef> {
        let event = WithEventClock(&*self.host, |clock| {
            SecurityPolicyViolationEvent::FromInit(
                &kind.ToText(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                false,
                String::new(),
                0,
                0,
                0,
                Vec::new(),
                clock,
            )
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
    // security_policy_violation_event.cc:38-75 SecurityPolicyViolationEvent(
    // type, SecurityPolicyViolationEventInit).
    fn Constructor_1(
        &mut self,
        kind: DOMString,
        init: idl::SecurityPolicyViolationEventInit,
    ) -> IDLResult<HostObjectRef> {
        let report = matches!(init.disposition, idl::SecurityPolicyViolationEventDisposition::Report);
        let sample = Units(&init.sample).to_vec();
        let event = WithEventClock(&*self.host, |clock| {
            SecurityPolicyViolationEvent::FromInit(
                &kind.ToText(),
                init.documentURI.ToText(),
                init.referrer.ToText(),
                init.blockedURI.ToText(),
                init.violatedDirective.ToText(),
                init.effectiveDirective.ToText(),
                init.originalPolicy.ToText(),
                report,
                init.sourceFile.ToText(),
                init.lineNumber,
                init.columnNumber,
                init.statusCode,
                sample,
                clock,
            )
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
}

impl<H: EventBindingHost + ?Sized> ScriptEventBinding<'_, H> {
    fn Violation<T>(
        &self,
        read: impl FnOnce(&interaction::events::SecurityPolicyViolationEventData) -> T,
    ) -> IDLResult<T> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner
            .AsSecurityPolicyViolationEvent()
            .map(|event| read(event.data()))
            .ok_or(IDLException::NotImplemented)
    }
}

// cpp: third_party/blink/renderer/core/scroll/snap_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::SnapEventImpl for ScriptEventBinding<'_, H> {
    // snap_event.h snapTargetBlock(): retargeted (Event::Retarget).
    fn snapTargetBlock(&self) -> IDLResult<Option<HostObjectRef>> {
        let targets = self.Targets();
        let native = self.Native()?;
        let owner = native.borrow();
        let snap = owner.AsSnapEvent().ok_or(IDLException::NotImplemented)?;
        Ok(Self::NodeValue(snap.snapTargetBlock(&targets)))
    }
    fn snapTargetInline(&self) -> IDLResult<Option<HostObjectRef>> {
        let targets = self.Targets();
        let native = self.Native()?;
        let owner = native.borrow();
        let snap = owner.AsSnapEvent().ok_or(IDLException::NotImplemented)?;
        Ok(Self::NodeValue(snap.snapTargetInline(&targets)))
    }
}

// cpp: third_party/blink/renderer/core/view_transition/page_reveal_event.cc
impl<H: EventBindingHost + ?Sized> idl::PageRevealEventImpl for ScriptEventBinding<'_, H> {
    fn viewTransition(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Subclass(|_: &PageRevealEvent| ())?;
        Ok(self.ObjectMember(PAGE_EVENT_VIEW_TRANSITION))
    }
    // page_reveal_event.cc:20-25
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::PageRevealEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let event = WithEventClock(&*self.host, |clock| {
            PageRevealEvent::WithInitializer(&kind.ToText(), &event_init, clock)
        });
        let object = self.BindPlain(EventRef::new(event));
        if init.viewTransition.is_some() {
            self.SetObjectMember(object, PAGE_EVENT_VIEW_TRANSITION, init.viewTransition);
        }
        Ok(object)
    }
}

// cpp: third_party/blink/renderer/core/view_transition/page_swap_event.cc
impl<H: EventBindingHost + ?Sized> idl::PageSwapEventImpl for ScriptEventBinding<'_, H> {
    fn viewTransition(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Subclass(|_: &PageSwapEvent| ())?;
        Ok(self.ObjectMember(PAGE_EVENT_VIEW_TRANSITION))
    }
    fn activation(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Subclass(|_: &PageSwapEvent| ())?;
        Ok(self.ObjectMember(PAGE_SWAP_EVENT_ACTIVATION))
    }
    // page_swap_event.cc:73-78
    fn Constructor(&mut self, kind: DOMString, init: idl::PageSwapEventInit) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let event = WithEventClock(&*self.host, |clock| {
            PageSwapEvent::WithInitializer(&kind.ToText(), &event_init, clock)
        });
        let object = self.BindPlain(EventRef::new(event));
        if init.viewTransition.is_some() {
            self.SetObjectMember(object, PAGE_EVENT_VIEW_TRANSITION, init.viewTransition);
        }
        if init.activation.is_some() {
            self.SetObjectMember(object, PAGE_SWAP_EVENT_ACTIVATION, init.activation);
        }
        Ok(object)
    }
}

// cpp: third_party/blink/renderer/core/display_lock/content_visibility_auto_state_change_event.cc
impl<H: EventBindingHost + ?Sized> idl::ContentVisibilityAutoStateChangeEventImpl
    for ScriptEventBinding<'_, H>
{
    fn skipped(&self) -> IDLResult<bool> {
        self.Subclass(ContentVisibilityAutoStateChangeEvent::skipped)
    }
    // content_visibility_auto_state_change_event.cc:18-21
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::ContentVisibilityAutoStateChangeEventInit,
    ) -> IDLResult<HostObjectRef> {
        let event_init = EventInit(init.bubbles, init.cancelable, init.composed);
        let skipped = init.skipped;
        let event = WithEventClock(&*self.host, |clock| {
            ContentVisibilityAutoStateChangeEvent::WithInitializer(
                &kind.ToText(),
                &event_init,
                skipped,
                clock,
            )
        });
        Ok(self.BindPlain(EventRef::new(event)))
    }
}

/// Document::createEvent's EventFactory entries for the interfaces of this
/// module (the generated core EventFactory, event_interface_names.json5):
/// each `Create()` of an uninitialized Event of that interface. `None` for
/// any other name.
pub(crate) fn CreateUninitializedEvent<H: EventBindingHost + ?Sized>(
    host: &H,
    interface: &str,
) -> Option<EventRef> {
    WithEventClock(host, |clock| {
        Some(match interface {
            "BeforeUnloadEvent" => EventRef::new(BeforeUnloadEvent::Create(clock)),
            "CompositionEvent" => EventRef::new(CompositionEvent::Create(clock)),
            "DragEvent" => EventRef::new(DragEvent::Uninitialized(clock.Now())),
            "FocusEvent" => EventRef::new(interaction::events::FocusEvent::Create(clock)),
            "KeyboardEvent" => EventRef::new(KeyboardEvent::Create(clock)),
            "StorageEvent" => EventRef::new(StorageEvent::Create(clock)),
            "TextEvent" => EventRef::new(TextEvent::Create(clock)),
            _ => return None,
        })
    })
}
