//! The script/DOM boundary of Blink's custom-element definition and
//! reaction model (core/html/custom): the bootstrap's `__ce*` host members.
//! Native definitions and queues contain no JavaScript values; the
//! bootstrap retains constructor / callback handles keyed by these
//! document-local IDs.

use dom::custom_elements::{
    CustomElementCallbacks, CustomElementDefinitionId, CustomElementDescriptor,
    CustomElementOptions, CustomElementReaction, IsValidCustomElementName,
};
use dom::element_internals::ElementInternalsValue;
use dom::DOM;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::host_result::{type_error, value};

/// One `__ce*` member on node wrapper `receiver` (the Document for the
/// registry operations). `backup_queued` is the bindings' backup element
/// queue flag; `state_value` converts a restored form state to its script
/// value.
pub fn CustomElementCall(
    document_owner: &Rc<RefCell<DOM>>,
    backup_queued: &mut bool,
    state_value: &dyn Fn(ElementInternalsValue) -> HostValue,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> HostResult {
    let mut owner = document_owner.borrow_mut();
    let document = owner.GetDocumentMut();
    let Some(node) = document.FindNodeById(receiver) else {
        return type_error("Custom element operation requires a native Node");
    };
    let document_operation = !matches!(member, "__ceUpgrade" | "__ceBegin" | "__ceComplete");
    if document_operation && node != document.Root() {
        return type_error("Custom element registry requires its Document");
    }
    let id_argument = || match arguments.first() {
        Some(HostValue::Number(id)) if *id > 0.0 && id.fract() == 0.0 => {
            Some(CustomElementDefinitionId(*id as u64))
        }
        _ => None,
    };
    match member {
        "__ceBackupStart" => {
            *backup_queued = false;
            HostResult::default()
        }
        "__ceValidName" => value(HostValue::Boolean(matches!(
            arguments.first(), Some(HostValue::String(name)) if IsValidCustomElementName(name)
        ))),
        "__ceFind" => {
            let Some(HostValue::String(name)) = arguments.first() else {
                return type_error("Custom element name must be a string");
            };
            value(HostValue::Number(
                document
                    .CustomElementDefinitionForName(name)
                    .map_or(0.0, |definition| definition.id.0 as f64),
            ))
        }
        "__ceDefinitionName" => {
            let name = id_argument()
                .and_then(|id| document.CustomElementDefinitionForId(id))
                .map(|definition| definition.descriptor.name.clone());
            value(name.map_or(HostValue::Null(JavaScriptNull), HostValue::String))
        }
        "__ceRegister" => {
            let [HostValue::String(name), HostValue::Number(flags), observed @ ..] = arguments
            else {
                return type_error("Invalid custom element definition");
            };
            let Some(observed_attributes) = observed
                .iter()
                .map(|value| match value {
                    HostValue::String(value) => Some(value.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
            else {
                return type_error("Observed attributes must be DOMStrings");
            };
            let flags = *flags as u32;
            match document.RegisterCustomElementDefinitionWithOptions(
                CustomElementDescriptor {
                    name: name.clone(),
                    local_name: name.clone(),
                },
                observed_attributes,
                CustomElementCallbacks {
                    connected: flags & 1 != 0,
                    disconnected: flags & 2 != 0,
                    connected_move: flags & 4 != 0,
                    adopted: flags & 8 != 0,
                    attribute_changed: flags & 16 != 0,
                    form_associated: flags & 32 != 0,
                    form_disabled: flags & 64 != 0,
                    form_reset: flags & 128 != 0,
                    form_state_restore: flags & 1024 != 0,
                },
                CustomElementOptions {
                    form_associated: flags & 256 != 0,
                    disable_internals: flags & 512 != 0,
                },
            ) {
                Ok(id) => value(HostValue::Number(id.0 as f64)),
                Err(error) => {
                    type_error(&format!("Invalid custom element definition: {error:?}"))
                }
            }
        }
        "__cePush" => {
            document.PushCustomElementReactionScope();
            HostResult::default()
        }
        "__cePop" => {
            if !document.PopCustomElementReactionScope() {
                return type_error("Custom element reaction scope is not drained");
            }
            HostResult::default()
        }
        "__ceUpgrade" => {
            document.EnqueueCustomElementUpgradeSubtree(node);
            HostResult::default()
        }
        "__ceBegin" => {
            let Some(id) = id_argument() else {
                return type_error("Invalid definition ID");
            };
            value(HostValue::Boolean(
                document.BeginCustomElementUpgrade(node, id),
            ))
        }
        "__ceComplete" => {
            let Some(id) = id_argument() else {
                return type_error("Invalid definition ID");
            };
            document.CompleteCustomElementUpgrade(
                node,
                id,
                matches!(arguments.get(1), Some(HostValue::Boolean(true))),
            );
            drop(owner);
            dom::attribute_lifecycle::DrainAttributeLifecycle(document_owner);
            HostResult::default()
        }
        "__ceNext" => {
            let Some(reaction) = document.PopCustomElementReaction() else {
                return value(HostValue::Null(JavaScriptNull));
            };
            let node = reaction.Element();
            let (kind, id) = match &reaction {
                CustomElementReaction::Upgrade { id, .. } => ("upgrade", *id),
                CustomElementReaction::AttributeChanged { id, .. } => {
                    ("attributeChangedCallback", *id)
                }
                CustomElementReaction::Connected { id, .. } => ("connectedCallback", *id),
                CustomElementReaction::Disconnected { id, .. } => ("disconnectedCallback", *id),
                CustomElementReaction::FormAssociated { id, .. } => {
                    ("formAssociatedCallback", *id)
                }
                CustomElementReaction::FormDisabled { id, .. } => ("formDisabledCallback", *id),
                CustomElementReaction::FormReset { id, .. } => ("formResetCallback", *id),
                CustomElementReaction::FormStateRestore { id, .. } => {
                    ("formStateRestoreCallback", *id)
                }
            };
            let mut fields = vec![
                ("kind".into(), HostValue::String(kind.into())),
                ("definition".into(), HostValue::Number(id.0 as f64)),
                (
                    "element".into(),
                    HostValue::Object(HostObjectRef {
                        id: document.Node(node).Id(),
                    }),
                ),
            ];
            match &reaction {
                CustomElementReaction::FormAssociated { form, .. } => fields.push((
                    "form".into(),
                    form.map_or(HostValue::Null(JavaScriptNull), |form| {
                        HostValue::Object(HostObjectRef {
                            id: document.Node(form).Id(),
                        })
                    }),
                )),
                CustomElementReaction::FormDisabled { disabled, .. } => {
                    fields.push(("disabled".into(), HostValue::Boolean(*disabled)))
                }
                _ => {}
            }
            match reaction {
                CustomElementReaction::AttributeChanged {
                    name,
                    old_value,
                    new_value,
                    namespace,
                    ..
                } => {
                    fields.extend([
                        ("name".into(), HostValue::String(name)),
                        (
                            "oldValue".into(),
                            old_value
                                .map_or(HostValue::Null(JavaScriptNull), HostValue::String),
                        ),
                        (
                            "newValue".into(),
                            new_value
                                .map_or(HostValue::Null(JavaScriptNull), HostValue::String),
                        ),
                        (
                            "namespace".into(),
                            namespace
                                .map_or(HostValue::Null(JavaScriptNull), HostValue::String),
                        ),
                    ]);
                }
                CustomElementReaction::FormStateRestore { state, .. } => {
                    fields.push((
                        "state".into(),
                        state_value(state),
                    ));
                }
                _ => {}
            }
            value(HostValue::Record(fields))
        }
        _ => type_error("Unknown custom element operation"),
    }
}
