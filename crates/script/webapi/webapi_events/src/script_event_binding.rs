//! Event, CustomEvent, UIEvent, MouseEvent and KeyboardEvent behind their
//! generated `<Name>Impl` traits (idl/event.idl, custom_event.idl,
//! ui_event.idl, mouse_event.idl, keyboard_event.idl). Every member reads
//! or updates the translated Blink Event of the wrapper
//! (`ScriptEventHost::NativeEvent`) and the realm's Event wrapper table
//! (`BoundEvents`); constructors read their `*Init` dictionaries through the
//! generated readers.
//!
//! InputEvent (input_event.idl) reads its DataTransfer and its target
//! ranges' StaticRanges through `EventBindingHost` (the Window store and
//! the DOM area's StaticRange wrappers). Not bound (build.rs):
//! UIEvent.pseudoTarget (runtime feature off).

use interaction::events::{
    AbstractViewRef, Event as NativeEvent, EventInit as NativeEventInit,
    EventModifierInit as NativeEventModifierInit, EventRef, FocusEvent,
    FocusEventInit as NativeFocusEventInit, InputDeviceCapabilitiesRef,
    MenuSourceType, MouseCoordinateContext, MouseEvent, MouseEventInit as NativeMouseEventInit,
    PointerEvent, PointerEventInit as NativePointerEventInit, SyntheticEventType, UIEvent,
    UIEventInit as NativeUIEventInit,
};
use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::EventBindingHost;
use crate::bound_events::EventPathTargets;
use crate::idl;
use crate::input_event::InitInputEventUIEvent;
use crate::script_event::{
    BindScriptEvent, EventViewValue, InitMouseEventOn, InitUIEventOn, MouseEventInitArguments,
    ScriptEventTarget, ScriptView, WithEventClock,
};

mod event_init_events;
pub use event_init_events::{
    CreateAnimationPlaybackEvent, CreateMediaQueryListEvent, CreateProgressEvent,
};

/// The receiver of one generated Event-family member: wrapper `receiver`
/// (0 for a constructor) of the realm `host`.
pub struct ScriptEventBinding<'a, H: EventBindingHost + ?Sized> {
    host: &'a mut H,
    receiver: HostObjectId,
}

impl<'a, H: EventBindingHost + ?Sized> ScriptEventBinding<'a, H> {
    pub fn new(host: &'a mut H, receiver: HostObjectId) -> Self {
        Self { host, receiver }
    }

    /// The translated Event of the receiver. The facade dispatches only to
    /// interfaces the receiver implements (`bindings::Implements`), so a
    /// miss declines instead of throwing from a non-[RaisesException]
    /// member.
    fn Native(&self) -> IDLResult<EventRef> {
        self.host
            .NativeEvent(self.receiver)
            .ok_or(IDLException::NotImplemented)
    }

    /// Event::initEvent (event.cc:115-138) plus the wrapper's stop flags,
    /// (a stopped Event can be dispatched again).
    fn InitEvent(&mut self, kind: &DOMString, bubbles: bool, cancelable: bool) -> IDLResult<()> {
        let mut events = self.host.BoundEvents().borrow_mut();
        let Some(bound) = events.RecordMut(self.receiver) else {
            return Err(IDLException::NotImplemented);
        };
        let native = &bound.native;
        if native.borrow().BaseEvent().IsBeingDispatched() {
            return Ok(());
        }
        native
            .borrow_mut()
            .BaseEventMut()
            .initEvent(kind.ToText(), bubbles, cancelable);
        bound.stop_propagation = false;
        bound.stop_immediate_propagation = false;
        Ok(())
    }

    /// Event.preventDefault / stopPropagation / stopImmediatePropagation
    /// (event.cc:242-259, event.h:209-216): the wrapper's stop flags and the
    /// source owner, updated before the author callback can reenter
    /// dispatch or default actions.
    fn EventMethod(&mut self, member: &str) -> IDLResult<()> {
        let mut events = self.host.BoundEvents().borrow_mut();
        let Some(bound) = events.RecordMut(self.receiver) else {
            return Err(IDLException::NotImplemented);
        };
        match member {
            "stopPropagation" => bound.stop_propagation = true,
            "stopImmediatePropagation" => {
                bound.stop_propagation = true;
                bound.stop_immediate_propagation = true;
            }
            _ => {}
        }
        let mut owner = bound.native.borrow_mut();
        let event = owner.BaseEventMut();
        match member {
            "preventDefault" => event.preventDefault(),
            "stopPropagation" => event.stopPropagation(),
            _ => event.stopImmediatePropagation(),
        }
        Ok(())
    }

    /// The Window of a `Window?` value (native_value_traits_impl.h:
    /// 1417-1437).
    fn View(&self, view: Option<HostObjectRef>, message: &str) -> IDLResult<Option<AbstractViewRef>> {
        let value = view.map(HostValue::Object);
        ScriptView(&*self.host, value.as_ref())
            .map_err(|()| IDLException::TypeError(message.into()))
    }

    fn Capabilities(
        &self,
        capabilities: Option<HostObjectRef>,
        message: &str,
    ) -> IDLResult<Option<InputDeviceCapabilitiesRef>> {
        match capabilities {
            None => Ok(None),
            Some(object) => self
                .host
                .CapabilitiesFromValue(&HostValue::Object(object))
                .map(Some)
                .ok_or_else(|| IDLException::TypeError(message.into())),
        }
    }

    /// The UIEventInit members (ui_event_init.idl, event_init.idl) as the
    /// native initializer (ui_event.cc:49-55).
    #[allow(clippy::too_many_arguments)]
    fn UIEventInit(
        &self,
        bubbles: bool,
        cancelable: bool,
        composed: bool,
        view: Option<HostObjectRef>,
        detail: i32,
        capabilities: Option<HostObjectRef>,
        interface: &str,
    ) -> IDLResult<NativeUIEventInit> {
        Ok(NativeUIEventInit {
            event_init: NativeEventInit {
                bubbles,
                cancelable,
                composed,
            },
            view: self.View(view, &format!("{interface} view requires a nullable Window"))?,
            detail,
            source_capabilities: self.Capabilities(
                capabilities,
                &format!("{interface} sourceCapabilities requires InputDeviceCapabilities"),
            )?,
        })
    }

    /// Binds a constructed Event and its view and capabilities wrappers.
    fn Bind(&mut self, event: EventRef, init: &NativeUIEventInit) -> HostObjectRef {
        let object = BindScriptEvent(&mut *self.host, event, init.view.as_ref());
        if let Some(capabilities) = init.source_capabilities.clone() {
            self.host.EventCapabilitiesValue(object.id, capabilities);
        }
        object
    }

    /// A projected wrapper value as an interface-typed IDL value. A value
    /// that is not a host object (a cross-realm WindowProxy) declines.
    fn ObjectValue(value: HostValue) -> IDLResult<Option<HostObjectRef>> {
        match value {
            HostValue::Object(object) => Ok(Some(object)),
            HostValue::Null(_) | HostValue::Undefined(_) => Ok(None),
            _ => Err(IDLException::NotImplemented),
        }
    }

    fn Bool(&self, read: impl FnOnce(&NativeEvent) -> bool) -> IDLResult<bool> {
        let native = self.Native()?;
        let owner = native.borrow();
        Ok(read(owner.BaseEvent()))
    }

    fn Mouse<T>(
        &self,
        read: impl FnOnce(&MouseEvent) -> T,
    ) -> IDLResult<T> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner.AsMouseEvent().map(read).ok_or(IDLException::NotImplemented)
    }

    fn Pointer<T>(&self, read: impl FnOnce(&PointerEvent) -> T) -> IDLResult<T> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner.AsPointerEvent().map(read).ok_or(IDLException::NotImplemented)
    }

    fn KeyState(&self, read: impl FnOnce(&interaction::events::UIEventWithKeyState) -> bool) -> IDLResult<bool> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner
            .AsUIEventWithKeyState()
            .map(read)
            .ok_or(IDLException::NotImplemented)
    }

    fn Keyboard<T>(
        &self,
        read: impl FnOnce(&interaction::events::KeyboardEvent) -> T,
    ) -> IDLResult<T> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner.AsKeyboardEvent().map(read).ok_or(IDLException::NotImplemented)
    }

    /// Whether this MouseEvent's type is mouseout or mouseleave.
    fn IsMouseLeaving(&self) -> IDLResult<bool> {
        let native = self.Native()?;
        let owner = native.borrow();
        if owner.AsMouseEvent().is_none() {
            return Err(IDLException::NotImplemented);
        }
        Ok(matches!(owner.BaseEvent().r#type(), "mouseout" | "mouseleave"))
    }

    fn Target(&self, current: bool) -> IDLResult<Option<HostObjectRef>> {
        let events = self.host.BoundEvents().borrow();
        let Some(bound) = events.Record(self.receiver) else {
            return Err(IDLException::NotImplemented);
        };
        Ok(if current {
            bound
                .dispatching
                .then_some(HostObjectRef {
                    id: bound.current_target,
                })
        } else {
            bound.Target().map(|id| HostObjectRef { id })
        })
    }
}

// cpp: third_party/blink/renderer/core/dom/events/event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::EventImpl for ScriptEventBinding<'_, H> {
    // Event::type()
    fn r#type(&self) -> IDLResult<DOMString> {
        let native = self.Native()?;
        let owner = native.borrow();
        Ok(DOMString::Text(owner.BaseEvent().r#type().into()))
    }
    // Event::target / currentTarget as the running listener sees them
    // (the wrapper record, as the facade's GetBoundEvent).
    fn target(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Target(false)
    }
    fn currentTarget(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Target(true)
    }
    fn eventPhase(&self) -> IDLResult<u16> {
        let events = self.host.BoundEvents().borrow();
        let Some(bound) = events.Record(self.receiver) else {
            return Err(IDLException::NotImplemented);
        };
        Ok(bound.phase as u8 as u16)
    }
    fn bubbles(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::bubbles)
    }
    fn cancelable(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::cancelable)
    }
    fn defaultPrevented(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::defaultPrevented)
    }
    fn composed(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::composed)
    }
    fn isTrusted(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::isTrusted)
    }
    // event.cc:376-394 Event::timeStamp(ScriptState): the creation time
    // (platform_time_stamp_, from the Event clock) as a DOMHighResTimeStamp
    // relative to the Window's performance time origin.
    fn timeStamp(&self) -> IDLResult<f64> {
        let native = self.Native()?;
        let context = self.host.TimeStampContext();
        let owner = native.borrow();
        Ok(owner.BaseEvent().timeStamp(context.as_deref()))
    }
    // event.h:218-221 srcElement() is target().
    fn srcElement(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Target(false)
    }
    // event.cc:140-150
    fn legacyReturnValue(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::legacyReturnValue)
    }
    // event.cc:152-164 (virtual on the most derived Event)
    fn setLegacyReturnValue(&mut self, value: bool) -> IDLResult<()> {
        let native = self.Native()?;
        native.borrow_mut().setLegacyReturnValue(value);
        Ok(())
    }
    // event.h:268-271 cancelBubble() is PropagationStopped().
    fn cancelBubble(&self) -> IDLResult<bool> {
        self.Bool(NativeEvent::cancelBubble)
    }
    // event.cc:396-399
    fn setCancelBubble(&mut self, value: bool) -> IDLResult<()> {
        if value {
            return self.EventMethod("stopPropagation");
        }
        Ok(())
    }
    // event.cc:326-374: empty outside dispatch.
    fn composedPath(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let events = self.host.BoundEvents().borrow();
        let Some(bound) = events.Record(self.receiver) else {
            return Err(IDLException::NotImplemented);
        };
        if !bound.dispatching {
            return Ok(Vec::new());
        }
        Ok(EventPathTargets(&bound.native, bound.current_target)
            .into_iter()
            .map(|id| HostObjectRef { id })
            .collect())
    }
    fn stopPropagation(&mut self) -> IDLResult<()> {
        self.EventMethod("stopPropagation")
    }
    fn stopImmediatePropagation(&mut self) -> IDLResult<()> {
        self.EventMethod("stopImmediatePropagation")
    }
    fn preventDefault(&mut self) -> IDLResult<()> {
        self.EventMethod("preventDefault")
    }
    fn initEvent(&mut self, kind: DOMString, bubbles: bool, cancelable: bool) -> IDLResult<()> {
        self.InitEvent(&kind, bubbles, cancelable)
    }
    // event.cc:58-66 Event::Create(type, EventInit)
    fn Constructor(&mut self, kind: DOMString, init: idl::EventInit) -> IDLResult<HostObjectRef> {
        let native_init = NativeEventInit {
            bubbles: init.bubbles,
            cancelable: init.cancelable,
            composed: init.composed,
        };
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = EventRef::new(NativeEvent::WithInitializer(kind.ToText(), &native_init, now));
        Ok(BindScriptEvent(&mut *self.host, event, None))
    }
}

// cpp: third_party/blink/renderer/core/dom/events/custom_event.cc. The
// interaction engine has no native CustomEvent: the Event is the base
// Event and the traced detail_ lives with the facade's wrapper state
// (`EventBindingHost::CustomEventDetail`).
impl<H: EventBindingHost + ?Sized> idl::CustomEventImpl for ScriptEventBinding<'_, H> {
    // custom_event.cc:67-72
    fn detail(&self) -> IDLResult<HostValue> {
        self.host
            .CustomEventDetail(self.receiver)
            .ok_or(IDLException::NotImplemented)
    }
    // custom_event.cc:57-65
    fn initCustomEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        detail: HostValue,
    ) -> IDLResult<()> {
        self.InitEvent(&kind, bubbles, cancelable)?;
        let native = self.Native()?;
        let dispatching = native.borrow().BaseEvent().IsBeingDispatched();
        if !dispatching {
            self.host.SetCustomEventDetail(self.receiver, detail);
        }
        Ok(())
    }
    // custom_event.cc:35-53
    fn Constructor(&mut self, kind: DOMString, init: idl::CustomEventInit) -> IDLResult<HostObjectRef> {
        let native_init = NativeEventInit {
            bubbles: init.bubbles,
            cancelable: init.cancelable,
            composed: init.composed,
        };
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = EventRef::new(NativeEvent::WithInitializer(kind.ToText(), &native_init, now));
        let object = BindScriptEvent(&mut *self.host, event, None);
        // A null or undefined detail leaves detail_ empty, read back as null.
        let detail = match init.detail {
            HostValue::Undefined(_) => HostValue::Null(javascript::javascript_runtime::JavaScriptNull),
            detail => detail,
        };
        self.host.SetCustomEventDetail(object.id, detail);
        Ok(object)
    }
}

// cpp: third_party/blink/renderer/core/events/ui_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::UIEventImpl for ScriptEventBinding<'_, H> {
    // ui_event.idl:26 (ProjectEventView)
    fn view(&self) -> IDLResult<Option<HostObjectRef>> {
        let native = self.Native()?;
        let view = {
            let owner = native.borrow();
            owner.AsUIEvent().ok_or(IDLException::NotImplemented)?.view()
        };
        let value = EventViewValue(&*self.host, self.receiver, view)
            .map_err(|_| IDLException::NotImplemented)?;
        Self::ObjectValue(value)
    }
    // ui_event.h:80
    fn detail(&self) -> IDLResult<i32> {
        let native = self.Native()?;
        let owner = native.borrow();
        Ok(owner.AsUIEvent().ok_or(IDLException::NotImplemented)?.detail())
    }
    // ui_event.h:81-83
    fn sourceCapabilities(&self) -> IDLResult<Option<HostObjectRef>> {
        let native = self.Native()?;
        let capabilities = {
            let owner = native.borrow();
            owner
                .AsUIEvent()
                .ok_or(IDLException::NotImplemented)?
                .sourceCapabilities()
        };
        match capabilities {
            None => Ok(None),
            Some(capabilities) => {
                Self::ObjectValue(self.host.EventCapabilitiesValue(self.receiver, capabilities))
            }
        }
    }
    // ui_event.cc:94-96, overridden by keyboard_event.cc and
    // mouse_event.cc (virtual which()).
    fn which(&self) -> IDLResult<u32> {
        let native = self.Native()?;
        let owner = native.borrow();
        if let Some(keyboard) = owner.AsKeyboardEvent() {
            return Ok(keyboard.which());
        }
        if let Some(mouse) = owner.AsMouseEvent() {
            return Ok(mouse.which());
        }
        Ok(owner.AsUIEvent().ok_or(IDLException::NotImplemented)?.which())
    }
    // ui_event.cc:68-84; InputEvent keeps its payload and range owners
    // (input_event.rs InitInputEventUIEvent).
    fn initUIEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        view: Option<HostObjectRef>,
        detail: i32,
    ) -> IDLResult<()> {
        let view = self.View(view, "UIEvent view requires a nullable Window")?;
        let input = self.Native()?.borrow().IsInputEvent();
        let result = if input {
            InitInputEventUIEvent(&mut *self.host, self.receiver, kind.ToText(), bubbles, cancelable, view, detail)
        } else {
            InitUIEventOn(&mut *self.host, self.receiver, kind.ToText(), bubbles, cancelable, view, detail)
        };
        result.map_err(|_| IDLException::NotImplemented)
    }
    // ui_event.cc:49-55 UIEvent::Create(type, UIEventInit)
    fn Constructor(&mut self, kind: DOMString, init: idl::UIEventInit) -> IDLResult<HostObjectRef> {
        let native_init = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "UIEvent",
        )?;
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = EventRef::new(UIEvent::WithInitializer(kind.ToText(), &native_init, now));
        Ok(self.Bind(event, &native_init))
    }
}

// cpp: third_party/blink/renderer/core/events/input_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::InputEventImpl for ScriptEventBinding<'_, H> {
    // input_event.h:89
    fn data(&self) -> IDLResult<Option<DOMString>> {
        let native = self.Native()?;
        let owner = native.borrow();
        let input = owner.AsInputEvent().ok_or(IDLException::NotImplemented)?;
        Ok(input.dataUTF16().map(DOMString::Units))
    }
    // input_event.h:93
    fn isComposing(&self) -> IDLResult<bool> {
        let native = self.Native()?;
        let owner = native.borrow();
        Ok(owner.AsInputEvent().ok_or(IDLException::NotImplemented)?.isComposing())
    }
    // input_event.cc:150-153
    fn inputType(&self) -> IDLResult<DOMString> {
        let native = self.Native()?;
        let owner = native.borrow();
        Ok(DOMString::Text(
            owner.AsInputEvent().ok_or(IDLException::NotImplemented)?.inputType().into(),
        ))
    }
    // input_event.h:91: the canonical DataTransfer wrapper.
    fn dataTransfer(&self) -> IDLResult<Option<HostObjectRef>> {
        let native = self.Native()?;
        let transfer = {
            let owner = native.borrow();
            owner.AsInputEvent().ok_or(IDLException::NotImplemented)?.dataTransfer()
        };
        match transfer {
            None => Ok(None),
            Some(transfer) => {
                Self::ObjectValue(self.host.EventDataTransferValue(self.receiver, transfer))
            }
        }
    }
    // input_event.cc:155-166: a new StaticRange of each target range.
    fn getTargetRanges(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let native = self.Native()?;
        let ranges = {
            let owner = native.borrow();
            owner
                .AsInputEvent()
                .ok_or(IDLException::NotImplemented)?
                .getTargetRanges()
        };
        let identity = self.host.Document().borrow().GetDocument().RootHandle().Identity();
        let mut result = Vec::with_capacity(ranges.len());
        for range in ranges {
            let Some(range) = range.Snapshot().filter(|range| range.document == identity) else {
                return Err(IDLException::TypeError(
                    "InputEvent range document is no longer accessible".into(),
                ));
            };
            result.push(self.host.StaticRangeValue(dom::DOMStaticRange {
                start: dom::DOMBoundaryPoint {
                    node_id: range.start_container,
                    offset: range.start_offset as usize,
                },
                end: dom::DOMBoundaryPoint {
                    node_id: range.end_container,
                    offset: range.end_offset as usize,
                },
            }));
        }
        Ok(result)
    }
    // input_event.cc:121-142 InputEvent::Create(type, InputEventInit)
    fn Constructor(&mut self, kind: DOMString, init: idl::InputEventInit) -> IDLResult<HostObjectRef> {
        let view = self.View(init.view, "InputEvent view requires a nullable Window")?;
        let source_capabilities = self.Capabilities(
            init.sourceCapabilities,
            "InputEvent sourceCapabilities requires InputDeviceCapabilities",
        )?;
        let data_transfer = match init.dataTransfer.flatten() {
            None => None,
            Some(object) => Some(
                self.host
                    .DataTransferFromValue(&HostValue::Object(object))
                    .ok_or_else(|| {
                        IDLException::TypeError("InputEvent dataTransfer requires a DataTransfer".into())
                    })?,
            ),
        };
        let mut target_ranges = Vec::with_capacity(init.targetRanges.len());
        for range in init.targetRanges {
            target_ranges.push(self.host.StaticRangeBoundaries(range).ok_or_else(|| {
                IDLException::TypeError("InputEvent targetRanges requires StaticRanges".into())
            })?);
        }
        let data = init.data.flatten().map(|data| match data.Units() {
            Some(units) => units,
            None => data.ToText().encode_utf16().collect::<Vec<_>>().into(),
        });
        let init = crate::input_event::ScriptInputEventInit {
            bubbles: init.bubbles,
            cancelable: init.cancelable,
            composed: init.composed,
            view,
            detail: init.detail,
            source_capabilities,
            input_type: init.inputType.ToText(),
            data,
            data_transfer,
            is_composing: init.isComposing,
            target_ranges,
        };
        crate::input_event::ConstructInputEvent(&mut *self.host, kind.ToText(), init)
            .map_err(IDLException::TypeError)
    }
}

// cpp: third_party/blink/renderer/core/events/mouse_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::MouseEventImpl for ScriptEventBinding<'_, H> {
    fn screenX(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::screenX)
    }
    fn screenY(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::screenY)
    }
    fn clientX(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::clientX)
    }
    fn clientY(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::clientY)
    }
    fn ctrlKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.ctrlKey())
    }
    fn shiftKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.shiftKey())
    }
    fn altKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.altKey())
    }
    fn metaKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.metaKey())
    }
    // mouse_event.h:111 `virtual int16_t button()`; pointer_event.h:58
    // overrides it with RawButton(), so a move-type PointerEvent keeps
    // WebPointerProperties::Button::kNoButton (-1).
    fn button(&self) -> IDLResult<i16> {
        let native = self.Native()?;
        let owner = native.borrow();
        if let Some(pointer) = owner.AsPointerEvent() {
            return Ok(pointer.button());
        }
        owner
            .AsMouseEvent()
            .map(MouseEvent::button)
            .ok_or(IDLException::NotImplemented)
    }
    fn buttons(&self) -> IDLResult<u16> {
        self.Mouse(MouseEvent::buttons)
    }
    // cpp: core/events/mouse_event.cc fromElement / toElement (MSIE
    // extensions): for mouseout / mouseleave the target is the node left
    // and the related target the node entered; otherwise the reverse.
    fn fromElement(&self) -> IDLResult<Option<HostObjectRef>> {
        if self.IsMouseLeaving()? {
            self.Target(false)
        } else {
            self.relatedTarget()
        }
    }
    fn toElement(&self) -> IDLResult<Option<HostObjectRef>> {
        if self.IsMouseLeaving()? {
            self.relatedTarget()
        } else {
            self.Target(false)
        }
    }
    // Node targets only, as `ScriptUIEventMember`.
    fn relatedTarget(&self) -> IDLResult<Option<HostObjectRef>> {
        self.Mouse(|mouse| {
            mouse
                .relatedTarget()
                .and_then(|target| target.ToNode().map(|node| node.Id()))
                .map(|id| HostObjectRef { id })
        })
    }
    fn pageX(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::pageX)
    }
    fn pageY(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::pageY)
    }
    fn x(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::x)
    }
    fn y(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::y)
    }
    fn offsetX(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::offsetX)
    }
    fn offsetY(&self) -> IDLResult<f64> {
        self.Mouse(MouseEvent::offsetY)
    }
    fn movementX(&self) -> IDLResult<i32> {
        self.Mouse(MouseEvent::movementX)
    }
    fn movementY(&self) -> IDLResult<i32> {
        self.Mouse(MouseEvent::movementY)
    }
    fn layerX(&self) -> IDLResult<i32> {
        self.Mouse(MouseEvent::layerX)
    }
    fn layerY(&self) -> IDLResult<i32> {
        self.Mouse(MouseEvent::layerY)
    }
    // ui_event_with_key_state.cc getModifierState
    fn getModifierState(&mut self, key: DOMString) -> IDLResult<bool> {
        let key = key.ToText();
        self.KeyState(|keys| keys.getModifierState(&key))
    }
    // mouse_event.cc:218-247
    #[allow(clippy::too_many_arguments)]
    fn initMouseEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        view: Option<HostObjectRef>,
        detail: i32,
        screen_x: i32,
        screen_y: i32,
        client_x: i32,
        client_y: i32,
        ctrl_key: bool,
        alt_key: bool,
        shift_key: bool,
        meta_key: bool,
        button: u16,
        related_target: Option<HostObjectRef>,
    ) -> IDLResult<()> {
        let view = self.View(view, "MouseEvent view requires a nullable Window")?;
        let related = related_target.map(HostValue::Object);
        let related_target = ScriptEventTarget(&*self.host, related.as_ref());
        let arguments = MouseEventInitArguments {
            kind: kind.ToText(),
            bubbles,
            cancelable,
            view,
            detail,
            screen_x,
            screen_y,
            client_x,
            client_y,
            ctrl_key,
            alt_key,
            shift_key,
            meta_key,
            // MouseEvent::initMouseEvent stores the IDL unsigned short in
            // its short button_.
            button: button as i16,
            related_target,
        };
        InitMouseEventOn(&mut *self.host, self.receiver, arguments)
            .map_err(|_| IDLException::NotImplemented)
    }
    // mouse_event.cc:140-180 MouseEvent::Create(type, MouseEventInit)
    fn Constructor(&mut self, kind: DOMString, init: idl::MouseEventInit) -> IDLResult<HostObjectRef> {
        let ui = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "MouseEvent",
        )?;
        let related = init.relatedTarget.map(HostValue::Object);
        let native_init = NativeMouseEventInit {
            event_modifier_init: NativeEventModifierInit {
                ui_event_init: ui.clone(),
                ctrl_key: init.ctrlKey,
                shift_key: init.shiftKey,
                alt_key: init.altKey,
                meta_key: init.metaKey,
                modifier_alt_graph: init.modifierAltGraph,
                modifier_caps_lock: init.modifierCapsLock,
                modifier_fn: init.modifierFn,
                modifier_num_lock: init.modifierNumLock,
                modifier_scroll_lock: init.modifierScrollLock,
                modifier_symbol: init.modifierSymbol,
            },
            screen_x: init.screenX,
            screen_y: init.screenY,
            client_x: init.clientX,
            client_y: init.clientY,
            button: init.button,
            buttons: init.buttons,
            movement_x: init.movementX,
            movement_y: init.movementY,
            related_target: ScriptEventTarget(&*self.host, related.as_ref()),
            ..Default::default()
        };
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = EventRef::new(MouseEvent::new(
            kind.ToText(),
            &native_init,
            now,
            SyntheticEventType::kRealOrIndistinguishable,
            MenuSourceType::kNone,
            None,
            MouseCoordinateContext::default(),
        ));
        Ok(self.Bind(event, &ui))
    }
}

// cpp: third_party/blink/renderer/core/events/pointer_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::PointerEventImpl for ScriptEventBinding<'_, H> {
    // pointer_event.cc:201-205 pointerIdForBindings.
    fn pointerIdForBindings(&self) -> IDLResult<i32> {
        self.Pointer(PointerEvent::pointerIdForBindings)
    }
    // pointer_event.h:46-56
    fn width(&self) -> IDLResult<f64> {
        self.Pointer(PointerEvent::width)
    }
    fn height(&self) -> IDLResult<f64> {
        self.Pointer(PointerEvent::height)
    }
    fn pressure(&self) -> IDLResult<f32> {
        self.Pointer(PointerEvent::pressure)
    }
    fn tiltX(&self) -> IDLResult<i32> {
        self.Pointer(PointerEvent::tiltX)
    }
    fn tiltY(&self) -> IDLResult<i32> {
        self.Pointer(PointerEvent::tiltY)
    }
    fn azimuthAngle(&self) -> IDLResult<f64> {
        self.Pointer(PointerEvent::azimuthAngle)
    }
    fn altitudeAngle(&self) -> IDLResult<f64> {
        self.Pointer(PointerEvent::altitudeAngle)
    }
    fn tangentialPressure(&self) -> IDLResult<f32> {
        self.Pointer(PointerEvent::tangentialPressure)
    }
    fn twist(&self) -> IDLResult<i32> {
        self.Pointer(PointerEvent::twist)
    }
    fn pointerType(&self) -> IDLResult<DOMString> {
        self.Pointer(|pointer| DOMString::Text(pointer.pointerType().into()))
    }
    fn isPrimary(&self) -> IDLResult<bool> {
        self.Pointer(PointerEvent::isPrimary)
    }
    // pointer_event.h:111
    fn persistentDeviceId(&self) -> IDLResult<i32> {
        self.Pointer(PointerEvent::persistentDeviceId)
    }
    // pointer_event.h:22-34 PointerEvent::Create(type, PointerEventInit):
    // the MouseEventInit members as MouseEvent's constructor reads them,
    // then the pointer members (IDL defaults count as present,
    // pointer_event_init.idl). The coalescedEvents / predictedEvents
    // members name script PointerEvent wrappers, whose PointerEventRef
    // owners the wrapper table does not hold; they stay empty.
    fn Constructor(&mut self, kind: DOMString, init: idl::PointerEventInit) -> IDLResult<HostObjectRef> {
        let ui = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "PointerEvent",
        )?;
        let related = init.relatedTarget.map(HostValue::Object);
        let mouse_event_init = NativeMouseEventInit {
            event_modifier_init: NativeEventModifierInit {
                ui_event_init: ui.clone(),
                ctrl_key: init.ctrlKey,
                shift_key: init.shiftKey,
                alt_key: init.altKey,
                meta_key: init.metaKey,
                modifier_alt_graph: init.modifierAltGraph,
                modifier_caps_lock: init.modifierCapsLock,
                modifier_fn: init.modifierFn,
                modifier_num_lock: init.modifierNumLock,
                modifier_scroll_lock: init.modifierScrollLock,
                modifier_symbol: init.modifierSymbol,
            },
            screen_x: init.screenX,
            screen_y: init.screenY,
            client_x: init.clientX,
            client_y: init.clientY,
            button: init.button,
            buttons: init.buttons,
            movement_x: init.movementX,
            movement_y: init.movementY,
            related_target: ScriptEventTarget(&*self.host, related.as_ref()),
            ..Default::default()
        };
        let native_init = NativePointerEventInit {
            mouse_event_init,
            pointer_id: Some(init.pointerId),
            width: Some(init.width),
            height: Some(init.height),
            pressure: Some(init.pressure),
            tilt_x: init.tiltX,
            tilt_y: init.tiltY,
            azimuth_angle: init.azimuthAngle,
            altitude_angle: init.altitudeAngle,
            tangential_pressure: Some(init.tangentialPressure),
            twist: Some(init.twist),
            pointer_type: Some(init.pointerType.ToText()),
            is_primary: Some(init.isPrimary),
            persistent_device_id: Some(init.persistentDeviceId),
            coalesced_events: Some(Vec::new()),
            predicted_events: Some(Vec::new()),
        };
        let now = WithEventClock(&*self.host, |clock| clock.Now());
        let event = EventRef::new(PointerEvent::new(
            kind.ToText(),
            &native_init,
            now,
            SyntheticEventType::kRealOrIndistinguishable,
            MenuSourceType::kNone,
            false,
            MouseCoordinateContext::default(),
        ));
        Ok(self.Bind(event, &ui))
    }
}

// cpp: third_party/blink/renderer/core/events/focus_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::FocusEventImpl for ScriptEventBinding<'_, H> {
    // focus_event.h:67: the related target as EventPath retargeted it for
    // the current listener (EventPath::AdjustForRelatedTarget through
    // FocusEvent::DispatchEvent, focus_event.cc:74-77). Node targets only,
    // as MouseEvent.relatedTarget.
    fn relatedTarget(&self) -> IDLResult<Option<HostObjectRef>> {
        let native = self.Native()?;
        let owner = native.borrow();
        if !owner.IsFocusEvent() {
            return Err(IDLException::NotImplemented);
        }
        Ok(owner
            .relatedTarget()
            .and_then(|target| target.ToNode().map(|node| node.Id()))
            .map(|id| HostObjectRef { id }))
    }
    // focus_event.cc:62-67 FocusEvent(type, FocusEventInit).
    fn Constructor(&mut self, kind: DOMString, init: idl::FocusEventInit) -> IDLResult<HostObjectRef> {
        let ui = self.UIEventInit(
            init.bubbles,
            init.cancelable,
            init.composed,
            init.view,
            init.detail,
            init.sourceCapabilities,
            "FocusEvent",
        )?;
        let related = init.relatedTarget.map(HostValue::Object);
        let native_init = NativeFocusEventInit {
            ui_event_init: ui.clone(),
            related_target: ScriptEventTarget(&*self.host, related.as_ref()),
        };
        let event = WithEventClock(&*self.host, |clock| {
            FocusEvent::WithInitializer(kind.ToText(), &native_init, clock)
        });
        Ok(self.Bind(EventRef::new(event), &ui))
    }
}

// cpp: third_party/blink/renderer/core/events/keyboard_event.{h,cc}
// (the copied subset: attributes, constants, getModifierState).
impl<H: EventBindingHost + ?Sized> idl::KeyboardEventImpl for ScriptEventBinding<'_, H> {
    fn key(&self) -> IDLResult<DOMString> {
        self.Keyboard(|keyboard| DOMString::Text(keyboard.key().into()))
    }
    fn code(&self) -> IDLResult<DOMString> {
        self.Keyboard(|keyboard| DOMString::Text(keyboard.code().into()))
    }
    fn location(&self) -> IDLResult<u32> {
        self.Keyboard(|keyboard| keyboard.location())
    }
    fn ctrlKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.ctrlKey())
    }
    fn shiftKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.shiftKey())
    }
    fn altKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.altKey())
    }
    fn metaKey(&self) -> IDLResult<bool> {
        self.KeyState(|keys| keys.metaKey())
    }
    fn repeat(&self) -> IDLResult<bool> {
        self.Keyboard(|keyboard| keyboard.repeat())
    }
    fn isComposing(&self) -> IDLResult<bool> {
        self.Keyboard(|keyboard| keyboard.isComposing())
    }
    fn charCode(&self) -> IDLResult<i32> {
        self.Keyboard(|keyboard| keyboard.charCode())
    }
    fn keyCode(&self) -> IDLResult<i32> {
        self.Keyboard(|keyboard| keyboard.keyCode())
    }
    fn getModifierState(&mut self, key: DOMString) -> IDLResult<bool> {
        let key = key.ToText();
        self.KeyState(|keys| keys.getModifierState(&key))
    }
}
