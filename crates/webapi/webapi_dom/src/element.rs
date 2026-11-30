//! Element interface reads (Blink core/dom/element.cc), moved from the
//! element arm of `DOMJavaScriptBindings::get` in
//! crates/webapi/webapi/src/dom_bindings.rs.

use dom::persistent_document::{DOMNamespace, DOMNode, DOMNodeType};
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::value;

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
