//! The routing of the generated ElementInternals, CustomStateSet and
//! ValidityState on the Window's native wrapper store: the objects'
//! wrappers, HTMLElement.attachInternals, ListedElement::validity and the
//! ElementInternals host members (the target's ValidityState, labels,
//! custom state set, shadow root and constraint validation;
//! element_internals.cc).
//!
//! [`InternalsArea`] is the realm's state of these objects, lent by the
//! facade with the store. [`InternalsServices`] are the facade's services
//! of one call: the live labels collection, the realm's mutation emitter,
//! the DOM area's exception mapping and the store's ControlValue reader.

use std::cell::RefCell;
use std::rc::Rc;

use dom::dom_mutation::DOMMutation;
use dom::element_internals::ElementInternalsValue;
use dom::DOM;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::{type_error, unhandled, value};
use webapi_bindings::idl::{IDLException, IDLOperation};
use webapi_bindings::wrapper_store::NativeObjectStore;

use crate::bindings::HTMLOperation;
use crate::element_internals::{
    ElementInternalsObjects, ElementInternalsServices, NativeCustomStateSet, NativeElementInternals,
};
use crate::validity_state::{NativeValidityState, ValidityStates};

/// The facade's services of one ElementInternals call.
pub struct InternalsServices<'a> {
    /// The element's live LabelsNodeList (the facade's collection table).
    pub labels: &'a dyn Fn(u64) -> HostObjectRef,
    /// Form validation's default-action state.
    pub form_validation_state: &'a interaction::input_type::DefaultActionState,
    /// The realm's mutation emitter.
    pub emit: &'a mut dyn FnMut(&DOMMutation),
    /// A DOM engine exception thrown to script.
    pub throw_dom_exception: &'a dyn Fn(&dom::error::DOMException) -> HostResult,
    /// The IDL exception of a DOM engine exception.
    pub dom_exception: &'a dyn Fn(&dom::error::DOMException) -> IDLException,
    /// A ControlValue argument (`ElementInternalsServices::form_value`).
    pub form_value: &'a dyn Fn(&HostValue) -> Option<Option<ElementInternalsValue>>,
}

/// The realm's ElementInternals / ValidityState objects, lent for one call.
pub struct InternalsArea<'a, S> {
    pub document: &'a Rc<RefCell<DOM>>,
    pub store: &'a S,
    pub internals: &'a ElementInternalsObjects,
    pub validity_states: &'a ValidityStates,
}

impl<S: NativeObjectStore<Native = dyn ScriptNativeObject>> InternalsArea<'_, S> {
    fn Native<T: std::any::Any>(&self, id: u64) -> Option<Rc<T>> {
        let object: Rc<dyn std::any::Any> = self.store.ScriptObject(id)?;
        object.downcast().ok()
    }

    fn Wrap(&self, native: Rc<dyn ScriptNativeObject>) -> HostResult {
        let id = self.store.EnsureObject(native);
        value(HostValue::Object(HostObjectRef { id }))
    }

    /// Whether wrapper `receiver` implements ElementInternals /
    /// CustomStateSet (`None` for any other interface).
    pub fn Implements(&self, receiver: u64, interface: &str) -> Option<bool> {
        match interface {
            "ElementInternals" => Some(self.Native::<NativeElementInternals>(receiver).is_some()),
            "CustomStateSet" => Some(self.Native::<NativeCustomStateSet>(receiver).is_some()),
            _ => None,
        }
    }

    /// The target element of ElementInternals wrapper `receiver`.
    pub fn InternalsTarget(&self, receiver: u64) -> Option<u64> {
        self.Native::<NativeElementInternals>(receiver).map(|internals| internals.target)
    }

    /// HTMLElement::attachInternals (html_element.cc AttachInternals): the
    /// DOM owner's checks, then the element's one ElementInternals.
    pub fn AttachInternals(
        &self,
        element: u64,
        throw_dom_exception: &dyn Fn(&dom::error::DOMException) -> HostResult,
    ) -> HostResult {
        if let Err(error) = crate::element_internals::AttachInternals(self.document, element) {
            return throw_dom_exception(&error);
        }
        self.Wrap(self.internals.Internals(element))
    }

    /// A member of the generated ElementInternals or CustomStateSet on
    /// wrapper `receiver`. `None` when `receiver` is neither.
    pub fn Dispatch(
        &self,
        services: InternalsServices<'_>,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if let Some(states) = self.Native::<NativeCustomStateSet>(receiver) {
            return Some(
                crate::element_internals::DispatchCustomStateSet(self.document, &states, operation, member, arguments)
                    .unwrap_or_else(unhandled),
            );
        }
        let internals = self.Native::<NativeElementInternals>(receiver)?;
        let target = internals.target;
        // The host members (element_internals.cc).
        if operation == IDLOperation::Get {
            match member {
                // ElementInternals::states: the [SameObject] CustomStateSet.
                "states" => return Some(self.Wrap(self.internals.States(target))),
                // ElementInternals::shadowRoot: the target's author shadow
                // root, open or closed (the DOM owner keeps no declarative
                // flag for IsAvailableToElementInternals).
                "shadowRoot" => {
                    let owner = self.document.borrow();
                    let d = owner.GetDocument();
                    let root = d
                        .FindNodeById(target)
                        .and_then(|index| d.ShadowRoot(index))
                        .map_or(HostValue::Null(JavaScriptNull), |root| {
                            HostValue::Object(HostObjectRef { id: d.Node(root).Id() })
                        });
                    return Some(value(root));
                }
                "validity" | "labels" | "willValidate" | "validationMessage" => {
                    if let Err(error) = crate::element_internals::RequireFormAssociated(self.document, target) {
                        return Some((services.throw_dom_exception)(&error));
                    }
                    return Some(match member {
                        "validity" => self.ValidityStateFor(target),
                        "labels" => value(HostValue::Object((services.labels)(target))),
                        _ => crate::form_validation::CallFormValidation(
                            self.document,
                            services.form_validation_state,
                            services.emit,
                            target,
                            "__controlValidity",
                            &[HostValue::String(member.into())],
                        ),
                    });
                }
                _ => {}
            }
        }
        let element_services = ElementInternalsServices {
            form_value: services.form_value,
            dom_exception: services.dom_exception,
        };
        Some(
            crate::element_internals::DispatchElementInternals(
                self.document,
                &element_services,
                &internals,
                operation,
                member,
                arguments,
            )
            .unwrap_or_else(unhandled),
        )
    }

    // ---- ValidityState (validity_state.h) ----

    /// Whether wrapper `receiver` is a ValidityState.
    pub fn IsValidityState(&self, receiver: u64) -> bool {
        self.Native::<NativeValidityState>(receiver).is_some()
    }

    /// ListedElement::validity / ElementInternals::validity of `control`:
    /// its one ValidityState wrapper.
    pub fn ValidityStateFor(&self, control: u64) -> HostResult {
        if !crate::form_validation::IsValidityControl(self.document, control) {
            return type_error("Illegal invocation");
        }
        self.Wrap(self.validity_states.For(control))
    }

    /// A member of the generated ValidityState on wrapper `receiver`: the
    /// flag read the facade runs on the control (its HTML operation).
    /// `None` when `receiver` is not a ValidityState; `Some(Err)` for a
    /// member it does not declare.
    pub fn ValidityStateOperation(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<Result<(u64, HTMLOperation), HostResult>> {
        let state = self.Native::<NativeValidityState>(receiver)?;
        Some(
            crate::validity_state::DispatchValidityState(&state, operation, member, arguments)
                .map(|operation| (state.control, operation))
                .ok_or_else(unhandled),
        )
    }
}
