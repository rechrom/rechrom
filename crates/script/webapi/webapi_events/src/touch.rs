//! Touch and TouchList (idl/touch.idl, touch_init.idl, touch_list.idl;
//! Blink core/input/touch.{h,cc}, touch_list.h) in the Window's wrapper
//! store, beside the DataTransfer family (`data_transfer`): a Touch wrapper
//! binds the translated `interaction::events::Touch` owner and a TouchList
//! wrapper the TouchList owner a TouchEvent holds (one wrapper per owner, so
//! `event.touches` returns the same object while the event keeps the list).
//! Their members run through `data_transfer::PrepareDataTransferMember`
//! (`DataTransferBinding`), the TouchList indexed getter through
//! `PrepareInputIndexedGet`; `new Touch(init)` is constructed by the events
//! area's bindings (`bindings::Dispatch`), which resolve the init's target
//! EventTarget.

use std::any::Any;
use std::rc::Rc;

use interaction::events::{EventTargetRef, TouchListRef, TouchRef};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use webapi_bindings::idl::{IDLException, IDLResult};

use crate::bindings::EventBindingHost;
use crate::bound_events::ToV8Identity;
use crate::data_transfer::{DataTransferBinding, WindowDataTransfer};
use crate::idl;

/// The native object of a Touch wrapper (touch.h).
pub struct NativeTouch(pub TouchRef);
/// The native object of a TouchList wrapper (touch_list.h).
pub struct NativeTouchList(pub TouchListRef);

impl ScriptNativeObject for NativeTouch {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Touch"
    }
}
impl ScriptNativeObject for NativeTouchList {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "TouchList"
    }
}

/// The wrapper of an EventTarget (a Node, or this realm's Window as 0).
fn TargetValue(target: &EventTargetRef) -> Option<HostObjectRef> {
    ToV8Identity(target).map(|id| HostObjectRef { id })
}

// cpp: third_party/blink/renderer/core/input/touch.h (attribute getters)
impl<S: WindowDataTransfer> idl::TouchImpl for DataTransferBinding<'_, S> {
    fn identifier(&self) -> IDLResult<i32> {
        Ok(self.Native::<NativeTouch>()?.0.identifier)
    }
    fn target(&self) -> IDLResult<HostObjectRef> {
        TargetValue(&self.Native::<NativeTouch>()?.0.target).ok_or(IDLException::NotImplemented)
    }
    fn screenX(&self) -> IDLResult<f64> {
        Ok(self.Native::<NativeTouch>()?.0.screenX())
    }
    fn screenY(&self) -> IDLResult<f64> {
        Ok(self.Native::<NativeTouch>()?.0.screenY())
    }
    fn clientX(&self) -> IDLResult<f64> {
        Ok(self.Native::<NativeTouch>()?.0.ClientX())
    }
    fn clientY(&self) -> IDLResult<f64> {
        Ok(self.Native::<NativeTouch>()?.0.clientY())
    }
    fn pageX(&self) -> IDLResult<f64> {
        Ok(self.Native::<NativeTouch>()?.0.pageX())
    }
    fn pageY(&self) -> IDLResult<f64> {
        Ok(self.Native::<NativeTouch>()?.0.pageY())
    }
    fn radiusX(&self) -> IDLResult<f32> {
        Ok(self.Native::<NativeTouch>()?.0.radius_x)
    }
    fn radiusY(&self) -> IDLResult<f32> {
        Ok(self.Native::<NativeTouch>()?.0.radius_y)
    }
    fn rotationAngle(&self) -> IDLResult<f32> {
        Ok(self.Native::<NativeTouch>()?.0.rotation_angle)
    }
    fn force(&self) -> IDLResult<f32> {
        Ok(self.Native::<NativeTouch>()?.0.force)
    }
    /// The store path never constructs (`new Touch` is `TouchConstructor`).
    fn Constructor(&mut self, _init: idl::TouchInit) -> IDLResult<HostObjectRef> {
        Err(IDLException::NotImplemented)
    }
}

// cpp: third_party/blink/renderer/core/input/touch_list.h
impl<S: WindowDataTransfer> idl::TouchListImpl for DataTransferBinding<'_, S> {
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Native::<NativeTouchList>()?.0.borrow().length() as u32)
    }
    /// touch_list.h item(): null past the end.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let list = self.Native::<NativeTouchList>()?;
        let touch = {
            let values = list.0.borrow();
            ((index as usize) < values.length()).then(|| values.item(index as usize))
        };
        Ok(touch.and_then(|touch| match self.store.InputTouchValue(touch) {
            HostValue::Object(object) => Some(object),
            HostValue::Retained(_, inner) => match *inner {
                HostValue::Object(object) => Some(object),
                _ => None,
            },
            _ => None,
        }))
    }
}

/// `new Touch(TouchInit)` (touch.idl [CallWith=Document] constructor): the
/// events area's bindings resolve the init's target. Only the constructor
/// is answered here; every attribute runs on the store
/// (`DataTransferBinding`).
pub struct TouchConstructor<'a, H: EventBindingHost + ?Sized> {
    pub host: &'a mut H,
}

impl<H: EventBindingHost + ?Sized> idl::TouchImpl for TouchConstructor<'_, H> {
    fn identifier(&self) -> IDLResult<i32> {
        Err(IDLException::NotImplemented)
    }
    fn target(&self) -> IDLResult<HostObjectRef> {
        Err(IDLException::NotImplemented)
    }
    fn screenX(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn screenY(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn clientX(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn clientY(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn pageX(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn pageY(&self) -> IDLResult<f64> {
        Err(IDLException::NotImplemented)
    }
    fn radiusX(&self) -> IDLResult<f32> {
        Err(IDLException::NotImplemented)
    }
    fn radiusY(&self) -> IDLResult<f32> {
        Err(IDLException::NotImplemented)
    }
    fn rotationAngle(&self) -> IDLResult<f32> {
        Err(IDLException::NotImplemented)
    }
    fn force(&self) -> IDLResult<f32> {
        Err(IDLException::NotImplemented)
    }
    // touch.cc:99-108 Touch(LocalFrame*, const TouchInit*).
    fn Constructor(&mut self, init: idl::TouchInit) -> IDLResult<HostObjectRef> {
        let target = self.host.ResolveEventTarget(init.target.id).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to construct 'Touch': Failed to read the 'target' property from 'TouchInit': The provided value is not of type 'EventTarget'.".into(),
            )
        })?;
        let touch = Rc::new(interaction::events::Touch::FromInit(
            target,
            init.identifier,
            (init.clientX, init.clientY),
            (init.screenX, init.screenY),
            (init.pageX, init.pageY),
            (init.radiusX, init.radiusY),
            init.rotationAngle,
            init.force,
        ));
        match self.host.TouchValue(touch) {
            HostValue::Object(object) => Ok(object),
            HostValue::Retained(_, inner) => match *inner {
                HostValue::Object(object) => Ok(object),
                _ => Err(IDLException::NotImplemented),
            },
            _ => Err(IDLException::NotImplemented),
        }
    }
}
