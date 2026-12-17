//! HTMLOptionsCollection's mutators (Chromium core/html/forms/
//! html_options_collection.cc:73-109 at 6c1d401f), which forward to the
//! owner HTMLSelectElement (html_select_element.cc: add 246-283, remove
//! 285-288, SetOption 565-604, setLength 606-650). Each step emits one DOM
//! mutation and the next step reads the tree it left, as Blink's
//! InsertBefore / AppendChild / RemoveChild calls run one after another.

use std::cell::RefCell;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use dom::{Document, DOM};
use javascript::javascript_runtime::{HostObjectId, HostResult, HostValue};
use webapi_bindings::host_result::type_error;

/// The wrapper id of an element argument (lent with its native owner or
/// not). An element of another Document's bindings names no node of this
/// Document (its id counts in its own arena; cross-document adoption is not
/// implemented), so it is no element here.
fn ObjectId(value: &HostValue) -> Option<HostObjectId> {
    match value {
        HostValue::Object(object) => Some(object.id),
        HostValue::Retained(..)
            if webapi_bindings::native_reference::NamesNodeOfAnotherDocument(value) =>
        {
            None
        }
        HostValue::Retained(_, inner) => ObjectId(inner),
        _ => None,
    }
}

/// HTMLSelectElement::kMaxListItems.
const MAX_LIST_ITEMS: usize = 100_000;

fn IsHTML(document: &Document, node: usize, name: &str) -> bool {
    let value = document.Node(node);
    value.Type() == DOMNodeType::kElement
        && value.Namespace() == DOMNamespace::kHTML
        && value.Name() == name
}

/// HTMLSelectElement::GetOptionList: the option children and the options of
/// optgroup children, in tree order.
fn OptionList(document: &Document, select: usize) -> Vec<usize> {
    let mut options = Vec::new();
    for &child in document.Node(select).Children() {
        if IsHTML(document, child, "option") {
            options.push(child);
        } else if IsHTML(document, child, "optgroup") {
            options.extend(
                document
                    .Node(child)
                    .Children()
                    .iter()
                    .copied()
                    .filter(|option| IsHTML(document, *option, "option")),
            );
        }
    }
    options
}

/// The select arena index and its option ids.
fn Options(document_owner: &RefCell<DOM>, select: HostObjectId) -> Option<(usize, Vec<u64>)> {
    let owner = document_owner.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(select)?;
    if !IsHTML(document, index, "select") {
        return None;
    }
    let options = OptionList(document, index)
        .into_iter()
        .map(|option| document.Node(option).Id())
        .collect();
    Some((index, options))
}

fn RemoveOption(document_owner: &RefCell<DOM>, option: u64, emit: &mut dyn FnMut(&DOMMutation)) {
    let parent = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(option)
            .and_then(|index| document.Node(index).Parent())
            .map(|parent| document.Node(parent).Id())
    };
    if let Some(parent) = parent {
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kRemoveChild,
            target_node_id: parent,
            child_node_id: option,
            ..Default::default()
        });
    }
}

/// Whether `id` is an HTML <select> of the document (an HTMLSelectElement
/// receiver of add / remove).
pub fn IsSelect(document_owner: &RefCell<DOM>, id: HostObjectId) -> bool {
    Options(document_owner, id).is_some()
}

/// HTMLSelectElement::remove() (html_select_element.idl:51, the ChildNode
/// overload; node.cc Node::remove): the select leaves its parent.
pub fn RemoveSelf(
    document_owner: &RefCell<DOM>,
    select: HostObjectId,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    RemoveOption(document_owner, select, emit);
    HostResult::default()
}

/// HTMLSelectElement::add: `element` (an option or optgroup) is inserted
/// before `before` (an HTMLElement, or the index of an option whose parent
/// becomes the container; null or missing appends to the select).
pub fn Add(
    document_owner: &RefCell<DOM>,
    select: HostObjectId,
    element: &HostValue,
    before: &HostValue,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let Some((_, options)) = Options(document_owner, select) else {
        return type_error("Illegal invocation");
    };
    let Some(element) = ObjectId(element) else {
        return type_error("parameter 1 is not of type 'HTMLOptionElement or HTMLOptGroupElement'.");
    };
    let (container, before) = match before {
        before if ObjectId(before).is_some() => (select, ObjectId(before)),
        HostValue::Number(index) => {
            let option = (*index >= 0.0)
                .then(|| options.get(*index as usize).copied())
                .flatten();
            let parent = option.and_then(|option| {
                let owner = document_owner.borrow();
                let document = owner.GetDocument();
                document
                    .FindNodeById(option)
                    .and_then(|index| document.Node(index).Parent())
                    .map(|parent| document.Node(parent).Id())
            });
            (parent.unwrap_or(select), option)
        }
        _ => (select, None),
    };
    emit(&DOMMutation {
        mutation_type: if before.is_some() {
            DOMMutationType::kInsertBefore
        } else {
            DOMMutationType::kAppendChild
        },
        target_node_id: container,
        child_node_id: element,
        before_node_id: before.unwrap_or(0),
        ..Default::default()
    });
    HostResult::default()
}

/// HTMLSelectElement::remove(long): the option at `index`, if any, removes
/// itself.
pub fn Remove(
    document_owner: &RefCell<DOM>,
    select: HostObjectId,
    index: f64,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let Some((_, options)) = Options(document_owner, select) else {
        return type_error("Illegal invocation");
    };
    if index >= 0.0 {
        if let Some(option) = options.get(index as usize) {
            RemoveOption(document_owner, *option, emit);
        }
    }
    HostResult::default()
}

/// HTMLSelectElement::setLength: new empty options are appended to the
/// select, or the options past `length` removed (a length past
/// kMaxListItems is ignored, with Blink's console warning not reported).
pub fn SetLength(
    document_owner: &RefCell<DOM>,
    select: HostObjectId,
    length: usize,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let Some((index, options)) = Options(document_owner, select) else {
        return type_error("Illegal invocation");
    };
    if length > options.len() && length > MAX_LIST_ITEMS {
        return HostResult::default();
    }
    if length < options.len() {
        for option in &options[length..] {
            RemoveOption(document_owner, *option, emit);
        }
        return HostResult::default();
    }
    for _ in options.len()..length {
        let (document_id, option) = {
            let owner = document_owner.borrow();
            let document = owner.GetDocument();
            let document_id = document
                .Node(index)
                .OwnerDocumentNode()
                .map(|owner| owner.Id())
                .unwrap_or_else(|| document.Node(document.Root()).Id());
            (document_id, document.NextNodeId())
        };
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kCreateElement,
            target_node_id: document_id,
            child_node_id: option,
            name: "option".into(),
            ..Default::default()
        });
        emit(&DOMMutation {
            mutation_type: DOMMutationType::kAppendChild,
            target_node_id: select,
            child_node_id: option,
            ..Default::default()
        });
    }
    HostResult::default()
}

/// HTMLOptionsCollection::AnonymousIndexedSetter -> HTMLSelectElement::
/// SetOption: null removes the option at `index`; an option replaces it
/// (inserted before the next one) or, past the end, is appended after
/// empty options fill the gap.
pub fn SetOption(
    document_owner: &RefCell<DOM>,
    select: HostObjectId,
    index: usize,
    option: &HostValue,
    emit: &mut dyn FnMut(&DOMMutation),
) -> HostResult {
    let Some((_, options)) = Options(document_owner, select) else {
        return type_error("Illegal invocation");
    };
    if ObjectId(option).is_none() {
        return Remove(document_owner, select, index as f64, emit);
    };
    if index > options.len() && index >= MAX_LIST_ITEMS {
        return HostResult::default();
    }
    let mut before = HostValue::default();
    if index > options.len() {
        let result = SetLength(document_owner, select, index, emit);
        if result.exception.is_some() {
            return result;
        }
    } else if index < options.len() {
        if let Some(next) = options.get(index + 1) {
            before = HostValue::Object(javascript::javascript_runtime::HostObjectRef { id: *next });
        }
        RemoveOption(document_owner, options[index], emit);
    }
    Add(document_owner, select, option, &before, emit)
}
