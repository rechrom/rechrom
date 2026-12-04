//! HTMLElement.innerText's setter (Chromium core/html/html_element.cc at
//! 6c1d401f, HTMLElement::setInnerText:1033-1053 with TextToFragment:
//! 972-1009) over the DOM owner's mutations. The getter is
//! ElementInnerTextCollector over the layout tree, answered by the Page's
//! `doors::ReadInnerText`.

use std::cell::RefCell;

use dom::dom_mutation::{DOMMutation, DOMMutationType, DOMNodeInsertion, DOMNodeOrString};
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::DOM;
use javascript::javascript_runtime::{HostObjectId, HostResult};
use webapi_bindings::host_result::type_error;

/// Element::innerText (element_inner_text.cc:502-513) through the Page's
/// ElementInnerTextCollector door; without a Page, the textContent of an
/// element that is not being rendered.
pub fn InnerText(
    document_owner: &RefCell<DOM>,
    read: Option<&mut crate::doors::ReadInnerText>,
    element: HostObjectId,
) -> HostResult {
    // The wrapper's native Element (read before the door, which borrows
    // the Document itself).
    let native = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        document.FindNodeById(element).and_then(|index| document.ElementHandle(index))
    };
    let units = read
        .zip(native)
        .and_then(|(read, native)| read(native))
        .or_else(|| {
            let owner = document_owner.borrow();
            let document = owner.GetDocument();
            document
                .FindNodeById(element)
                .map(|index| document.TextContentUTF16(index).to_vec())
        })
        .unwrap_or_default();
    webapi_bindings::host_result::value(javascript::javascript_runtime::HostValue::String16(units.into()))
}

/// HTMLElement::setInnerText on the HTML element `element`: text without a
/// line break replaces the children with one Text (ReplaceChildrenWithText;
/// empty text removes them), otherwise the children become TextToFragment's
/// Text nodes and <br> elements (ReplaceChildrenWithFragment). Each
/// mutation is emitted (applied) before the next is computed, so a new
/// <br>'s node id is the document's next one.
pub fn SetInnerText(
    document_owner: &RefCell<DOM>,
    element: HostObjectId,
    text: &[u16],
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let document_id = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(element) else {
            return type_error("Illegal invocation");
        };
        let node = document.Node(index);
        if node.Type() != DOMNodeType::kElement || node.Namespace() != DOMNamespace::kHTML {
            return type_error("Illegal invocation");
        }
        node.OwnerDocumentNode()
            .map(|owner| owner.Id())
            .unwrap_or_else(|| document.Node(document.Root()).Id())
    };
    let is_break = |unit: &u16| *unit == u16::from(b'\n') || *unit == u16::from(b'\r');
    if !text.iter().any(is_break) {
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: element,
            value: String::from_utf16_lossy(text),
            utf16_value: Some(text.to_vec().into()),
            ..Default::default()
        });
        return HostResult::default();
    }
    // TextToFragment: Text runs between line breaks, a <br> for each
    // break, "\r\n" one break.
    let mut nodes = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = start;
        while end < text.len() && !is_break(&text[end]) {
            end += 1;
        }
        if end > start {
            nodes.push(DOMNodeOrString::String(text[start..end].to_vec().into()));
        }
        if end == text.len() {
            break;
        }
        let br = document_owner.borrow().GetDocument().NextNodeId();
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kCreateElement,
            target_node_id: document_id,
            child_node_id: br,
            name: "br".into(),
            ..Default::default()
        });
        nodes.push(DOMNodeOrString::Node(br));
        if text[end] == u16::from(b'\r') && text.get(end + 1) == Some(&u16::from(b'\n')) {
            end += 1;
        }
        start = end + 1;
    }
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kInsertNodes,
        target_node_id: element,
        source_node_id: document_id,
        nodes,
        insertion: DOMNodeInsertion::ReplaceChildren,
        ..Default::default()
    });
    HostResult::default()
}
