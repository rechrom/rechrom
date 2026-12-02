//! SelectorQuery (Blink core/css/selector_query.cc) behind
//! ParentNode.querySelector / querySelectorAll and Element.matches /
//! closest, moved from those arms of `DOMJavaScriptBindings::call` and its
//! `selector_error` helper in crates/webapi/webapi/src/dom_bindings.rs.
//! The SelectorQuery cache is Style's `PersistentSelectorService`, owned by
//! the facade per Document (it shares it with native consumers); the facade
//! also keeps the static NodeList wrapper the querySelectorAll result
//! becomes.

use std::cell::RefCell;

use dom::Document;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind, JavaScriptNull,
};
use style::persistent_selector::{PersistentSelectorError, PersistentSelectorService};
use webapi_bindings::host_result::{type_error, value};

/// SelectorQuery's parse failures as script exceptions: a SyntaxError
/// DOMException for an invalid selector, NotSupportedError otherwise.
pub fn SelectorError(error: PersistentSelectorError) -> HostResult {
    match error {
        PersistentSelectorError::Syntax(error) => {
            HostResult::Failure(JavaScriptExceptionKind::kSyntaxError, error.message.Utf8())
        }
        PersistentSelectorError::Unsupported(message) => HostResult::Failure(
            JavaScriptExceptionKind::kRuntimeError,
            format!("NotSupportedError: {}", message),
        ),
    }
}

/// SelectorQuery::QueryAll from the node at arena `index`: the matched
/// nodes' wrapper ids in tree order, for the facade's static NodeList.
// cpp: webapi/dom_bindings.cc:922-949
pub fn QueryAll(
    service: &RefCell<PersistentSelectorService>,
    focused_element: Option<dom::Element>,
    document: &Document,
    index: usize,
    selector: &str,
) -> Result<Vec<u64>, HostResult> {
    let mut service = service.borrow_mut();
    service.interaction.focused_element = focused_element;
    let result = service.QueryAll(document, index, selector);
    drop(service);
    let nodes = result.map_err(SelectorError)?;
    Ok(nodes
        .into_iter()
        .map(|node| document.Node(node).Id())
        .collect())
}

/// querySelector (SelectorQuery::QueryFirst), Element.matches
/// (SelectorQuery::Matches) or Element.closest (SelectorQuery::Closest).
pub fn QueryOne(
    service: &RefCell<PersistentSelectorService>,
    focused_element: Option<dom::Element>,
    document: &Document,
    index: usize,
    member: &str,
    arguments: &[HostValue],
) -> HostResult {
    let Some(HostValue::String(selector)) = arguments.first() else {
        return type_error(&format!("{member} requires a selector"));
    };
    let mut service = service.borrow_mut();
    service.interaction.focused_element = focused_element;
    if member == "matches" {
        return match service.Matches(document, index, selector) {
            Ok(matched) => value(HostValue::Boolean(matched)),
            Err(error) => SelectorError(error),
        };
    }
    let result = if member == "closest" {
        service.Closest(document, index, selector)
    } else {
        service.QueryFirst(document, index, selector)
    };
    let found = match result {
        Ok(found) => found,
        Err(error) => return SelectorError(error),
    };
    found.map_or_else(
        || value(HostValue::Null(JavaScriptNull)),
        |node| {
            value(HostValue::Object(HostObjectRef {
                id: document.Node(node).Id(),
            }))
        },
    )
}
