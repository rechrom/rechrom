//! Document interface reads (Blink core/dom/document.cc), moved from the
//! document arm of `DOMJavaScriptBindings::get` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. `activeElement` and
//! `currentScript` read binding/frame state and stay in the facade.

use dom::persistent_document::{DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use webapi_bindings::host_result::{type_error, value};

use crate::node::NodeReference;
use crate::operations::DOMOperation;

/// Document attribute getters for the Document node `index` (wrapper id
/// `receiver`). `None` for other nodes and members.
// cpp: webapi/dom_bindings.cc:360-388
pub fn GetDocumentAttribute(
    document: &Document,
    index: usize,
    receiver: u64,
    node: &DOMNode,
    member: &str,
) -> Option<HostResult> {
    if node.Type() != DOMNodeType::kDocument {
        return None;
    }
    Some(match member {
        "location" | "cookie" if !document.HasDOMWindow() && index == document.Root() => {
            value(if member == "location" {
                HostValue::Null(JavaScriptNull)
            } else {
                HostValue::String(String::new())
            })
        }
        "URL" | "documentURI" => value(HostValue::String(document.DocumentURL().to_owned())),
        "domain" => value(HostValue::String(if document.HasDOMWindow() {
            document.SecurityContext().Origin().Domain()
        } else {
            String::new()
        })),
        "readyState" => value(HostValue::String(document.ReadyState().Name().into())),
        "defaultView" => value(
            if document.HasDOMWindow() && receiver == document.Node(document.Root()).Id() {
                HostValue::Object(HostObjectRef { id: 0 })
            } else {
                HostValue::Null(JavaScriptNull)
            },
        ),
        "fullscreenEnabled" => value(HostValue::Boolean(true)),
        "fullscreen" => value(HostValue::Boolean(document.HasFullscreenElements())),
        "fullscreenElement" => NodeReference(document, document.FullscreenElement()),
        "documentElement" | "scrollingElement" | "head" | "body" => {
            let root = node
                .Children()
                .iter()
                .copied()
                .find(|&child| document.Node(child).Type() == DOMNodeType::kElement);
            // Documents produced by this browser currently use the
            // standards-mode scrolling model: the root element owns the
            // viewport scroll offset.
            if member == "documentElement" || member == "scrollingElement" {
                return Some(NodeReference(document, root));
            }
            if let Some(root) = root {
                for &child in document.Node(root).Children() {
                    if document.Node(child).IsHTMLElement(member)
                        || (member == "body" && document.Node(child).IsHTMLElement("frameset"))
                    {
                        return Some(NodeReference(document, Some(child)));
                    }
                }
            }
            NodeReference(document, None)
        }
        _ => return None,
    })
}

// Document methods (Blink core/dom/document.cc, tree_scope.cc), moved from
// the `call` arms of `DOMJavaScriptBindings`; dispatched by
// `crate::operations`.

/// Document::importNode (and the binding's pre-conversion validity probe).
pub fn ImportNode(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    if document.Node(index).Type() != DOMNodeType::kDocument {
        return type_error("importNode requires a document receiver").into();
    }
    let Some(HostValue::Object(source)) = arguments.first() else {
        return type_error("importNode requires a Node").into();
    };
    let Some(source_index) = document.FindNodeById(source.id) else {
        return type_error("importNode requires a Node").into();
    };
    let supported = document.Node(source_index).Type() != DOMNodeType::kDocument
        && document.ShadowHost(source_index).is_none();
    if member == "__validateImportNode" {
        return value(HostValue::Boolean(supported)).into();
    }
    if !supported {
        return type_error("Document and ShadowRoot nodes cannot be imported").into();
    }
    let mutation = DOMMutation {
        mutation_type: DOMMutationType::kImportNode,
        target_node_id: receiver,
        source_node_id: source.id,
        child_node_id: document.NextNodeId(),
        bool_value: matches!(arguments.get(1), Some(HostValue::Boolean(true))),
        ..Default::default()
    };
    let id = mutation.child_node_id;
    DOMOperation::Mutate(mutation, value(HostValue::Object(HostObjectRef { id })))
}

/// Document::createElement / createElementNS / createTextNode /
/// createComment / createDocumentFragment. The node's owner document
/// allocates the new node id the wrapper is returned for.
// cpp: webapi/dom_bindings.cc:861-883
/// Document::createElement(`local_name`) on the document of `owner`, as
/// the mutation that creates it (CustomElementDefinition::
/// CreateElementForConstructor's element), or the exception it raises.
pub fn CreateElementMutation(owner: &std::cell::RefCell<dom::DOM>, local_name: &str) -> Result<DOMMutation, HostResult> {
    let owner = owner.borrow();
    let document = owner.GetDocument();
    let root = document.Root();
    let root_id = document.Node(root).Id();
    match CreateNode(document, root, root_id, "createElement", &[HostValue::String(local_name.into())]) {
        DOMOperation::Mutate { mutation, .. } => Ok(mutation),
        DOMOperation::Done(result) => Err(result),
    }
}

pub fn CreateNode(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    let node = document.Node(index);
    let mut mutation = DOMMutation {
        mutation_type: DOMMutationType::kCreateElement,
        target_node_id: if node.Type() == DOMNodeType::kDocument {
            receiver
        } else {
            node.OwnerDocumentNode().unwrap().Id()
        },
        child_node_id: document.NextNodeId(),
        ..Default::default()
    };
    match member {
        "createTextNode" | "createComment" => {
            mutation.mutation_type = if member == "createTextNode" {
                DOMMutationType::kCreateText
            } else {
                DOMMutationType::kCreateComment
            };
            match arguments.first() {
                Some(HostValue::String(text)) => mutation.value = text.clone(),
                Some(HostValue::String16(units)) => {
                    mutation.value = String::from_utf16_lossy(units);
                    mutation.utf16_value = Some(units.clone());
                }
                _ => {}
            }
        }
        "createDocumentFragment" => mutation.mutation_type = DOMMutationType::kCreateFragment,
        _ => {
            let Some(HostValue::String(name)) =
                arguments.get(usize::from(member == "createElementNS"))
            else {
                return type_error("element name is required").into();
            };
            if name.is_empty() {
                return type_error("element name is required").into();
            }
            mutation.is_value =
                match arguments.get(if member == "createElementNS" { 2 } else { 1 }) {
                    Some(HostValue::String16(value)) => Some(value.clone()),
                    Some(HostValue::String(value)) => {
                        Some(value.encode_utf16().collect::<Vec<_>>().into())
                    }
                    _ => None,
                };
            mutation.name = if member == "createElement" {
                name.to_ascii_lowercase()
            } else {
                name.clone()
            };
            if member == "createElementNS" {
                mutation.bool_value = true;
                if let Some(HostValue::String(ns)) = arguments.first() {
                    mutation.namespace_uri = ns.clone();
                }
                if let Some((prefix, local_name)) = name.split_once(':') {
                    mutation.prefix = prefix.into();
                    mutation.name = local_name.into();
                }
            }
        }
    }
    let id = mutation.child_node_id;
    DOMOperation::Mutate(mutation, value(HostValue::Object(HostObjectRef { id })))
}

/// NonElementParentNode::getElementById (TreeScope::getElementById).
// cpp: webapi/dom_bindings.cc:950-962
pub fn GetElementById(document: &Document, index: usize, arguments: &[HostValue]) -> DOMOperation {
    if !matches!(
        document.Node(index).Type(),
        DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
    ) {
        return type_error("getElementById requires a document or fragment receiver").into();
    }
    let Some(HostValue::String(id)) = arguments.first() else {
        return type_error("getElementById requires a string").into();
    };
    NodeReference(document, document.FindElementByIdInTreeScope(index, id)).into()
}

/// Document.write / writeln (document.idl, DOMString... text) on the
/// Document `document`: Document::write(isolate, text) concatenates the
/// arguments, writeln appends a newline (document.cc), and the markup goes
/// to the parser insertion point through `write` (the Page's
/// document.write door), inside the document-write and script frame-owner
/// creation scopes.
pub fn DocumentWrite(
    document: &std::cell::RefCell<dom::DOM>,
    member: &str,
    arguments: &[HostValue],
    write: Option<&mut (dyn FnMut(&str) -> bool + '_)>,
) -> HostResult {
    // Document::write cc:4820-4825 rejects XML before requesting a parser
    // insertion point (including SVGDocument).
    let html = {
        let owner = document.borrow();
        let d = owner.GetDocument();
        d.DocumentType(d.Root()) == dom::persistent_document::DOMDocumentType::kHTML
    };
    if !html {
        return crate::dom_exception::ThrowDOMException(&dom::error::DOMException {
            kind: dom::error::DOMExceptionKind::InvalidStateError,
            message: "Only HTML documents support write().",
        });
    }
    let mut markup = String::new();
    for argument in arguments {
        match argument {
            HostValue::String(text) => markup.push_str(text),
            HostValue::String16(units) => markup.push_str(&String::from_utf16_lossy(units)),
            _ => return webapi_bindings::host_result::type_error("document.write requires strings"),
        }
    }
    if member == "writeln" {
        markup.push('\n');
    }
    if document.borrow().GetDocument().ShouldIgnoreOpensAndWrites() {
        return HostResult::default();
    }
    let _write_scope = document.borrow().GetDocument().EnterDocumentWrite();
    let _frame_creation_context = document
        .borrow()
        .GetDocument()
        .EnterFrameOwnerCreationContext(dom::frame_owner_loading::FrameOwnerCreationContext::Script);
    if write.is_some_and(|write| write(&markup)) {
        return HostResult::default();
    }
    webapi_bindings::host_result::type_error("document.write requires an active parser insertion point")
}
