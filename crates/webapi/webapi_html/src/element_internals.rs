//! Web IDL projection of the target-owned ElementInternals data (Blink
//! core/html/custom/element_internals.cc): the bootstrap's
//! `__internals*` host members on a form-associated custom element. The
//! DOM engine owns the form value, state, validity and custom states.

use dom::element_internals::ElementInternalsValue;
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::DOM;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::host_result::{type_error, value};

/// The services ElementInternals' members borrow from the facade.
pub struct ElementInternalsServices<'a> {
    /// The ElementInternals labels NodeList of the target (a live
    /// collection of the bindings).
    pub labels: &'a dyn Fn() -> HostValue,
    /// A form value / state argument: a string, a File or a FormData
    /// (`Some(None)` for null; `None` when not convertible).
    pub form_value: &'a dyn Fn(&HostValue) -> Option<Option<ElementInternalsValue>>,
    /// ExceptionState::ThrowDOMException of a DOM engine exception.
    pub throw: &'a dyn Fn(&dom::error::DOMException) -> HostResult,
}

/// One `__internals*` member on the target element wrapper `receiver`.
pub fn CallElementInternals(
    document: &Rc<RefCell<DOM>>,
    services: &ElementInternalsServices<'_>,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> HostResult {
    let mut owner = document.borrow_mut();
    let d = owner.GetDocumentMut();
    let Some(i) = d.FindNodeById(receiver) else {
        return type_error("Illegal invocation");
    };
    if member == "__internalsAttach" {
        return match d.AttachElementInternals(i) {
            Ok(()) => HostResult::default(),
            Err(error) => (services.throw)(&error),
        };
    }
    if !member.starts_with("__internalsState") && !d.ElementInternalsTargetIsFormAssociated(i) {
        return (services.throw)(&dom::error::DOMException {
            kind: dom::error::DOMExceptionKind::NotSupportedError,
            message: "The target is not a form-associated custom element.",
        });
    }
    match member {
        "__internalsBrand" => HostResult::default(),
        "__internalsForm" => value(d.FormOwner(i).map_or(HostValue::Null(JavaScriptNull), |form| {
            HostValue::Object(HostObjectRef {
                id: d.Node(form).Id(),
            })
        })),
        "__internalsLabels" => {
            drop(owner);
            value((services.labels)())
        }
        "__internalsSetFormValue" => {
            let Some(form_value) = arguments.first().and_then(|v| (services.form_value)(v)) else {
                return type_error("Invalid form value");
            };
            let state = if let Some(state) = arguments.get(1) {
                let Some(state) = (services.form_value)(state) else {
                    return type_error("Invalid form state");
                };
                state
            } else {
                form_value.clone()
            };
            d.SetElementInternalsFormValue(i, form_value, state);
            HostResult::default()
        }
        "__internalsSetValidity" => {
            let [HostValue::Number(flags), message, anchor] = arguments else {
                return type_error("Invalid validity arguments");
            };
            let message: Rc<[u16]> = match message {
                HostValue::String16(message) => message.clone(),
                HostValue::String(message) => message.encode_utf16().collect::<Vec<_>>().into(),
                _ => return type_error("Validity message conversion required"),
            };
            let flags = *flags as u16;
            if flags != 0 && message.is_empty() {
                return type_error("A nonempty validation message is required for invalid flags");
            }
            let anchor = match anchor {
                HostValue::Null(_) => None,
                HostValue::Object(anchor) => match d.FindNodeById(anchor.id) {
                    Some(anchor)
                        if d.Node(anchor).Type() == DOMNodeType::kElement
                            && d.Node(anchor).Namespace() == DOMNamespace::kHTML =>
                    {
                        Some(anchor)
                    }
                    _ => return type_error("Validation anchor requires an HTMLElement"),
                },
                _ => return type_error("Validation anchor requires an HTMLElement"),
            };
            match d.SetElementInternalsValidity(i, flags, message, anchor) {
                Ok(()) => HostResult::default(),
                Err(error) => (services.throw)(&error),
            }
        }
        "__internalsStateAt" => {
            let Some(HostValue::Number(index)) = arguments.first() else {
                return type_error("State index required");
            };
            value(
                d.ElementInternalsStateAt(i, *index as usize)
                    .map_or(HostValue::Null(JavaScriptNull), HostValue::String),
            )
        }
        "__internalsStateHas" | "__internalsStateAdd" | "__internalsStateDelete" => {
            let Some(HostValue::String(state)) = arguments.first() else {
                return type_error("State string required");
            };
            if member == "__internalsStateHas" {
                return value(HostValue::Boolean(d.ElementInternalsHasState(i, state)));
            }
            let index = d.ElementInternalsStateIndex(i, state);
            let changed =
                d.ChangeElementInternalsState(i, Some(state.clone()), member == "__internalsStateAdd");
            value(if member == "__internalsStateDelete" {
                HostValue::Number(index.map_or(-1.0, |index| index as f64))
            } else {
                HostValue::Boolean(changed)
            })
        }
        "__internalsStateClear" => {
            d.ChangeElementInternalsState(i, None, false);
            HostResult::default()
        }
        _ => type_error("Unknown ElementInternals operation"),
    }
}
