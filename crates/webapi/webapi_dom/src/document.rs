//! Document interface reads (Blink core/dom/document.cc), moved from the
//! document arm of `DOMJavaScriptBindings::get` in
//! crates/webapi/webapi/src/dom_bindings.rs. `activeElement` and
//! `currentScript` read binding/frame state and stay in the facade.

use dom::persistent_document::{DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::value;

use crate::node::NodeReference;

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
