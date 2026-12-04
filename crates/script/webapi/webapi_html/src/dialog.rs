//! HTMLDialogElement showModal / close and the HTMLElement popover methods
//! showPopover / hidePopover, moved from `DOMJavaScriptBindings::call` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. The top-layer and popover
//! algorithms run on the DOM owner when the facade emits the mutation; a
//! DOMException the owner raises is thrown back to script by the facade.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMNode;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::host_result::type_error;

/// The mutation for a dialog / popover method call on `node` (wrapper id
/// `receiver`).
// cpp: html_dialog_element.cc:148-224,552-616;
//      html_element.cc:1927-1935, Show/HidePopoverInternal.
pub fn DialogOrPopoverMutation(
    node: &DOMNode,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Result<DOMMutation, HostResult> {
    if matches!(member, "showModal" | "close") && !node.IsHTMLElement("dialog") {
        return Err(type_error("dialog method requires a dialog receiver"));
    }
    Ok(DOMMutation {
        mutation_type: if matches!(member, "showModal" | "close") {
            DOMMutationType::kSetDialogModal
        } else {
            DOMMutationType::kSetPopoverOpen
        },
        target_node_id: receiver,
        bool_value: matches!(member, "showModal" | "showPopover"),
        utf16_value: if member == "close" {
            match arguments.first() {
                Some(HostValue::String16(value)) => Some(value.clone()),
                Some(HostValue::String(value)) => {
                    Some(value.encode_utf16().collect::<Vec<_>>().into())
                }
                _ => None,
            }
        } else {
            None
        },
        source_node_id: if member == "showPopover" {
            match arguments.first() {
                Some(HostValue::Object(source)) => source.id,
                _ => 0,
            }
        } else {
            0
        },
        ..Default::default()
    })
}
