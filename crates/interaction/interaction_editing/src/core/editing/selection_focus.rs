// Copyright 2026 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/frame_selection.cc:727-815.
use std::{cell::RefCell, cmp::Ordering, rc::Rc};

use super::{
    compare_positions,
    editing_strategy::DocumentTree,
    position::{Position, PositionTree},
};

/// FrameSelection::SetFocusedNodeIfNeeded, frame_selection.cc:1283-1313.
/// The host supplies only the existing visible selection and focus owners;
/// the flat-tree parent walk reads the frame's live Document (its owner and
/// node ids, Blink's `Member<Element>`).
pub trait FocusedNodeSelectionSource {
    fn DocumentOwner(&self) -> &Rc<RefCell<dom::DOM>>;
    fn UpdateStyleAndLayoutForSelection(&self);
    fn VisibleSelectionIsNone(&self) -> bool;
    fn FrameIsFocused(&self) -> bool;
    fn VisibleSelectionRootEditableElement(&self) -> Option<u64>;
    fn UpdateStyleAndLayoutTree(&self);
    fn IsFocusable(&self, element: u64) -> bool;
    fn IsFrameElement(&self, element: u64) -> bool;
    fn SetFocusedElement(&self, element: u64);
    fn ClearFocusedElement(&self);
}
/// FlatTreeTraversal::ParentElement of a live element.
fn FlatTreeParentElement(owner: &Rc<RefCell<dom::DOM>>, element: u64) -> Option<u64> {
    let owner = owner.borrow();
    let document = owner.GetDocument();
    let parent = document.FlatTreeParentElement(document.FindNodeById(element)?)?;
    Some(document.Node(parent).Id())
}
pub fn SetFocusedNodeIfNeeded<D: FocusedNodeSelectionSource>(source: &D) {
    source.UpdateStyleAndLayoutForSelection();
    if source.VisibleSelectionIsNone() || !source.FrameIsFocused() {
        return;
    }
    let Some(mut target) = source.VisibleSelectionRootEditableElement() else {
        return;
    };
    source.UpdateStyleAndLayoutTree();
    loop {
        if source.IsFocusable(target) && !source.IsFrameElement(target) {
            source.SetFocusedElement(target);
            return;
        }
        let Some(parent) = FlatTreeParentElement(source.DocumentOwner(), target) else {
            break;
        };
        target = parent;
    }
    source.ClearFocusedElement();
}

/// A visible selection contributes only its original two flat-tree positions.
/// Positions retain native node/offset/anchor identity, not a projected tree.
pub struct SelectionFocusRange<P> {
    pub start: P,
    pub end: P,
}
/// FrameSelection::SelectionHasFocus's layout-dependent reads: the visible
/// selection, focusability and VisiblePosition canonicalization. Tree,
/// editability, shadow and text-control facts are read from `GetDocument()`
/// directly; nodes are that Document's node ids.
pub trait SelectionFocusDOM {
    fn GetDocument(&self) -> &dom::Document;
    fn UpdateStyleAndLayoutForSelection(&self);
    fn VisibleFlatSelection(&self) -> Option<SelectionFocusRange<Position<u64>>>;
    fn FocusedElement(&self) -> Option<u64>;
    fn IsScrollControlOrMarkerGroupPseudo(&self, node: u64) -> bool;
    fn SelectionAndFocusedVisiblePositionMatchEnabled(&self) -> bool;
    fn IsFocusable(&self, node: u64) -> bool;
    fn VisiblePositionDeepEquivalent(&self, position: &Position<u64>) -> Option<Position<u64>>;
    fn GetFocusableArea(&self, node: u64) -> Option<u64>;
}
/// Node::ContainsIncludingHostElements: the ancestor chain crosses shadow
/// roots to their hosts.
pub fn ContainsIncludingHostElements(
    document: &dom::Document,
    ancestor: u64,
    mut node: u64,
) -> bool {
    loop {
        if node == ancestor {
            return true;
        }
        let Some(index) = document.FindNodeById(node) else {
            return false;
        };
        let Some(parent) = document
            .Node(index)
            .Parent()
            .or_else(|| document.ShadowHost(index))
        else {
            return false;
        };
        node = document.Node(parent).Id();
    }
}
fn IsTextControl(document: &dom::Document, node: u64) -> bool {
    document.FindNodeById(node).is_some_and(|i| {
        matches!(
            document.FormControlClass(i),
            Some(dom::DOMFormControlClass::Input | dom::DOMFormControlClass::TextArea)
        )
    })
}
fn IsEditable(document: &dom::Document, node: u64) -> bool {
    foundation::editable::IsEditable(
        &dom::persistent_document::DOMEditableFacts(document),
        node,
        foundation::editable::EditableFeatures::default(),
    )
}
fn TreeScope(document: &dom::Document, node: u64) -> u64 {
    let index = document.FindNodeById(node).expect("live tree-scope node");
    document.Node(document.TreeScopeRoot(index)).Id()
}
fn IsElement(document: &dom::Document, node: u64) -> bool {
    document
        .FindNodeById(node)
        .is_some_and(|i| document.Node(i).Type() == dom::DOMNodeType::kElement)
}
fn DelegatesFocus(document: &dom::Document, node: u64) -> bool {
    document
        .FindNodeById(node)
        .is_some_and(|i| document.ShadowRootDelegatesFocus(i))
}
/// `IsA<ShadowRoot>(current->parentNode())`.
fn ParentIsShadowRoot(document: &dom::Document, node: u64) -> bool {
    DocumentTree::DOM(document)
        .Parent(&node)
        .and_then(|parent| document.FindNodeById(parent))
        .is_some_and(|parent| document.ShadowHost(parent).is_some())
}
pub fn SelectionHasFocus<D: SelectionFocusDOM>(dom: &D) -> bool {
    dom.UpdateStyleAndLayoutForSelection();
    let document = dom.GetDocument();
    let flat = DocumentTree::Flat(document);
    let Some(selection) = dom.VisibleFlatSelection() else {
        return false;
    };
    let Some(mut current) = selection.start.ComputeContainerNode(&flat) else {
        return false;
    };
    let focused_element = dom.FocusedElement();
    let Some(focused) = focused_element
        .or_else(|| document.DocumentElement().map(|i| document.Node(i).Id()))
    else {
        return false;
    };
    if dom.IsScrollControlOrMarkerGroupPseudo(focused) {
        return false;
    }
    if IsTextControl(document, focused)
        && ContainsIncludingHostElements(document, focused, current)
    {
        return true;
    }
    let focused_position = Position::FirstPositionInNode(focused);
    if compare_positions::CompareFlatPositions(&flat, &selection.start, &focused_position)
        .is_some_and(|order| order != Ordering::Greater)
        && compare_positions::CompareFlatPositions(&flat, &selection.end, &focused_position)
            .is_some_and(|order| order != Ordering::Less)
    {
        return true;
    }
    if dom.SelectionAndFocusedVisiblePositionMatchEnabled()
        && focused_element.is_some()
        && dom.IsFocusable(focused)
        && !IsEditable(document, focused)
        && dom
            .VisiblePositionDeepEquivalent(&focused_position)
            .as_ref()
            == Some(&selection.start)
    {
        return true;
    }
    let editable = IsEditable(document, current);
    let mut tree_scope = TreeScope(document, current);
    loop {
        if editable && !IsEditable(document, current) && tree_scope == TreeScope(document, current)
        {
            return false;
        }
        if current == focused {
            return true;
        }
        if IsElement(document, current)
            && DelegatesFocus(document, current)
            && dom.GetFocusableArea(current) == Some(focused)
        {
            return true;
        }
        let stepping_out = tree_scope == TreeScope(document, current)
            && ParentIsShadowRoot(document, current);
        let Some(parent) = flat.Parent(&current) else {
            return false;
        };
        current = parent;
        if stepping_out {
            tree_scope = TreeScope(document, current);
        }
    }
}

/// Source frame_selection.cc:818-837. Queries borrow the same visible and raw
/// selection identities; no selection model is copied into focus calculation.
pub trait SelectionHiddenDOM: SelectionFocusDOM {
    fn RawSelectionIsRange(&self) -> bool;
    fn VisibleDomSelectionStartContainerNode(&self) -> Option<u64>;
}
/// `EnclosingTextControl(start) != nullptr`, text_control_element.cc: the
/// node's OwnerShadowHost is a text control whose UserAgentShadowRoot is the
/// node's ContainingShadowRoot.
fn HasEnclosingTextControl(document: &dom::Document, node: u64) -> bool {
    let Some(index) = document.FindNodeById(node) else {
        return false;
    };
    let root = document.TreeScopeRoot(index);
    let Some(host) = document.ShadowHost(root) else {
        return false;
    };
    IsTextControl(document, document.Node(host).Id())
        && document.ShadowRoot(host) == Some(root)
        && document.ShadowRootMode(root)
            == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
}
pub fn IsHidden<D: SelectionHiddenDOM>(dom: &D) -> bool {
    if SelectionHasFocus(dom) {
        return false;
    }
    let Some(start) = dom.VisibleDomSelectionStartContainerNode() else {
        return true;
    };
    if !dom.RawSelectionIsRange() {
        return true;
    }
    HasEnclosingTextControl(dom.GetDocument(), start)
}
