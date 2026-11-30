//! DOM setters and methods (Blink core/dom/node.cc, element.cc,
//! document.cc, dom_implementation.cc, shadow_root.cc), moved from the
//! `set` and `call` arms of `DOMJavaScriptBindings` in
//! crates/webapi/webapi/src/dom_bindings.rs.
//!
//! An operation reads the live document under the facade's read borrow and
//! answers with a `DOMOperation`: either the script result, or the one
//! typed `DOMMutation` to apply plus the result to return afterwards. The
//! facade releases its borrow and `Run` hands the mutation to the same
//! emitter the facade used before (Page applies it synchronously through
//! `dom::document_mutation::ApplyDOMMutationInTurn`, with the html
//! fragment parser for innerHTML).

use std::cell::RefCell;

use dom::dom_mutation::{DOMMutation, DOMMutationEmitter, DOMMutationType};
use dom::persistent_document::DOMNodeType;
use dom::Document;
use javascript::javascript_runtime::{HostResult, HostValue};
use webapi_bindings::host_result::{type_error, value};
use webapi_bindings::idl_conversion::dom_string_argument;

use crate::node::IsCharacterData;

/// The outcome of a DOM setter or method.
pub enum DOMOperation {
    /// No mutation: return this result.
    Done(HostResult),
    /// Apply `mutation` through the emitter, then return `result`.
    Mutate {
        mutation: DOMMutation,
        result: HostResult,
        /// Wrap the emit in the `dom` / `DOMMutationHost` trace span.
        trace: bool,
        /// Convert a `DOMException` raised by the mutation (pre-insertion
        /// validity, Node::EnsurePreInsertionValidity) into a TypeError.
        catch_dom_exception: bool,
    },
}

impl DOMOperation {
    pub(crate) fn Mutate(mutation: DOMMutation, result: HostResult) -> Self {
        Self::Mutate {
            mutation,
            result,
            trace: false,
            catch_dom_exception: false,
        }
    }
}

impl From<HostResult> for DOMOperation {
    fn from(result: HostResult) -> Self {
        Self::Done(result)
    }
}

/// Apply the operation's mutation (if any) after the caller released its
/// document borrow; the emitter synchronously mutates the shared arena.
pub fn Run(emit: &RefCell<DOMMutationEmitter>, operation: DOMOperation) -> HostResult {
    match operation {
        DOMOperation::Done(result) => result,
        DOMOperation::Mutate {
            mutation,
            result,
            trace,
            catch_dom_exception,
        } => {
            let _trace = trace.then(|| {
                let mut trace = browser_tracing::span("dom", "DOMMutationHost");
                trace.set("mutation_type", mutation.mutation_type as u8 as f64);
                trace
            });
            if catch_dom_exception {
                if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    (emit.borrow_mut())(&mutation)
                })) {
                    if let Some(error) = payload.downcast_ref::<dom::error::DOMException>() {
                        return crate::dom_exception::ThrowDOMException(error);
                    }
                    std::panic::resume_unwind(payload);
                }
            } else {
                (emit.borrow_mut())(&mutation);
            }
            result
        }
    }
}

/// The Node / Element / Document / ShadowRoot methods this area owns, for
/// the node `index` (wrapper id `receiver`). `None` leaves `member` to the
/// facade's remaining (HTML, CSSOM, canvas, selector) operations.
pub fn CallNodeOperation(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    Some(match member {
        "isEqualNode" => crate::node::IsEqualNode(document, index, arguments),
        "contains" => crate::node::Contains(document, index, arguments),
        "__sibling" => crate::node::Sibling(document, index, arguments),
        // cpp: webapi/dom_bindings.cc:779-804
        "serializeNode" => crate::node::SerializeNodeOperation(document, index),
        // cpp: webapi/dom_bindings.cc:805-811,817-827
        "createHTMLDocument" | "cloneNode" => {
            crate::node::CloneNode(document, receiver, member, arguments)
        }
        // cpp: webapi/dom_bindings.cc:884-898
        "appendChild" | "insertBefore" | "removeChild" => {
            crate::node::ChildMutation(receiver, member, arguments)
        }
        "hasAttributes" | "getAttributeNames" => {
            crate::element::AttributeNames(document, index, member)
        }
        "__shadowReferenceTargetGet" | "__shadowReferenceTargetSet" => {
            crate::element::ShadowReferenceTarget(document, index, receiver, member, arguments)
        }
        "attachShadow" => crate::element::AttachShadow(document, receiver, arguments),
        // cpp: element_internals.cc ElementInternals::shadowRoot: the
        // target's author shadow root, open or closed (the DOM owner keeps
        // no declarative flag for IsAvailableToElementInternals).
        "__shadowRootForInternals" => value(document.ShadowRoot(index).map_or(
            HostValue::Null(Default::default()),
            |root| {
                HostValue::Object(javascript::javascript_runtime::HostObjectRef {
                    id: document.Node(root).Id(),
                })
            },
        ))
        .into(),
        // cpp: webapi/dom_bindings.cc:963-995
        "getAttribute" | "hasAttribute" | "removeAttribute" | "setAttribute"
        | "setAttributeNS" => {
            crate::element::AttributeOperation(document, index, receiver, member, arguments)
        }
        "importNode" | "__validateImportNode" => {
            crate::document::ImportNode(document, index, receiver, member, arguments)
        }
        // cpp: webapi/dom_bindings.cc:861-883
        "createElement"
        | "createElementNS"
        | "createTextNode"
        | "createComment"
        | "createDocumentFragment" => {
            crate::document::CreateNode(document, index, receiver, member, arguments)
        }
        // cpp: webapi/dom_bindings.cc:950-962
        "getElementById" => crate::document::GetElementById(document, index, arguments),
        _ => return None,
    })
}

/// The Node / CharacterData / Element string setters this area owns
/// (textContent, nodeValue, innerHTML, id, className; CharacterData.data is
/// the generated `character_data` binding). `None` leaves
/// `member` to the facade (HTML control and option setters).
// cpp: webapi/dom_bindings.cc:499-555
pub fn SetNodeAttribute(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    if !matches!(
        member,
        "textContent" | "nodeValue" | "innerHTML" | "id" | "className"
    ) {
        return None;
    }
    let node = document.Node(index);
    let Some(text) = dom_string_argument(arguments.first()) else {
        return Some(type_error(&format!("{member} requires a string-convertible value")).into());
    };
    let mutation_type = match member {
        "textContent" | "nodeValue" => {
            if matches!(
                node.Type(),
                DOMNodeType::kDocument | DOMNodeType::kDocumentType
            ) || (member != "textContent" && !IsCharacterData(node.Type()))
            {
                return Some(value(HostValue::String(text)).into());
            }
            DOMMutationType::kSetTextContent
        }
        "innerHTML" => {
            if !matches!(
                node.Type(),
                DOMNodeType::kElement | DOMNodeType::kDocumentFragment
            ) {
                return Some(
                    type_error("innerHTML is only writable on elements and fragments").into(),
                );
            }
            DOMMutationType::kSetInnerHTML
        }
        _ => {
            if node.Type() != DOMNodeType::kElement {
                return Some(type_error("id is only writable on elements").into());
            }
            DOMMutationType::kSetAttribute
        }
    };
    Some(DOMOperation::Mutate {
        mutation: DOMMutation {
            mutation_type,
            target_node_id: receiver,
            name: match member {
                "id" => "id",
                "className" => "class",
                _ => "",
            }
            .into(),
            value: text.clone(),
            utf16_value: match arguments.first() {
                Some(HostValue::String16(units)) => Some(units.clone()),
                _ => None,
            },
            ..Default::default()
        },
        result: value(HostValue::String(text)),
        trace: true,
        catch_dom_exception: false,
    })
}
