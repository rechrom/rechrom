// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/dom/element.cc:8345-8403 (GetFocusableArea, GetFocusDelegate),
// element.cc:8954-8975,8994-9017 (IsMouseFocusable, IsShadowHostWith
// DelegatesFocus, IsFocusedElementInDocument), core/dom/node.cc
// (Node::IsDescendantOf) and core/input/mouse_event_manager.cc:541-639
// (the Element leaves MouseEventManager::HandleMouseFocus reads).
//
// ◆ FocusUnit: the Element focus queries of HandleMouseFocus answered by the
// Document's focus owner over the live Document, its focused element and its
// resident Layout. Each query borrows the Document for its own duration only.

use dom::Document;

use super::{
    document_focus::DocumentFocus,
    element_focusability::ElementFocusability,
    focus_delegate,
};
use crate::core::page::focus_navigation_owner::PageFocusNavigation;

/// The Document's tree and focusability as the focus-delegate lookups
/// (Element::GetFocusableArea / GetFocusDelegate, ContainerNode::
/// GetAutofocusDelegate) and the dialog focus steps read them. Each query
/// borrows the Document for its own duration only, so the dialog steps'
/// focus writes run between queries.
pub struct DocumentFocusDelegates<'a> {
    focus: &'a DocumentFocus,
    /// The frame's FocusController, for GetFocusDelegate's AdjustedTabIndex.
    navigation: Option<&'a PageFocusNavigation>,
}
impl DocumentFocusDelegates<'_> {
    fn Read<T>(&self, read: impl FnOnce(&Document) -> T) -> T {
        let owner = self.focus.DOMOwner().borrow();
        read(owner.GetDocument())
    }
    fn Node<T>(&self, node: u64, read: impl FnOnce(&Document, usize) -> T) -> Option<T> {
        self.Read(|document| document.FindNodeById(node).map(|index| read(document, index)))
    }
}
// The focus-delegate lookups' DOM, flat-tree and focusability reads.
impl DocumentFocusDelegates<'_> {
    pub fn ShadowRoot(&self, node: u64) -> Option<u64> {
        self.Node(node, |d, n| d.ShadowRoot(n).map(|root| d.Node(root).Id()))
            .flatten()
    }
    pub fn ShadowRootIsUserAgent(&self, root: u64) -> bool {
        self.Node(root, |d, root| {
            d.ShadowRootMode(root) == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
        })
        .unwrap_or(false)
    }
    pub fn DelegatesFocus(&self, node: u64) -> bool {
        self.Node(node, |d, n| d.ShadowRootDelegatesFocus(n))
            .unwrap_or(false)
    }
    pub fn FocusedElement(&self) -> Option<u64> {
        self.focus.FocusedNodeId()
    }
    pub fn ShadowIncludingInclusiveAncestor(&self, ancestor: u64, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(ancestor)
                .zip(d.FindNodeById(node))
                .is_some_and(|(ancestor, node)| d.IsShadowIncludingInclusiveAncestor(ancestor, node))
        })
    }
    pub fn NextElement(&self, root: u64, after: Option<u64>) -> Option<u64> {
        self.Read(|d| {
            let next = d.NextPopupCollectionElement(
                d.FindNodeById(root)?,
                after.and_then(|id| d.FindNodeById(id)),
            )?;
            Some(d.Node(next).Id())
        })
    }
    pub fn FirstFlatChild(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            let first = *d.FlatTreeChildren(d.FindNodeById(node)?).first()?;
            Some(d.Node(first).Id())
        })
    }
    pub fn NextFlatNode(&self, node: u64, root: u64, skip_children: bool) -> Option<u64> {
        self.Read(|d| {
            let mut current = d.FindNodeById(node)?;
            let root = d.FindNodeById(root)?;
            if !skip_children {
                if let Some(&child) = d.FlatTreeChildren(current).first() {
                    return Some(d.Node(child).Id());
                }
            }
            while current != root {
                let parent = d.FlatTreeParent(current)?;
                let children = d.FlatTreeChildren(parent);
                let index = children.iter().position(|&n| n == current)?;
                if let Some(&next) = children.get(index + 1) {
                    return Some(d.Node(next).Id());
                }
                current = parent;
            }
            None
        })
    }
    pub fn IsElement(&self, node: u64) -> bool {
        self.Node(node, |d, n| d.Node(n).Type() == dom::DOMNodeType::kElement)
            .unwrap_or(false)
    }
    pub fn IsDialog(&self, node: u64) -> bool {
        self.Node(node, |d, n| d.Node(n).IsHTMLElement("dialog"))
            .unwrap_or(false)
    }
    pub fn IsAutofocusable(&self, node: u64) -> bool {
        self.Node(node, |d, n| {
            let node = d.Node(n);
            matches!(node.Namespace(), dom::DOMNamespace::kHTML | dom::DOMNamespace::kSVG)
                && node.FindAttribute("autofocus").is_some()
        })
        .unwrap_or(false)
    }
    // Element::IsFocusable (element.cc, IsFocusableStyle with
    // UpdateBehavior::kStyleAndLayout) brings the element's style and layout
    // tree up to date first. Here the LayoutObject fact is the resident
    // layout result, so the node's layout is brought up to date as
    // DocumentFocus::IsFocusable does; otherwise a subtree just shown (a
    // dialog opened by showModal, then searched by SetFocusForDialog) reads
    // as having no LayoutObject and nothing in it is focusable.
    pub fn IsFocusable(&self, node: u64) -> bool {
        self.focus.lifecycle.UpdateStyleAndLayoutForNode(node);
        self.focus.WithFocusability(|document, focus| {
            document
                .FindNodeById(node)
                .is_some_and(|index| focus.IsFocusable(index))
        })
    }
    pub fn AdjustedTabIndex(&self, node: u64) -> i32 {
        self.navigation
            .expect("the focus-delegate lookups use the frame's FocusController")
            .AdjustedTabIndex(node)
    }
}

impl DocumentFocus {
    /// The Document's [`DocumentFocusDelegates`] with the frame's
    /// FocusController.
    pub fn FocusDelegates<'a>(
        &'a self,
        navigation: Option<&'a PageFocusNavigation>,
    ) -> DocumentFocusDelegates<'a> {
        DocumentFocusDelegates {
            focus: self,
            navigation,
        }
    }

    pub(crate) fn WithFocusability<T>(&self, read: impl FnOnce(&Document, &ElementFocusability<'_>) -> T) -> T {
        let owner = self.DOMOwner().borrow();
        let document = owner.GetDocument();
        let focused = self.InteractionState().borrow().focused_element;
        let focus = ElementFocusability::new(document, self.layout.as_ref(), focused);
        read(document, &focus)
    }

    /// The Document's focused element (Document::FocusedElement).
    pub fn FocusedNodeId(&self) -> Option<u64> {
        self.InteractionState()
            .borrow()
            .focused_element
            .map(dom::Element::Id)
    }

    // Source: element.cc:8994-9017 (Element::IsMouseFocusable).
    pub fn IsMouseFocusable(&self, node: u64) -> bool {
        self.WithFocusability(|document, focus| {
            document
                .FindNodeById(node)
                .is_some_and(|index| focus.IsMouseFocusable(index))
        })
    }

    // Source: element.cc (Element::IsFocusedElementInDocument):
    // this == GetDocument().FocusedElement().
    pub fn IsFocusedElementInDocument(&self, node: u64) -> bool {
        self.FocusedNodeId() == Some(node)
    }

    // Source: element.cc (Element::IsShadowHostWithDelegatesFocus).
    pub fn IsShadowHostWithDelegatesFocus(&self, node: u64) -> bool {
        let owner = self.DOMOwner().borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(node)
            .is_some_and(|index| document.ShadowRootDelegatesFocus(index))
    }

    // Source: flat_tree_traversal.h ParentElement.
    pub fn FlatTreeParentElement(&self, node: u64) -> Option<u64> {
        let owner = self.DOMOwner().borrow();
        let document = owner.GetDocument();
        let parent = document.FlatTreeParentElement(document.FindNodeById(node)?)?;
        Some(document.Node(parent).Id())
    }

    // Source: element.cc (Element::IsScrollControlPseudoElement).
    pub fn IsScrollControlPseudoElement(&self, node: u64) -> bool {
        self.WithFocusability(|document, focus| {
            document
                .FindNodeById(node)
                .is_some_and(|index| focus.IsScrollControlPseudoElement(index))
        })
    }

    // Source: node.cc Node::IsDescendantOf(GetDocument()->FocusedElement()).
    pub fn IsDescendantOfFocusedElement(&self, node: u64) -> bool {
        let Some(focused) = self.FocusedNodeId() else {
            return false;
        };
        let owner = self.DOMOwner().borrow();
        let document = owner.GetDocument();
        let (Some(node), Some(focused)) = (document.FindNodeById(node), document.FindNodeById(focused))
        else {
            return false;
        };
        let mut current = document.Node(node).Parent();
        while let Some(index) = current {
            if index == focused {
                return true;
            }
            current = document.Node(index).Parent();
        }
        false
    }

    // Source: element.cc:8345-8370 (Element::GetFocusableArea), with the
    // frame's FocusController for GetFocusDelegate's AdjustedTabIndex.
    pub fn GetFocusableArea(&self, node: u64, navigation: &PageFocusNavigation) -> Option<u64> {
        focus_delegate::GetFocusableArea(&self.FocusDelegates(Some(navigation)), node, false)
    }
}
