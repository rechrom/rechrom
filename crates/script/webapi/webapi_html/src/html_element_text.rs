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
    if !text.iter().any(IsBreak) {
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: element,
            value: String::from_utf16_lossy(text),
            utf16_value: Some(text.to_vec().into()),
            ..Default::default()
        });
        return HostResult::default();
    }
    let nodes = TextToFragment(document_owner, document_id, text, emit);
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

fn IsBreak(unit: &u16) -> bool {
    *unit == u16::from(b'\n') || *unit == u16::from(b'\r')
}

/// HTMLElement::TextToFragment (html_element.cc:972-1009): Text runs
/// between line breaks and a <br> (created now, through `emit`) for each
/// break, "\r\n" one break; answered as the insertion's node list.
fn TextToFragment(
    document_owner: &RefCell<DOM>,
    document_id: HostObjectId,
    text: &[u16],
    emit: &mut dyn FnMut(&DOMMutation),
) -> Vec<DOMNodeOrString> {
    let is_break = IsBreak;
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
    nodes
}

/// The DOMException HTMLElement::setOuterText (html_element.cc:1055-1089)
/// throws before changing anything: NoModificationAllowedError without a
/// parent, and ContainerNode::ReplaceChild's HierarchyRequestError for a
/// Document parent (a Text or DocumentFragment of Text and <br> cannot be
/// a Document's child). `None` when the setter can run.
pub fn OuterTextException(
    document_owner: &RefCell<DOM>,
    element: HostObjectId,
) -> Option<(&'static str, &'static str)> {
    let owner = document_owner.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(element)?;
    let Some(parent) = document.Node(index).Parent() else {
        return Some(("NoModificationAllowedError", "The element has no parent."));
    };
    if document.Node(parent).Type() == DOMNodeType::kDocument {
        return Some((
            "HierarchyRequestError",
            "Nodes of type '#text' may not be inserted inside nodes of type '#document'.",
        ));
    }
    None
}

/// HTMLElement::setOuterText (html_element.cc:1055-1089) on the HTML
/// element `element`, whose parent `OuterTextException` checked: the text
/// (or TextToFragment's nodes when it has a line break) replaces the
/// element (ParentNode::ReplaceChild), then the node before the old next
/// sibling and the old previous sibling are each merged with a following
/// Text sibling (MergeWithNextTextNode, serialization.cc:770-781). Each
/// mutation is emitted (applied) before the next is computed.
pub fn SetOuterText(
    document_owner: &RefCell<DOM>,
    element: HostObjectId,
    text: &[u16],
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let (document_id, parent, prev, next) = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        let Some(index) = document.FindNodeById(element) else {
            return type_error("Illegal invocation");
        };
        let node = document.Node(index);
        if node.Type() != DOMNodeType::kElement || node.Namespace() != DOMNamespace::kHTML {
            return type_error("Illegal invocation");
        }
        let Some(parent) = node.Parent() else {
            return HostResult::default();
        };
        let siblings = document.Node(parent).Children();
        let position = siblings.iter().position(|&child| child == index);
        let sibling = |offset: isize| {
            position
                .and_then(|position| position.checked_add_signed(offset))
                .and_then(|position| siblings.get(position))
                .map(|&sibling| document.Node(sibling).Id())
        };
        let document_id = node
            .OwnerDocumentNode()
            .map(|owner| owner.Id())
            .unwrap_or_else(|| document.Node(document.Root()).Id());
        (document_id, document.Node(parent).Id(), sibling(-1), sibling(1))
    };
    // Text::Create for text without a line break, else TextToFragment.
    let nodes = if text.iter().any(IsBreak) {
        TextToFragment(document_owner, document_id, text, emit)
    } else {
        vec![DOMNodeOrString::String(text.to_vec().into())]
    };
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kInsertNodes,
        target_node_id: parent,
        child_node_id: element,
        source_node_id: document_id,
        nodes,
        insertion: DOMNodeInsertion::ReplaceWith,
        ..Default::default()
    });
    // `next ? next->previousSibling() : nullptr`, then `prev`.
    let before_next = next.and_then(|next| {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(next)?;
        let parent = document.Node(index).Parent()?;
        let siblings = document.Node(parent).Children();
        let position = siblings.iter().position(|&child| child == index)?;
        position
            .checked_sub(1)
            .map(|previous| document.Node(siblings[previous]).Id())
    });
    for text_node in before_next.into_iter().chain(prev) {
        MergeWithNextTextNode(document_owner, text_node, emit);
    }
    HostResult::default()
}

/// MergeWithNextTextNode (core/editing/serializers/serialization.cc:770-781):
/// a Text node followed by a Text sibling appends that sibling's data and
/// removes the sibling.
fn MergeWithNextTextNode(
    document_owner: &RefCell<DOM>,
    text_node: HostObjectId,
    emit: &mut dyn FnMut(&DOMMutation),
) {
    let merge = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        let merge = (|| {
            let index = document.FindNodeById(text_node)?;
            if document.Node(index).Type() != DOMNodeType::kText {
                return None;
            }
            let parent = document.Node(index).Parent()?;
            let siblings = document.Node(parent).Children();
            let position = siblings.iter().position(|&child| child == index)?;
            let next = *siblings.get(position + 1)?;
            if document.Node(next).Type() != DOMNodeType::kText {
                return None;
            }
            let length = document.Node(index).Data().encode_utf16().count();
            let data: Vec<u16> = document.Node(next).Data().encode_utf16().collect();
            Some((
                document.Node(parent).Id(),
                document.Node(next).Id(),
                length,
                data,
            ))
        })();
        merge
    };
    let Some((parent, next, length, data)) = merge else {
        return;
    };
    // text_node->appendData(text_next->data()).
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kReplaceCharacterData,
        target_node_id: text_node,
        offset: length,
        count: 0,
        value: String::from_utf16_lossy(&data),
        utf16_value: Some(data.into()),
        ..Default::default()
    });
    // text_next->remove().
    emit(&DOMMutation {
        mutation_type: DOMMutationType::kRemoveChild,
        target_node_id: parent,
        child_node_id: next,
        ..Default::default()
    });
}
