//! CaretPosition (idl/caret_position.idl): Blink
//! core/css/cssom/caret_position.cc at 6c1d401fcca5. Document::
//! caretPositionFromPoint creates it with the hit position's anchor node and
//! offset (Document::CreateCaretPosition, document.cc:1172-1175); offsetNode
//! and offset map a position inside a text control's inner editor to the
//! text control and its value index when read. getClientRect is a host
//! member: the facade runs the Page's range geometry door over the
//! collapsed range at the position.

use std::rc::Rc;

use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{IDLOperation, IDLResult};

use crate::idl::*;
use crate::wrappers::{DOMWrapperStore, NativeOf};

/// CaretPosition (caret_position.h): node_ and offset_.
pub struct CaretPositionOwner {
    pub node_id: u64,
    pub offset: usize,
}

/// `new CaretPosition(node, offset)` in the Window's wrapper store.
pub fn CreateCaretPosition(store: &dyn DOMWrapperStore, node_id: u64, offset: usize) -> HostObjectRef {
    store.Wrap("CaretPosition", Rc::new(CaretPositionOwner { node_id, offset }))
}

/// EnclosingTextControl (text_control_element.cc): the owner shadow host of
/// `node` when it is a text control and `node` lies in its user-agent
/// shadow tree; returned with the host's inner editor.
pub fn EnclosingTextControl(document: &Document, node: usize) -> Option<(usize, usize)> {
    let root = document.ContainingShadowRoot(node)?;
    let host = document.ShadowHost(root)?;
    let editor = document.TextControlInnerEditorElement(host)?;
    Some((host, editor))
}

/// TextControlElement::IndexForPosition (text_control_element.cc): the
/// value index of (`container`, `offset`) inside `editor`: the code units
/// of the editor's text before the position, a hard <br> counting one and
/// the placeholder break none. 0 for a position outside the editor.
pub fn IndexForPosition(document: &Document, editor: usize, container: usize, offset: usize) -> usize {
    let length = |child: usize| -> usize {
        let node = document.Node(child);
        if node.Type() == dom::persistent_document::DOMNodeType::kText {
            document.CharacterDataUTF16(child).len()
        } else if node.IsHTMLElement("br") && !document.TextControlIsPlaceholderBreak(child) {
            1
        } else {
            0
        }
    };
    let children = document.Node(editor).Children();
    if container == editor {
        return children.iter().take(offset).map(|&child| length(child)).sum();
    }
    // The editor child holding the position.
    let mut child = container;
    while document.Node(child).Parent() != Some(editor) {
        match document.Node(child).Parent() {
            Some(parent) => child = parent,
            None => return 0,
        }
    }
    let before: usize = children
        .iter()
        .take_while(|&&sibling| sibling != child)
        .map(|&sibling| length(sibling))
        .sum();
    let within = if child == container
        && document.Node(container).Type() == dom::persistent_document::DOMNodeType::kText
    {
        offset
    } else {
        0
    };
    before + within
}

/// One generated CaretPosition member on wrapper `receiver`.
pub struct CaretPositionBinding<'a> {
    pub document: &'a Document,
    pub store: &'a dyn DOMWrapperStore,
    pub receiver: u64,
}

impl CaretPositionBinding<'_> {
    fn Owner(&self) -> IDLResult<Rc<CaretPositionOwner>> {
        NativeOf::<CaretPositionOwner>(self.store, self.receiver)
    }
}

impl CaretPositionImpl for CaretPositionBinding<'_> {
    // cpp: caret_position.cc CaretPosition::offsetNode.
    fn offsetNode(&self) -> IDLResult<HostObjectRef> {
        let owner = self.Owner()?;
        let id = self
            .document
            .FindNodeById(owner.node_id)
            .and_then(|node| EnclosingTextControl(self.document, node))
            .map_or(owner.node_id, |(host, _)| self.document.Node(host).Id());
        Ok(HostObjectRef { id })
    }

    // cpp: caret_position.cc CaretPosition::offset.
    fn offset(&self) -> IDLResult<u32> {
        let owner = self.Owner()?;
        let Some(node) = self.document.FindNodeById(owner.node_id) else {
            return Ok(owner.offset as u32);
        };
        Ok(match EnclosingTextControl(self.document, node) {
            Some((_, editor)) => IndexForPosition(self.document, editor, node, owner.offset),
            None => owner.offset,
        } as u32)
    }
}

/// Dispatch one generated CaretPosition member.
pub fn DispatchCaretPosition(
    document: &Document,
    store: &dyn DOMWrapperStore,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = CaretPositionBinding {
        document,
        store,
        receiver,
    };
    crate::idl::DispatchCaretPosition(&mut binding, operation, member, arguments)
}
