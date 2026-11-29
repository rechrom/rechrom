// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/document.h focus members
// (FocusedElement, ActiveElement, GetFrame, IsActive, UnloadStarted,
// SequentialFocusNavigationStartingPoint); document.cc:6017-6030,6257-6351;
// tree_scope.cc AdjustedFocusedElement; local_dom_window.cc DispatchEvent.
//
// Blink's Document is the DOM node itself. Rechrom's DOM keeps one node arena
// per document (`Rc<RefCell<dom::DOM>>`), so this is the focus view of that
// live owner: it reads and writes the arena directly and holds no copy. The
// LocalFrame, lifecycle and Document-transaction leaves that DOM does not own
// are reached through `DocumentFocusHost`.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use dom::{DOMNodeType, UserInteractionState};

use super::element::{Element, FocusWithinSnapUpdate};
use super::focus_params::FocusParams;
use crate::core::page::focus_controller::{FocusController, FocusDispatchScope, FocusFrameRef};
use crate::core::page::focus_navigation::{FocusNavigationNode, FocusNavigationTree};
use crate::public::mojom::input::focus_type::FocusType;

/// The live DOM owner this document's focus code reads.
pub type DOMOwner = Rc<RefCell<dom::DOM>>;

/// Rechrom glue, not a Chromium class: the LocalFrame / Page / lifecycle
/// leaves of Document and Element focus code that the DOM arena does not own.
/// Every DOM read stays in `Document` / `Element`; this carries only the
/// frame tree, the layout lifecycle barrier, layout-dependent focusability
/// and the Document focus transaction owner (until C3b/C8b own them).
pub trait DocumentFocusHost {
    // LocalFrame (document.h GetFrame, LocalFrame::View, Page::Paused).
    fn Frame(&self) -> Option<FocusFrameRef>;
    fn FocusController(&self) -> Option<Rc<FocusController>>;
    fn HasView(&self) -> bool;
    fn IsPagePaused(&self) -> bool;
    // Document::SetFocusedElement / ClearFocusedElement (document.cc:5896-6157).
    fn SetFocusedElement(
        &self,
        element: Option<u64>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool;
    fn ClearFocusedElement(&self, scope: &FocusDispatchScope<'_>);
    // Document::UpdateStyleAndLayoutForNode before sequential navigation.
    fn UpdateStyleAndLayoutForFocus(&self);
    fn FocusNavigation(&self) -> Rc<dyn FocusNavigationTree>;
    // Element::Focus, HTMLFrameOwnerElement::ContentFrame,
    // Element::IsKeyboardFocusable (needs the LayoutObject).
    fn Focus(&self, element: u64, params: &FocusParams, scope: &FocusDispatchScope<'_>);
    fn ContentFrame(&self, element: u64) -> Option<FocusFrameRef>;
    fn IsKeyboardFocusable(&self, element: u64) -> bool;
    // InterestTargetController and the snap containers' focus data.
    fn HandleInterestForHoverOrFocus(&self, element: u64, focused: bool);
    fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate);
}

pub type DocumentRef = Rc<Document>;

pub struct Document {
    dom: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    host: Weak<dyn DocumentFocusHost>,
}

impl Document {
    pub fn new(
        dom: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        host: Weak<dyn DocumentFocusHost>,
    ) -> DocumentRef {
        Rc::new(Self { dom, state, host })
    }

    pub fn DOMOwner(&self) -> &DOMOwner {
        &self.dom
    }
    pub fn InteractionState(&self) -> &Rc<RefCell<UserInteractionState>> {
        &self.state
    }
    pub(crate) fn Host(&self) -> Rc<dyn DocumentFocusHost> {
        self.host.upgrade().expect("live Document focus host")
    }
    /// DOMOwnerHandle identity, the key the call-scoped dispatcher routes by.
    pub fn Identity(&self) -> u128 {
        self.dom.borrow().GetDocument().RootHandle().Identity()
    }

    /// An Element of this document, or None when `id` is not a live element.
    pub fn ElementForNode(self: &Rc<Self>, id: u64) -> Option<Element> {
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(id)?;
        (document.Node(index).Type() == DOMNodeType::kElement)
            .then(|| Element::new(self.clone(), id))
    }

    // Source: document.h FocusedElement()
    pub fn FocusedElement(self: &Rc<Self>) -> Option<Element> {
        let id = self.state.borrow().focused_node_id?;
        self.ElementForNode(id)
    }

    // Source: tree_scope.cc AdjustedFocusedElement; document.cc ActiveElement.
    // A focused shadow descendant is retargeted to its host in the document's
    // scope; without a focused element, a focused child frame's owner counts
    // (FocusController::FocusedFrameOwnerElement), then body or documentElement.
    pub fn ActiveElement(self: &Rc<Self>) -> Option<Element> {
        let focused = self.FocusedElement().or_else(|| {
            self.Host()
                .FocusController()?
                .FocusedFrameOwnerElement(&self.Frame()?)
        });
        if let Some(focused) = focused {
            // The frame owner of a focused child frame is in this document.
            if !Rc::ptr_eq(focused.GetDocument(), self) {
                return None;
            }
            let adjusted = {
                let owner = self.dom.borrow();
                let document = owner.GetDocument();
                let mut index = document.FindNodeById(focused.NodeId())?;
                while let Some(host) = document.ShadowHost(document.TreeScopeRoot(index)) {
                    index = host;
                }
                document.Node(index).Id()
            };
            return self.ElementForNode(adjusted);
        }
        let body = {
            let owner = self.dom.borrow();
            let document = owner.GetDocument();
            document
                .BodyElement()
                .or_else(|| document.DocumentElement())
                .map(|index| document.Node(index).Id())?
        };
        self.ElementForNode(body)
    }

    pub fn Frame(&self) -> Option<FocusFrameRef> {
        self.Host().Frame()
    }
    pub fn ClearFocusedElement(&self, scope: &FocusDispatchScope<'_>) {
        self.Host().ClearFocusedElement(scope)
    }
    pub fn SetFocusedElement(
        &self,
        element: Option<Element>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        self.Host()
            .SetFocusedElement(element.map(|element| element.NodeId()), params, scope)
    }
    // Source: document.cc:5788-5822 (Document::RemoveFocusedElementOfSubtree).
    // ContainerNode::RemoveChild (container_node.cc:982) and RemoveChildren
    // (container_node.cc:1122, `among_children_only`) call it before the
    // removal, with no DOM borrow held: a removed focused element is blurred
    // synchronously through ClearFocusedElement, so its blur and focusout
    // listeners run before WillRemoveChild.
    pub fn RemoveFocusedElementOfSubtree(
        self: &Rc<Self>,
        node: u64,
        among_children_only: bool,
        scope: &FocusDispatchScope<'_>,
    ) {
        enum Step {
            ClearFocusWithin,
            UpdateSelectionAfterLayout,
            ClearFocusedElement,
        }
        let step = {
            let owner = self.dom.borrow();
            let document = owner.GetDocument();
            let Some(index) = document.FindNodeById(node) else {
                return;
            };
            if !document.IsConnectedToDocument(index) {
                return;
            }
            let focused = self
                .state
                .borrow()
                .focused_node_id
                .and_then(|id| document.FindNodeById(id));
            match focused {
                // No focused element: a removed element still marked
                // :focus-within loses it up the ancestor chain.
                None => {
                    if !foundation::RuntimeEnabledFeatures::ClearFocusWithinOnSubtreeRemovalEnabled()
                        || document.Node(index).Type() != DOMNodeType::kElement
                        || !document.HasElementFocusWithin(index)
                    {
                        return;
                    }
                    Step::ClearFocusWithin
                }
                Some(focused) => {
                    if !document.IsShadowIncludingInclusiveAncestor(index, focused) {
                        return;
                    }
                    // node.GetTreeScope().AdjustedFocusedElement()
                    // (tree_scope.cc): the focused element retargeted to the
                    // removed node's tree scope.
                    let scope_root = document.TreeScopeRoot(index);
                    let mut adjusted = focused;
                    while document.TreeScopeRoot(adjusted) != scope_root {
                        let Some(host) = document.ShadowHost(document.TreeScopeRoot(adjusted))
                        else {
                            return;
                        };
                        adjusted = host;
                    }
                    // Node::IsDescendantOf: the parent chain within that scope.
                    let mut descendant = false;
                    let mut parent = document.Node(adjusted).Parent();
                    while let Some(ancestor) = parent {
                        if ancestor == index {
                            descendant = true;
                            break;
                        }
                        parent = document.Node(ancestor).Parent();
                    }
                    if !descendant && (among_children_only || adjusted != index) {
                        return;
                    }
                    if document.StatePreservingAtomicMoveInProgress() {
                        Step::UpdateSelectionAfterLayout
                    } else {
                        Step::ClearFocusedElement
                    }
                }
            }
        };
        match step {
            // element->SetHasFocusWithinUpToAncestor(false, nullptr, false).
            Step::ClearFocusWithin => {
                if let Some(element) = self.ElementForNode(node) {
                    element.SetHasFocusWithinUpToAncestor(false, false);
                }
            }
            // moveBefore keeps focus; the selection UI catches up after layout.
            Step::UpdateSelectionAfterLayout => self
                .dom
                .borrow_mut()
                .GetDocumentMut()
                .SetShouldUpdateSelectionAfterLayout(true),
            // Document::ClearFocusedElement(omit_blur_events),
            // document.cc:6122-6127.
            Step::ClearFocusedElement => {
                let params = FocusParams {
                    selection_behavior: super::element::SelectionBehaviorOnFocus::kNone,
                    omit_blur_events:
                        foundation::RuntimeEnabledFeatures::OmitBlurEventOnElementRemovalEnabled(),
                    ..FocusParams::default()
                };
                self.SetFocusedElement(None, &params, scope);
            }
        }
    }
    // Source: document.h IsActive (DocumentLifecycle::kStopping not reached)
    pub fn IsActive(&self) -> bool {
        self.dom.borrow().GetDocument().IsActive()
    }
    pub fn UnloadStarted(&self) -> bool {
        self.dom.borrow().GetDocument().UnloadStarted()
    }
    pub fn HasView(&self) -> bool {
        self.Host().HasView()
    }
    pub fn IsPagePaused(&self) -> bool {
        self.Host().IsPagePaused()
    }
    // LocalDOMWindow::DispatchEvent of focus/blur on this document's window.
    pub fn DispatchWindowEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        scope
            .focus_events
            .expect("focus requires a call-scoped canonical dispatcher")
            .DispatchWindowFocusEventInDocument(self.Identity(), event_type)
    }
    pub fn FocusNavigation(&self) -> Rc<dyn FocusNavigationTree> {
        self.Host().FocusNavigation()
    }
    // Source: document.cc:6257-6351
    pub fn SequentialFocusNavigationStartingPoint(
        &self,
        direction: FocusType,
    ) -> Option<FocusNavigationNode> {
        let focused = self.state.borrow().focused_node_id;
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        let focused = focused.and_then(|id| document.FindNodeById(id));
        document
            .SequentialFocusNavigationStartingPoint(direction == FocusType::kForward, focused)
            .map(|index| FocusNavigationNode(document.Node(index).Id()))
    }
    pub fn ClearSequentialFocusNavigationStartingPoint(&self) {
        self.dom
            .borrow_mut()
            .GetDocumentMut()
            .SetSequentialFocusNavigationStartingPoint(None)
    }
    pub fn UpdateStyleAndLayoutForFocus(&self) {
        self.Host().UpdateStyleAndLayoutForFocus()
    }
}
