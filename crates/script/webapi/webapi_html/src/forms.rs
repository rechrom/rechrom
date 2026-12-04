//! Form control members (Blink core/html/forms: HTMLInputElement value /
//! checked / indeterminate, HTMLTextAreaElement and HTMLSelectElement value,
//! HTMLOptionElement value / selected), moved from
//! `DOMJavaScriptBindings::get` / `set` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. Reads go straight to the
//! control state on the `dom` owner; writes are the `DOMMutation` the
//! facade emits (the control state owner applies it synchronously).

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMNode;
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::host_result::{type_error, value};

/// A reflected write: the mutation to emit and the setter's result.
pub struct ControlWrite {
    pub mutation: DOMMutation,
    pub result: HostResult,
}

/// HTMLInputElement, HTMLTextAreaElement or HTMLSelectElement: the
/// controls whose `value` is the control value (not the content attribute).
pub fn IsFormControl(node: &DOMNode) -> bool {
    node.IsHTMLElement("input") || node.IsHTMLElement("textarea") || node.IsHTMLElement("select")
}

/// Form control getters for the node `index`. `None` for other nodes and
/// members.
pub fn GetFormControlAttribute(
    document: &Document,
    index: usize,
    node: &DOMNode,
    member: &str,
) -> Option<HostResult> {
    Some(match member {
        "value" if IsFormControl(node) => {
            value(HostValue::String16(document.ControlValueUTF16(index)))
        }
        "value" if node.IsHTMLElement("option") => {
            value(HostValue::String(document.OptionValue(index)))
        }
        "selected" if node.IsHTMLElement("option") => {
            value(HostValue::Boolean(document.OptionSelected(index)))
        }
        "checked" if node.IsHTMLElement("input") => {
            value(HostValue::Boolean(document.ControlChecked(index)))
        }
        "indeterminate" if node.IsHTMLElement("input") => {
            value(HostValue::Boolean(document.ControlIndeterminate(index)))
        }
        _ => return None,
    })
}

/// HTMLOptionElement::setSelected. `index` is the receiver's node, `None`
/// when the wrapper no longer has one.
pub fn SetOptionSelected(
    document: &Document,
    index: Option<usize>,
    receiver: u64,
    arguments: &[HostValue],
) -> Result<ControlWrite, HostResult> {
    let Some(index) = index else {
        return Err(type_error("Invalid option receiver"));
    };
    if !document.Node(index).IsHTMLElement("option") {
        return Err(type_error("selected requires an option"));
    }
    let Some(HostValue::Boolean(selected)) = arguments.first() else {
        return Err(type_error("selected requires a boolean"));
    };
    Ok(ControlWrite {
        mutation: DOMMutation {
            mutation_type: DOMMutationType::kSetOptionSelected,
            target_node_id: receiver,
            bool_value: *selected,
            ..Default::default()
        },
        result: value(HostValue::Boolean(*selected)),
    })
}

/// HTMLInputElement::setChecked / setIndeterminate. `None` for other
/// members.
pub fn SetInputBooleanState(
    node: &DOMNode,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Option<Result<ControlWrite, HostResult>> {
    let (mutation_type, not_input, not_boolean) = match member {
        "checked" => (
            DOMMutationType::kSetControlChecked,
            "checked is only writable on input elements",
            "checked requires a boolean",
        ),
        "indeterminate" => (
            DOMMutationType::kSetControlIndeterminate,
            "indeterminate is only writable on input elements",
            "indeterminate requires a boolean",
        ),
        _ => return None,
    };
    if !node.IsHTMLElement("input") {
        return Some(Err(type_error(not_input)));
    }
    let Some(HostValue::Boolean(state)) = arguments.first() else {
        return Some(Err(type_error(not_boolean)));
    };
    Some(Ok(ControlWrite {
        mutation: DOMMutation {
            mutation_type,
            target_node_id: receiver,
            bool_value: *state,
            ..Default::default()
        },
        result: value(HostValue::Boolean(*state)),
    }))
}

/// The control `value` setter for a UTF-16 argument. value is a WebIDL
/// DOMString, so isolated UTF-16 surrogates must survive both the
/// JavaScript bridge and the DOM mutation transaction. `None` when the
/// node is not a form control or the argument is not UTF-16; the facade's
/// generic string setter then runs.
pub fn SetControlValueUTF16(
    node: &DOMNode,
    receiver: u64,
    arguments: &[HostValue],
) -> Option<ControlWrite> {
    if !IsFormControl(node) {
        return None;
    }
    let Some(HostValue::String16(units)) = arguments.first() else {
        return None;
    };
    Some(ControlWrite {
        mutation: DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: receiver,
            utf16_value: Some(units.clone()),
            ..Default::default()
        },
        result: value(HostValue::String16(units.clone())),
    })
}
