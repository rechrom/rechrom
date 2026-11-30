//! Element interface reads (Blink core/dom/element.cc), moved from the
//! element arm of `DOMJavaScriptBindings::get` in
//! crates/webapi/webapi/src/dom_bindings.rs, and the Element / ShadowRoot
//! methods moved from its `call` arms (dispatched by `crate::operations`).

use std::collections::HashMap;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::{type_error, value};
use webapi_bindings::idl_conversion::dom_string_argument;

use crate::operations::DOMOperation;

/// Element.className / id / tagName / localName / namespaceURI. `None` for
/// non-elements and other members.
// cpp: webapi/dom_bindings.cc:412-442
pub fn GetElementAttribute(node: &DOMNode, member: &str) -> Option<HostResult> {
    if node.Type() != DOMNodeType::kElement {
        return None;
    }
    Some(match member {
        "className" | "id" => {
            let attribute = if member == "className" { "class" } else { "id" };
            let text = node
                .FindAttribute(attribute)
                .map_or("", |attribute| &attribute.value);
            value(HostValue::String(text.into()))
        }
        "tagName" => {
            let name = if node.Namespace() == DOMNamespace::kHTML {
                node.Name().to_ascii_uppercase()
            } else {
                node.Name().into()
            };
            value(HostValue::String(name))
        }
        "localName" => value(HostValue::String(node.Name().into())),
        "namespaceURI" => value(match node.Namespace() {
            DOMNamespace::kHTML => HostValue::String("http://www.w3.org/1999/xhtml".into()),
            DOMNamespace::kSVG => HostValue::String("http://www.w3.org/2000/svg".into()),
            DOMNamespace::kMathML => {
                HostValue::String("http://www.w3.org/1998/Math/MathML".into())
            }
            DOMNamespace::kNone => HostValue::Null(JavaScriptNull),
        }),
        _ => return None,
    })
}

/// The qualified name of an attribute (Attr::name).
fn QualifiedName(attribute: &DOMAttribute) -> String {
    if attribute.prefix.is_empty() {
        attribute.local_name.clone()
    } else {
        format!("{}:{}", attribute.prefix, attribute.local_name)
    }
}

/// Element::hasAttributes / getAttributeNamesForBindings. Read canonical
/// attribute order and qualified names directly; the snapshot crosses the
/// existing immutable value boundary.
pub fn AttributeNames(document: &Document, index: usize, member: &str) -> DOMOperation {
    let node = document.Node(index);
    if node.Type() != DOMNodeType::kElement {
        return type_error("attribute methods require an element receiver").into();
    }
    if member == "hasAttributes" {
        return value(HostValue::Boolean(!node.Attributes().is_empty())).into();
    }
    let mut fields = Vec::with_capacity(node.Attributes().len() + 1);
    fields.push((
        "length".into(),
        HostValue::Number(node.Attributes().len() as f64),
    ));
    fields.extend(
        node.Attributes()
            .iter()
            .enumerate()
            .map(|(position, attribute)| {
                (position.to_string(), HostValue::String(QualifiedName(attribute)))
            }),
    );
    value(HostValue::Record(fields)).into()
}

/// NamedNodeMap (Element.attributes): one Attr record (name, localName,
/// namespaceURI, prefix, value) per attribute in canonical order, or `None`
/// for a non-element receiver. The facade owns the record wrapper ids.
pub fn AttrRecords(node: &DOMNode) -> Option<Vec<HashMap<String, HostValue>>> {
    if node.Type() != DOMNodeType::kElement {
        return None;
    }
    Some(
        node.Attributes()
            .iter()
            .map(|attribute| {
                HashMap::from([
                    ("name".into(), HostValue::String(QualifiedName(attribute))),
                    (
                        "localName".into(),
                        HostValue::String(attribute.local_name.clone()),
                    ),
                    (
                        "namespaceURI".into(),
                        if attribute.namespace_uri.is_empty() {
                            HostValue::Null(JavaScriptNull)
                        } else {
                            HostValue::String(attribute.namespace_uri.clone())
                        },
                    ),
                    (
                        "prefix".into(),
                        if attribute.prefix.is_empty() {
                            HostValue::Null(JavaScriptNull)
                        } else {
                            HostValue::String(attribute.prefix.clone())
                        },
                    ),
                    ("value".into(), HostValue::String(attribute.value.clone())),
                ])
            })
            .collect(),
    )
}

/// ShadowRoot.referenceTarget getter and setter.
// cpp: element.cc:7768-7888. The DOM owner allocates the ShadowRoot so
// style/tree-scope identity is not confined to the JavaScript wrapper's
// WeakMap.
pub fn ShadowReferenceTarget(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    if document.ShadowHost(index).is_none() {
        return type_error("referenceTarget requires a ShadowRoot").into();
    }
    if member == "__shadowReferenceTargetGet" {
        return value(
            document
                .ShadowReferenceTarget(index)
                .map_or(HostValue::Null(JavaScriptNull), |v| HostValue::String(v.into())),
        )
        .into();
    }
    let reference_target = match arguments.first() {
        Some(HostValue::String(value)) => Some(value.clone()),
        Some(HostValue::Null(_)) => None,
        _ => return type_error("referenceTarget requires a nullable DOMString").into(),
    };
    DOMOperation::Mutate(
        DOMMutation {
            mutation_type: DOMMutationType::kSetShadowReferenceTarget,
            target_node_id: receiver,
            reference_target,
            ..Default::default()
        },
        HostResult::default(),
    )
}

/// Element::attachShadow.
pub fn AttachShadow(document: &Document, receiver: u64, arguments: &[HostValue]) -> DOMOperation {
    let (Some(HostValue::String(mode)), Some(HostValue::String(slot_assignment))) =
        (arguments.first(), arguments.get(1))
    else {
        return type_error("shadow root mode is required").into();
    };
    if !matches!(mode.as_str(), "open" | "closed") {
        return type_error("shadow root mode must be open or closed").into();
    }
    if !matches!(slot_assignment.as_str(), "named" | "manual") {
        return type_error("shadow root slot assignment must be named or manual").into();
    }
    let mutation = DOMMutation {
        mutation_type: DOMMutationType::kAttachShadowRoot,
        target_node_id: receiver,
        child_node_id: document.NextNodeId(),
        name: slot_assignment.clone(),
        value: mode.clone(),
        bool_value: matches!(arguments.get(2), Some(HostValue::Boolean(true))),
        reference_target: match arguments.get(3) {
            Some(HostValue::String(value)) => Some(value.clone()),
            _ => None,
        },
        ..Default::default()
    };
    let id = mutation.child_node_id;
    DOMOperation::Mutate(mutation, value(HostValue::Object(HostObjectRef { id })))
}

/// Element::getAttribute / hasAttribute / removeAttribute / setAttribute /
/// setAttributeNS.
// cpp: webapi/dom_bindings.cc:963-995
pub fn AttributeOperation(
    document: &Document,
    index: usize,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> DOMOperation {
    let node = document.Node(index);
    if node.Type() != DOMNodeType::kElement {
        return type_error("attribute method requires an element receiver").into();
    }
    let setter = matches!(member, "setAttribute" | "setAttributeNS");
    let namespaced = member == "setAttributeNS";
    let name_argument = usize::from(namespaced);
    let name = if setter {
        dom_string_argument(arguments.get(name_argument))
    } else {
        match arguments.first() {
            Some(HostValue::String(name)) => Some(name.clone()),
            _ => None,
        }
    };
    let Some(name) = name else {
        return type_error(if setter {
            "setAttribute requires string-convertible name and value"
        } else {
            "attribute method requires a name"
        })
        .into();
    };
    let (prefix, local_name) = if namespaced {
        let mut parts = name.split(':');
        let first = parts.next().unwrap_or_default();
        match (parts.next(), parts.next()) {
            (None, _) if !first.is_empty() => (String::new(), first.to_owned()),
            (Some(local), None) if !first.is_empty() && !local.is_empty() => {
                (first.to_owned(), local.to_owned())
            }
            _ => {
                return type_error("setAttributeNS requires a valid qualified name").into();
            }
        }
    } else {
        (String::new(), name.clone())
    };
    let namespace_uri = if namespaced {
        match arguments.first() {
            Some(HostValue::Null(_)) | None => String::new(),
            Some(value) => dom_string_argument(Some(value)).unwrap_or_default(),
        }
    } else {
        String::new()
    };
    if namespaced
        && ((!prefix.is_empty() && namespace_uri.is_empty())
            || (prefix == "xml" && namespace_uri != "http://www.w3.org/XML/1998/namespace")
            || ((prefix == "xmlns" || name == "xmlns")
                && namespace_uri != "http://www.w3.org/2000/xmlns/")
            || (namespace_uri == "http://www.w3.org/2000/xmlns/"
                && prefix != "xmlns"
                && name != "xmlns"))
    {
        return type_error("setAttributeNS namespace does not match qualified name").into();
    }
    let attribute = node
        .Attributes()
        .iter()
        .find(|attribute| {
            attribute.local_name == local_name && attribute.namespace_uri == namespace_uri
        })
        .map(|attribute| attribute.value.clone());
    if member == "getAttribute" {
        let units = node
            .Attributes()
            .iter()
            .position(|attribute| {
                attribute.local_name == local_name && attribute.namespace_uri == namespace_uri
            })
            .map(|i| node.AttributesUTF16()[i].value.clone());
        return value(units.map_or(HostValue::Null(JavaScriptNull), HostValue::String16)).into();
    }
    if member == "hasAttribute" {
        return value(HostValue::Boolean(attribute.is_some())).into();
    }
    let utf16_value = if setter {
        match arguments.get(if namespaced { 2 } else { 1 }) {
            Some(HostValue::String16(units)) => Some(units.clone()),
            _ => None,
        }
    } else {
        None
    };
    let attribute_value = if let Some(units) = &utf16_value {
        String::from_utf16_lossy(units)
    } else if setter {
        let Some(text) = dom_string_argument(arguments.get(if namespaced { 2 } else { 1 }))
        else {
            return type_error("setAttribute requires string-convertible name and value").into();
        };
        text
    } else {
        String::new()
    };
    // The emitter synchronously applies the mutation to this arena; `Run`
    // invokes it after the caller released its read borrow.
    DOMOperation::Mutate {
        mutation: DOMMutation {
            mutation_type: if setter {
                DOMMutationType::kSetAttribute
            } else {
                DOMMutationType::kRemoveAttribute
            },
            target_node_id: receiver,
            name: local_name,
            prefix,
            value: attribute_value,
            utf16_value,
            namespace_uri,
            ..Default::default()
        },
        result: HostResult::default(),
        trace: true,
        catch_dom_exception: false,
    }
}
