//! PointerEvent (idl/pointer_event.idl, pointer_event_init.idl) behind its
//! generated `PointerEventImpl`, over the translated Blink PointerEvent
//! (core/events/pointer_event.{h,cc}). The trusted PointerEvents are the
//! ones PointerEventManager dispatches (pointerover / pointerdown /
//! pointermove / pointerup / click / ...); their wrappers take the
//! PointerEvent wrapper type (`realm_events::RealmEvents::
//! EventInterfaceName`). The MouseEvent coordinates a PointerEvent
//! overrides are answered by `MouseEventImpl` (`Coordinate`).

use interaction::events::{
    EventModifierInit as NativeEventModifierInit, EventRef, MenuSourceType,
    MouseCoordinateContext, MouseEventInit as NativeMouseEventInit, PointerEvent,
    PointerEventInit as NativePointerEventInit, PointerEventRef, SyntheticEventType,
};
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use super::ScriptEventBinding;
use crate::bindings::EventBindingHost;
use crate::idl;
use crate::script_event::{ScriptEventTarget, WithEventClock};

impl<H: EventBindingHost + ?Sized> ScriptEventBinding<'_, H> {
    /// `read` of the receiver's translated PointerEvent.
    fn PointerRead<T>(&self, read: impl FnOnce(&PointerEvent) -> T) -> IDLResult<T> {
        let native = self.Native()?;
        let owner = native.borrow();
        owner
            .AsPointerEvent()
            .map(read)
            .ok_or(IDLException::NotImplemented)
    }

    /// The wrappers of a coalesced / predicted list (pointer_event.cc:
    /// 155-161): each entry is the retained PointerEvent owner, bound to
    /// one wrapper per Event identity (`BoundEvents::BindNative`).
    fn BindPointerEvents(&mut self, events: Vec<PointerEventRef>) -> Vec<HostObjectRef> {
        events
            .into_iter()
            .map(|event| HostObjectRef {
                id: self.host.BindEvent(EventRef::FromShared(event)),
            })
            .collect()
    }

    /// The PointerEvents of a `sequence<PointerEvent>` PointerEventInit
    /// member (pointer_event.cc:63-71 retains the same owners).
    fn PointerEventsOf(
        &self,
        wrappers: Vec<HostObjectRef>,
        member: &str,
    ) -> IDLResult<Vec<PointerEventRef>> {
        wrappers
            .into_iter()
            .map(|wrapper| {
                self.host
                    .NativeEvent(wrapper.id)
                    .and_then(|event| event.Typed::<PointerEvent>())
                    .ok_or_else(|| {
                        IDLException::TypeError(format!(
                            "Failed to read the '{member}' property from 'PointerEventInit': \
                             The provided value is not of type 'PointerEvent'."
                        ))
                    })
            })
            .collect()
    }
}

// cpp: third_party/blink/renderer/core/events/pointer_event.{h,cc}
impl<H: EventBindingHost + ?Sized> idl::PointerEventImpl for ScriptEventBinding<'_, H> {
    // pointer_event.h:45; pointer_event.cc:201-205.
    fn pointerIdForBindings(&self) -> IDLResult<i32> {
        self.PointerRead(PointerEvent::pointerIdForBindings)
    }
    // pointer_event.h:46-56.
    fn width(&self) -> IDLResult<f64> {
        self.PointerRead(PointerEvent::width)
    }
    fn height(&self) -> IDLResult<f64> {
        self.PointerRead(PointerEvent::height)
    }
    fn pressure(&self) -> IDLResult<f32> {
        self.PointerRead(PointerEvent::pressure)
    }
    fn tiltX(&self) -> IDLResult<i32> {
        self.PointerRead(PointerEvent::tiltX)
    }
    fn tiltY(&self) -> IDLResult<i32> {
        self.PointerRead(PointerEvent::tiltY)
    }
    fn azimuthAngle(&self) -> IDLResult<f64> {
        self.PointerRead(PointerEvent::azimuthAngle)
    }
    fn altitudeAngle(&self) -> IDLResult<f64> {
        self.PointerRead(PointerEvent::altitudeAngle)
    }
    fn tangentialPressure(&self) -> IDLResult<f32> {
        self.PointerRead(PointerEvent::tangentialPressure)
    }
    fn twist(&self) -> IDLResult<i32> {
        self.PointerRead(PointerEvent::twist)
    }
    fn pointerType(&self) -> IDLResult<DOMString> {
        self.PointerRead(|event| DOMString::Text(event.pointerType().into()))
    }
    fn isPrimary(&self) -> IDLResult<bool> {
        self.PointerRead(PointerEvent::isPrimary)
    }
    // pointer_event.h:111-113.
    fn persistentDeviceId(&self) -> IDLResult<i32> {
        self.PointerRead(PointerEvent::persistentDeviceId)
    }
    // pointer_event.h:103-104; pointer_event.cc:155-161.
    fn getCoalescedEvents(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let events = self.PointerRead(PointerEvent::getCoalescedEvents)?;
        Ok(self.BindPointerEvents(events))
    }
    fn getPredictedEvents(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let events = self.PointerRead(PointerEvent::getPredictedEvents)?;
        Ok(self.BindPointerEvents(events))
    }
    // pointer_event.h:22-34 PointerEvent::Create(type, initializer) with its
    // defaults (kRealOrIndistinguishable, MenuSourceType::kNone, counted
    // as an interaction) over pointer_event.cc:19-98.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::PointerEventInit,
    ) -> IDLResult<HostObjectRef> {
        // pointer_event_init.idl's coalescedEvents / predictedEvents are not
        // generated (webidl_codegen binds one structured dictionary member),
        // so they take their IDL default, an empty sequence.
        let coalesced = Vec::new();
        let predicted = Vec::new();
        let (ui, mouse_event_init) = native_mouse_event_init!(self, init, "PointerEvent");
        // The generated dictionary applies the IDL defaults, so every member
        // with a default is present (pointer_event_init.rs).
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
            coalesced_events: Some(coalesced),
            predicted_events: Some(predicted),
        };
        let event = WithEventClock(&*self.host, |clock| {
            PointerEvent::Create(
                kind.ToText(),
                &native_init,
                clock,
                SyntheticEventType::kRealOrIndistinguishable,
                MenuSourceType::kNone,
                false,
                MouseCoordinateContext::default(),
            )
        });
        Ok(self.Bind(EventRef::new(event), &ui))
    }
}
