//! FormDataEvent behind its generated `FormDataEventImpl`
//! (idl/form_data_event.idl, form_data_event_init.idl): Chromium
//! core/html/forms/form_data_event.cc:14-42 over interaction's translated
//! FormDataEvent. It binds here, beside FormData, because its FormData
//! member brand-checks against this area's FormData interface.
//!
//! Receivers are Event wrappers of the Window's store: the trusted
//! `formdata` event form submission dispatches and script-constructed
//! ones. `form_data_` is traced from the event wrapper
//! (FormDataEvent::Trace). The inherited Event members stay the events
//! area's.

use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::dispatch::core::dom::events::event::{EventInit, EventRef};
use interaction::dispatch::core::events::form_data_event::FormDataEvent;
use interaction::dispatch::core::fileapi::form_data_object::FormDataObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostObjectTraceChange, HostResult, HostValue,
};
use std::rc::Rc;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// One generated FormDataEvent member on Event wrapper `receiver` (0 for
/// the constructor).
pub struct FormDataEventBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub receiver: u64,
}

impl FormDataEventBinding<'_> {
    /// The FormData's wrapper, referenced from Event wrapper `event`.
    fn Traced(&self, event: u64, data: Rc<FormDataObject>) -> HostObjectRef {
        let id = self.store.EnsureObject(data.clone());
        self.store.Trace(data);
        self.store.PublishChange(HostObjectTraceChange::Reference {
            owner: event,
            slot: 0,
            target: Some(id),
        });
        HostObjectRef { id }
    }
}

// cpp: third_party/blink/renderer/core/html/forms/form_data_event.cc
impl crate::idl::FormDataEventImpl for FormDataEventBinding<'_> {
    /// form_data_event.cc:20-22,28-37 FormDataEvent::Create(type,
    /// event_init): the bindings guarantee the required formData.
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: crate::idl::FormDataEventInit,
    ) -> IDLResult<HostObjectRef> {
        let data = NativeFromValue::<FormDataObject>(self.store, &HostValue::Object(init.formData))
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to construct 'FormDataEvent': member formData is not of type FormData."
                        .into(),
                )
            })?;
        let clock = self
            .store
            .Clock()
            .ok_or_else(|| IDLException::TypeError("Illegal constructor".into()))?;
        let event = EventRef::new(FormDataEvent::WithType(
            &kind.ToText(),
            EventInit {
                bubbles: init.bubbles,
                cancelable: init.cancelable,
                composed: init.composed,
            },
            data.clone(),
            clock.as_ref(),
        ));
        let id = self.store.BindConstructedEvent(&event);
        self.Traced(id, data);
        Ok(HostObjectRef { id })
    }
    /// `readonly attribute FormData formData` (FormDataEvent::formData).
    fn formData(&self) -> IDLResult<HostObjectRef> {
        let data = self
            .store
            .BoundEvent(self.receiver)
            .and_then(|event| event.borrow().AsFormDataEvent().map(|event| event.formData()))
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        Ok(self.Traced(self.receiver, data))
    }
}

/// Dispatch one generated FormDataEvent member.
pub fn DispatchFormDataEvent(
    store: &dyn FetchBindingsHost,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchFormDataEvent(
        &mut FormDataEventBinding { store, receiver },
        operation,
        member,
        arguments,
    )
}
