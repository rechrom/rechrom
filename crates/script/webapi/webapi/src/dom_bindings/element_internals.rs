//! Handoffs to the HTML area's ElementInternals / CustomStateSet routing
//! (`webapi_html::internals_bindings`) over the Window store, with this
//! realm's labels collection, mutation emitter and the DOM area's
//! exception mapping.
use super::*;
use webapi_html::internals_bindings::{InternalsArea, InternalsServices};

/// A DOM engine exception as an IDL exception (the DOM area's names).
fn IDLDOMException(error: &dom::error::DOMException) -> webapi_bindings::idl::IDLException {
    match webapi_dom::dom_exception::DOMExceptionName(error.kind) {
        Some(name) => webapi_bindings::idl::IDLException::DOMException {
            name: name.into(),
            message: error.message.into(),
        },
        None => webapi_bindings::idl::IDLException::TypeError(error.message.into()),
    }
}

impl DOMJavaScriptBindings {
    pub(super) fn InternalsArea(&self) -> InternalsArea<'_, window_store::WindowWrapperStore> {
        InternalsArea {
            document: &self.document,
            store: &self.native_store,
            internals: &self.element_internals,
            validity_states: &self.validity_states,
        }
    }

    pub(super) fn ElementInternalsImplements(&self, receiver: HostObjectId, interface: &str) -> Option<bool> {
        self.InternalsArea().Implements(receiver, interface)
    }

    pub(super) fn InternalsTarget(&self, receiver: HostObjectId) -> Option<HostObjectId> {
        self.InternalsArea().InternalsTarget(receiver)
    }

    pub(super) fn AttachInternals(&self, element: HostObjectId) -> HostResult {
        self.InternalsArea().AttachInternals(element, &webapi_dom::dom_exception::ThrowDOMException)
    }

    pub(super) fn DispatchElementInternalsMember(&mut self, receiver: HostObjectId, operation: IDLOperation, member: &str, arguments: &[HostValue]) -> Option<HostResult> {
        let (emit, store) = (self.emit_mutation.clone(), self.native_store.clone());
        let services = InternalsServices {
            labels: &|target| self.collection(target, "labels", ""),
            form_validation_state: &self.form_validation_state,
            emit: &mut |mutation| (emit.borrow_mut())(mutation),
            throw_dom_exception: &webapi_dom::dom_exception::ThrowDOMException,
            dom_exception: &IDLDOMException,
            form_value: &|value| store.ElementInternalsValue(value),
        };
        self.InternalsArea().Dispatch(services, receiver, operation, member, arguments)
    }
}
