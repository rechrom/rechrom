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
    focus_delegate::{self, FocusDelegateTree},
};
use crate::core::page::focus_navigation_owner::PageFocusNavigation;

/// The Document's tree and focusability as the focus-delegate lookups read
/// them, for one query.
struct DocumentFocusDelegates<'a> {
    document: &'a Document,
    focus: ElementFocusability<'a>,
    focused: Option<u64>,
    navigation: &'a PageFocusNavigation,
}
impl DocumentFocusDelegates<'_> {
    fn Index(&self, node: u64) -> Option<usize> {
        self.document.FindNodeById(node)
    }
    fn Id(&self, index: usize) -> u64 {
        self.document.Node(index).Id()
    }
}
impl FocusDelegateTree for DocumentFocusDelegates<'_> {
    fn ShadowRoot(&self, node: u64) -> Option<u64> {
        let root = self.document.ShadowRoot(self.Index(node)?)?;
        Some(self.Id(root))
    }
    fn ShadowRootIsUserAgent(&self, root: u64) -> bool {
        self.Index(root).is_some_and(|root| {
            self.document.ShadowRootMode(root)
                == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
        })
    }
    fn DelegatesFocus(&self, node: u64) -> bool {
        self.Index(node)
            .is_some_and(|node| self.document.ShadowRootDelegatesFocus(node))
    }
    fn FocusedElement(&self) -> Option<u64> {
        self.focused
    }
    fn ShadowIncludingInclusiveAncestor(&self, ancestor: u64, node: u64) -> bool {
        self.Index(ancestor)
            .zip(self.Index(node))
            .is_some_and(|(ancestor, node)| {
                self.document.IsShadowIncludingInclusiveAncestor(ancestor, node)
            })
    }
    fn NextElement(&self, root: u64, after: Option<u64>) -> Option<u64> {
        let next = self
            .document
            .NextPopupCollectionElement(self.Index(root)?, after.and_then(|id| self.Index(id)))?;
        Some(self.Id(next))
    }
    fn FirstFlatChild(&self, node: u64) -> Option<u64> {
        let first = *self.document.FlatTreeChildren(self.Index(node)?).first()?;
        Some(self.Id(first))
    }
    fn NextFlatNode(&self, node: u64, root: u64, skip_children: bool) -> Option<u64> {
        let mut current = self.Index(node)?;
        let root = self.Index(root)?;
        if !skip_children {
            if let Some(&child) = self.document.FlatTreeChildren(current).first() {
                return Some(self.Id(child));
            }
        }
        while current != root {
            let parent = self.document.FlatTreeParent(current)?;
            let children = self.document.FlatTreeChildren(parent);
            let index = children.iter().position(|&n| n == current)?;
            if let Some(&next) = children.get(index + 1) {
                return Some(self.Id(next));
            }
            current = parent;
        }
        None
    }
    fn IsElement(&self, node: u64) -> bool {
        self.Index(node)
            .is_some_and(|n| self.document.Node(n).Type() == dom::DOMNodeType::kElement)
    }
    fn IsDialog(&self, node: u64) -> bool {
        self.Index(node)
            .is_some_and(|n| self.document.Node(n).IsHTMLElement("dialog"))
    }
    fn IsAutofocusable(&self, node: u64) -> bool {
        self.Index(node).is_some_and(|n| {
            let node = self.document.Node(n);
            matches!(node.Namespace(), dom::DOMNamespace::kHTML | dom::DOMNamespace::kSVG)
                && node.FindAttribute("autofocus").is_some()
        })
    }
    fn IsFocusable(&self, node: u64) -> bool {
        self.Index(node)
            .is_some_and(|index| self.focus.IsFocusable(index))
    }
    fn AdjustedTabIndex(&self, node: u64) -> i32 {
        self.navigation.AdjustedTabIndex(node)
    }
}

impl DocumentFocus {
    pub(crate) fn WithFocusability<T>(&self, read: impl FnOnce(&Document, &ElementFocusability<'_>) -> T) -> T {
        let owner = self.DOMOwner().borrow();
        let document = owner.GetDocument();
        let focus = ElementFocusability::new(document, self.layout.as_ref(), self.FocusedNodeId());
        read(document, &focus)
    }

    /// The Document's focused element (Document::FocusedElement).
    pub fn FocusedNodeId(&self) -> Option<u64> {
        self.InteractionState().borrow().focused_node_id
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
        let owner = self.DOMOwner().borrow();
        let document = owner.GetDocument();
        let focused = self.FocusedNodeId();
        let delegates = DocumentFocusDelegates {
            document,
            focus: ElementFocusability::new(document, self.layout.as_ref(), focused),
            focused,
            navigation,
        };
        focus_delegate::GetFocusableArea(&delegates, node, false)
    }
}
