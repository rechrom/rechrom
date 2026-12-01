//! Routing of the generated ElementInternals and CustomStateSet
//! (`webapi_html::element_internals`) on the Window's store: the objects'
//! wrappers, HTMLElement.attachInternals and the host members that need
//! this facade's services (the target's ValidityState, labels, custom
//! state set, shadow root and constraint validation).
use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use webapi_html::element_internals::{
    ElementInternalsServices, NativeCustomStateSet, NativeElementInternals,
};

impl DOMJavaScriptBindings {
    fn ElementInternalsObject(&self, id: HostObjectId) -> Option<Rc<NativeElementInternals>> {
        self.native_store
            .NativeFromValue(&HostValue::Object(HostObjectRef { id }))
    }

    fn CustomStateSetObject(&self, id: HostObjectId) -> Option<Rc<NativeCustomStateSet>> {
        self.native_store
            .NativeFromValue(&HostValue::Object(HostObjectRef { id }))
    }

    /// Whether wrapper `receiver` implements ElementInternals /
    /// CustomStateSet (`None` for any other interface).
    pub(super) fn ElementInternalsImplements(
        &self,
        receiver: HostObjectId,
        interface: &str,
    ) -> Option<bool> {
        match interface {
            "ElementInternals" => Some(self.ElementInternalsObject(receiver).is_some()),
            "CustomStateSet" => Some(self.CustomStateSetObject(receiver).is_some()),
            _ => None,
        }
    }

    /// The target element of ElementInternals wrapper `receiver`.
    pub(super) fn InternalsTarget(&self, receiver: HostObjectId) -> Option<HostObjectId> {
        self.ElementInternalsObject(receiver).map(|internals| internals.target)
    }

    fn WrapNative(&self, native: Rc<dyn ScriptNativeObject>) -> HostResult {
        let id = self.native_store.EnsureObject(native);
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// HTMLElement::attachInternals (html_element.cc AttachInternals): the
    /// DOM owner's checks, then the element's one ElementInternals.
    pub(super) fn AttachInternals(&self, element: HostObjectId) -> HostResult {
        if let Err(error) = webapi_html::element_internals::AttachInternals(&self.document, element) {
            return webapi_dom::dom_exception::ThrowDOMException(&error);
        }
        self.WrapNative(self.element_internals.Internals(element))
    }

    /// A member of the generated ElementInternals or CustomStateSet on
    /// wrapper `receiver`. `None` when `receiver` is neither.
    pub(super) fn DispatchElementInternalsMember(
        &mut self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if let Some(states) = self.CustomStateSetObject(receiver) {
            return Some(
                webapi_html::element_internals::DispatchCustomStateSet(
                    &self.document,
                    &states,
                    operation,
                    member,
                    arguments,
                )
                .unwrap_or_else(Self::unhandled),
            );
        }
        let internals = self.ElementInternalsObject(receiver)?;
        let target = internals.target;
        // The host members (element_internals.cc).
        if operation == IDLOperation::Get {
            match member {
                // ElementInternals::states: the [SameObject] CustomStateSet.
                "states" => return Some(self.WrapNative(self.element_internals.States(target))),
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
                    return Some(Self::value(root));
                }
                "validity" | "labels" | "willValidate" | "validationMessage" => {
                    if let Err(error) =
                        webapi_html::element_internals::RequireFormAssociated(&self.document, target)
                    {
                        return Some(webapi_dom::dom_exception::ThrowDOMException(&error));
                    }
                    return Some(match member {
                        "validity" => self.ValidityStateFor(target),
                        "labels" => Self::value(HostValue::Object(self.collection(target, "labels", ""))),
                        _ => {
                            let emit = self.emit_mutation.clone();
                            webapi_html::form_validation::CallFormValidation(
                                &self.document,
                                &self.form_validation_state,
                                &mut |mutation| (emit.borrow_mut())(mutation),
                                target,
                                "__controlValidity",
                                &[HostValue::String(member.into())],
                            )
                        }
                    });
                }
                _ => {}
            }
        }
        let store = &self.native_store;
        let services = ElementInternalsServices {
            form_value: &|value| store.ElementInternalsValue(value),
            dom_exception: &|error| match webapi_dom::dom_exception::DOMExceptionName(error.kind) {
                Some(name) => webapi_bindings::idl::IDLException::DOMException {
                    name: name.into(),
                    message: error.message.into(),
                },
                None => webapi_bindings::idl::IDLException::TypeError(error.message.into()),
            },
        };
        Some(
            webapi_html::element_internals::DispatchElementInternals(
                &self.document,
                &services,
                &internals,
                operation,
                member,
                arguments,
            )
            .unwrap_or_else(Self::unhandled),
        )
    }
}
