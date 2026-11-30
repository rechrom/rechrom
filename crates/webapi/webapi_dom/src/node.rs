//! Node interface reads (Blink core/dom/node.cc, character_data.cc,
//! processing_instruction.cc), moved from the free functions and the
//! `nodeType` .. `lastChild` arms of `DOMJavaScriptBindings::get` in
//! crates/webapi/webapi/src/dom_bindings.rs. The facade keeps the host-call
//! dispatch and calls `GetNodeAttribute` after its own receiver routing.

use dom::persistent_document::{DOMNamespace, DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::value;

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
pub fn NodeName(node_type: DOMNodeType, name: &str, namespace: DOMNamespace) -> String {
    match node_type {
        DOMNodeType::kDocument => "#document".into(),
        DOMNodeType::kText => "#text".into(),
        DOMNodeType::kComment => "#comment".into(),
        DOMNodeType::kDocumentFragment => "#document-fragment".into(),
        DOMNodeType::kElement if namespace == DOMNamespace::kHTML => name.to_ascii_uppercase(),
        _ => name.into(),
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
        "nodeName" => value(HostValue::String(if node.IsCDATASection() {
            "#cdata-section".into()
        } else {
            NodeName(node.Type(), node.Name(), node.Namespace())
        })),
        "textContent"
            if matches!(
                node.Type(),
                DOMNodeType::kDocument | DOMNodeType::kDocumentType
            ) =>
        {
            value(HostValue::Null(JavaScriptNull))
        }
        "textContent" => value(HostValue::String(TextContent(document, index))),
        "data" if IsCharacterData(node.Type()) => value(HostValue::String(node.Data().into())),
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
