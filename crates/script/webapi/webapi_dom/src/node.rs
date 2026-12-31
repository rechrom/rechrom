//! Node interface reads (Blink core/dom/node.cc, character_data.cc,
//! processing_instruction.cc), moved from the free functions and the
//! `nodeType` .. `lastChild` arms of `DOMJavaScriptBindings::get` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. The facade keeps the host-call
//! dispatch and calls `GetNodeAttribute` after its own receiver routing.

use dom::persistent_document::{DOMNamespace, DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use webapi_bindings::host_result::{type_error, value};

use crate::operations::DOMOperation;

pub fn IsCharacterData(node_type: DOMNodeType) -> bool {
    matches!(
        node_type,
        DOMNodeType::kText | DOMNodeType::kComment | DOMNodeType::kProcessingInstruction
    )
}

// cpp: webapi/dom_bindings.cc:55-64
pub fn AppendDescendantText(document: &Document, node: usize, output: &mut String) {
    let node = document.Node(node);
    if node.Type() == DOMNodeType::kText {
        output.push_str(node.Data());
        return;
    }
    for &child in node.Children() {
        AppendDescendantText(document, child, output);
    }
}

// cpp: webapi/dom_bindings.cc:66-75
pub fn TextContent(document: &Document, node: usize) -> String {
    if IsCharacterData(document.Node(node).Type()) {
        return document.Node(node).Data().into();
    }
    let mut output = String::new();
    AppendDescendantText(document, node, &mut output);
    output
}

// cpp: webapi/dom_bindings.cc:140-161
pub fn NodeTypeNumber(node_type: DOMNodeType) -> f64 {
    match node_type {
        DOMNodeType::kElement => 1.0,
        DOMNodeType::kText => 3.0,
        DOMNodeType::kProcessingInstruction => 7.0,
        DOMNodeType::kComment => 8.0,
        DOMNodeType::kDocument => 9.0,
        DOMNodeType::kDocumentType => 10.0,
        DOMNodeType::kDocumentFragment => 11.0,
    }
}

// cpp: webapi/dom_bindings.cc:163-191
// element.h:721, element.cc:4153-4155, html_element.cc:263-274.
// tagName and nodeName both expose the qualified name. Only an HTML
// element in an HTML document uppercases the entire name.
pub fn NodeName(document: &Document, index: usize) -> String {
    let node = document.Node(index);
    match node.Type() {
        DOMNodeType::kDocument => "#document".into(),
        DOMNodeType::kText if node.IsCDATASection() => "#cdata-section".into(),
        DOMNodeType::kText => "#text".into(),
        DOMNodeType::kComment => "#comment".into(),
        DOMNodeType::kDocumentFragment => "#document-fragment".into(),
        DOMNodeType::kElement => {
            let prefix = node.TagQName().Prefix();
            let mut name = if prefix.empty() {
                node.Name().to_owned()
            } else {
                format!("{}:{}", prefix.Utf8(), node.Name())
            };
            if node.Namespace() == DOMNamespace::kHTML && document.IsInHTMLDocument(index) {
                name.make_ascii_uppercase();
            }
            name
        }
        _ => node.Name().into(),
    }
}

/// The script reference to `node` (or null).
pub fn NodeReference(document: &Document, node: Option<usize>) -> HostResult {
    value(node.map_or(HostValue::Null(JavaScriptNull), |node| {
        HostValue::Object(HostObjectRef {
            id: document.Node(node).Id(),
        })
    }))
}

/// Node.ownerDocument, HTMLTemplateElement.content and the Node /
/// CharacterData / ProcessingInstruction attribute getters. `None` leaves the
/// member to the facade's remaining (HTML) getters.
pub fn GetNodeAttribute(
    document: &Document,
    index: usize,
    node: &DOMNode,
    member: &str,
) -> Option<HostResult> {
    if member == "ownerDocument" {
        return Some(value(if node.Type() == DOMNodeType::kDocument {
            HostValue::Null(JavaScriptNull)
        } else {
            HostValue::Object(HostObjectRef {
                id: node
                    .OwnerDocumentNode()
                    .expect("DOM node has no owner document")
                    .Id(),
            })
        }));
    }
    if member == "content" && node.IsHTMLElement("template") {
        return Some(NodeReference(
            document,
            Some(
                document
                    .TemplateContents(index)
                    .expect("template has no contents"),
            ),
        ));
    }
    // cpp: webapi/dom_bindings.cc:443-477
    Some(match member {
        "nodeType" => value(HostValue::Number(if node.IsCDATASection() {
            4.
        } else {
            NodeTypeNumber(node.Type())
        })),
        "nodeName" => value(HostValue::String(NodeName(document, index))),
        "textContent"
            if matches!(
                node.Type(),
                DOMNodeType::kDocument | DOMNodeType::kDocumentType
            ) =>
        {
            value(HostValue::Null(JavaScriptNull))
        }
        "textContent" => value(HostValue::String(TextContent(document, index))),
        "target" if node.Type() == DOMNodeType::kProcessingInstruction => {
            value(HostValue::String(node.Name().into()))
        }
        "nodeValue" => value(if IsCharacterData(node.Type()) {
            HostValue::String(node.Data().into())
        } else {
            HostValue::Null(JavaScriptNull)
        }),
        "innerHTML"
            if matches!(
                node.Type(),
                DOMNodeType::kElement | DOMNodeType::kDocumentFragment
            ) =>
        {
            value(HostValue::String(crate::serialization::InnerHTML(
                document, index,
            )))
        }
        "outerHTML" if node.Type() == DOMNodeType::kElement => value(HostValue::String(
            crate::serialization::OuterHTML(document, index),
        )),
        "parentNode" => NodeReference(document, node.Parent()),
        "firstChild" => NodeReference(document, node.Children().first().copied()),
        "lastChild" => NodeReference(document, node.Children().last().copied()),
        "id" => value(HostValue::String(
            node.FindAttribute("id")
                .map_or("", |attribute| &attribute.value)
                .into(),
        )),
        _ => return None,
    })
}

// Node methods (Blink core/dom/node.cc), moved from the `call` arms of
// `DOMJavaScriptBindings`; dispatched by `crate::operations`.

/// Node::isEqualNode.
pub fn IsEqualNode(document: &Document, index: usize, arguments: &[HostValue]) -> DOMOperation {
    let other = match arguments.first() {
        Some(HostValue::Object(other)) => document.FindNodeById(other.id),
        Some(HostValue::Null(_)) | Some(HostValue::Undefined(_)) => None,
        _ => return type_error("isEqualNode requires a Node or null").into(),
    };
    value(HostValue::Boolean(
        other.is_some_and(|other| document.IsEqualNode(index, document, other)),
    ))
    .into()
}

/// Node::contains.
pub fn Contains(document: &Document, index: usize, arguments: &[HostValue]) -> DOMOperation {
    let Some(HostValue::Object(other)) = arguments.first() else {
        return value(HostValue::Boolean(false)).into();
    };
    let Some(mut other) = document.FindNodeById(other.id) else {
        return value(HostValue::Boolean(false)).into();
    };
    loop {
        if other == index {
            return value(HostValue::Boolean(true)).into();
        }
        let Some(parent) = document.Node(other).Parent() else {
            return value(HostValue::Boolean(false)).into();
        };
        other = parent;
    }
}

/// Node::nextSibling / previousSibling and the element-only
/// NonDocumentTypeChildNode variants.
pub fn Sibling(document: &Document, index: usize, arguments: &[HostValue]) -> DOMOperation {
    let [HostValue::Boolean(reverse), HostValue::Boolean(elements), ..] = arguments else {
        return type_error("sibling lookup requires direction and element filter").into();
    };
    let Some(parent) = document.Node(index).Parent() else {
        return NodeReference(document, None).into();
    };
    // Blink Node::nextSibling/previousSibling read sibling pointers
    // (core/dom/node.h). This arena stores children in a Vec; scan
    // IDs directly instead of enumerating a JS NodeList and creating
    // an iterator result and wrapper lookup for every sibling.
    let siblings = document.Node(parent).Children();
    let Some(position) = siblings.iter().position(|&sibling| sibling == index) else {
        return NodeReference(document, None).into();
    };
    let matches =
        |sibling: &usize| !*elements || document.Node(*sibling).Type() == DOMNodeType::kElement;
    let sibling = if *reverse {
        siblings[..position].iter().rev().copied().find(matches)
    } else {
        siblings[position + 1..].iter().copied().find(matches)
    };
    NodeReference(document, sibling).into()
}

/// The markup serialization of the node itself (XMLSerializer-style).
pub fn SerializeNodeOperation(document: &Document, index: usize) -> DOMOperation {
    let mut output = String::new();
    crate::serialization::SerializeNode(document, index, &mut output);
    value(HostValue::String(output)).into()
}

/// Node::cloneNode and DOMImplementation::createHTMLDocument: the DOM owner
/// allocates the new node id the wrapper is returned for.
pub fn CloneNode(
    document: &Document,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    let mut mutation = DOMMutation {
        mutation_type: if member == "cloneNode" {
            DOMMutationType::kCloneNode
        } else {
            DOMMutationType::kCreateDocument
        },
        target_node_id: receiver,
        child_node_id: document.NextNodeId(),
        bool_value: if member == "cloneNode" {
            matches!(arguments.first(), Some(HostValue::Boolean(true)))
        } else {
            !arguments.is_empty()
        },
        ..Default::default()
    };
    if let Some(HostValue::String(title)) = arguments.first() {
        mutation.value = title.clone();
    }
    let id = mutation.child_node_id;
    DOMOperation::Mutate(mutation, value(HostValue::Object(HostObjectRef { id })))
}

/// Node::appendChild / insertBefore / removeChild. Pre-insertion validity
/// failures raised by the DOM owner surface as a TypeError.
pub fn ChildMutation(receiver: u64, member: &str, arguments: &[HostValue]) -> DOMOperation {
    let Some(HostValue::Object(child)) = arguments.first() else {
        return type_error("child must be a Node").into();
    };
    let child = *child;
    let before_node_id = if member == "insertBefore" {
        if let Some(HostValue::Object(before)) = arguments.get(1) {
            before.id
        } else {
            0
        }
    } else {
        0
    };
    DOMOperation::Mutate {
        mutation: DOMMutation {
            mutation_type: match member {
                "appendChild" => DOMMutationType::kAppendChild,
                "insertBefore" => DOMMutationType::kInsertBefore,
                _ => DOMMutationType::kRemoveChild,
            },
            target_node_id: receiver,
            child_node_id: child.id,
            before_node_id,
            ..Default::default()
        },
        result: value(HostValue::Object(child)),
        trace: false,
        catch_dom_exception: true,
    }
}
