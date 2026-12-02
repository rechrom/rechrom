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

use dom::{DOMNodeType, Element, UserInteractionState};

use super::element::{StoreElementFocusedState, StoreFocusWithinUpToAncestor};
use super::focus_params::FocusParams;
use crate::core::page::focus_controller::{FocusController, FocusDispatchScope, FocusFrameRef};
use crate::core::page::focus_navigation::{FocusNavigationNode, FocusNavigationTree};
use crate::public::mojom::input::focus_type::FocusType;

/// The live DOM owner this document's focus code reads.
pub type DOMOwner = Rc<RefCell<dom::DOM>>;

/// Rechrom glue, not a Chromium class: the LocalFrame / Page / lifecycle
/// leaves of Document and Element focus code that the DOM arena does not own
/// (GetFrame, LocalFrame::View, Page::Paused, the Document transaction owner,
/// the layout barrier, layout-dependent keyboard focusability, content frame,
/// interest and snap-area updates). Every DOM read stays in `Document` /
/// `Element`. Its one implementation is the frame's focus navigation owner.
pub use crate::core::page::focus_navigation_owner::PageFocusNavigationOwner as DocumentFocusHost;

pub type DocumentRef = Rc<Document>;

pub struct Document {
    dom: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    host: Weak<DocumentFocusHost>,
}

impl Document {
    pub fn new(
        dom: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        host: Weak<DocumentFocusHost>,
    ) -> DocumentRef {
        Rc::new(Self { dom, state, host })
    }

    pub fn DOMOwner(&self) -> &DOMOwner {
        &self.dom
    }
    pub fn InteractionState(&self) -> &Rc<RefCell<UserInteractionState>> {
        &self.state
    }
    pub(crate) fn Host(&self) -> Rc<DocumentFocusHost> {
        self.host.upgrade().expect("live Document focus host")
    }
    /// DOMOwnerHandle identity, the key the call-scoped dispatcher routes by.
    pub fn Identity(&self) -> u128 {
        self.dom.borrow().GetDocument().RootHandle().Identity()
    }

    /// Node::GetDocument() == this: the node belongs to this Document's arena.
    pub fn Owns(&self, node: dom::Node) -> bool {
        self.dom.borrow().GetDocument().ArenaId() == node.ArenaId()
    }

    /// An Element of this document, or None when `id` is not a live element.
    pub fn ElementForNode(&self, id: u64) -> Option<Element> {
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        document.ElementHandle(document.FindNodeById(id)?)
    }

    fn ReadElement<T>(
        &self,
        element: Element,
        read: impl FnOnce(&dom::Document, usize) -> T,
    ) -> Option<T> {
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        Some(read(document, element.Index(document)?))
    }

    // Source: document.h FocusedElement()
    pub fn FocusedElement(&self) -> Option<Element> {
        let focused = self.state.borrow().focused_element?;
        let owner = self.dom.borrow();
        focused.Index(owner.GetDocument()).is_some().then_some(focused)
    }

    // Source: tree_scope.cc AdjustedFocusedElement; document.cc ActiveElement.
    // A focused shadow descendant is retargeted to its host in the document's
    // scope; without a focused element, a focused child frame's owner counts
    // (FocusController::FocusedFrameOwnerElement), then body or documentElement.
    pub fn ActiveElement(&self) -> Option<Element> {
        let focused = self.FocusedElement().or_else(|| {
            self.Host()
                .FocusController()?
                .FocusedFrameOwnerElement(&self.Frame()?)
        });
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        if let Some(focused) = focused {
            // The frame owner of a focused child frame is in this document;
            // `Index` is None for an element of another Document.
            let mut index = focused.Index(document)?;
            while let Some(host) = document.ShadowHost(document.TreeScopeRoot(index)) {
                index = host;
            }
            return document.ElementHandle(index);
        }
        document
            .BodyElement()
            .or_else(|| document.DocumentElement())
            .and_then(|index| document.ElementHandle(index))
    }

    // Element's focus members (element.cc, html_frame_owner_element.h,
    // editing_utilities.cc), read from this Document's live arena and its
    // frame. `element` belongs to this Document.

    // Source: html_frame_owner_element.h IsFrameOwnerElement (HTMLFrameOwnerElement
    // subclasses: iframe, frame, object, embed, fencedframe).
    pub fn IsFrameOwnerElement(&self, element: Element) -> bool {
        self.ReadElement(element, |document, index| {
            let node = document.Node(index);
            ["iframe", "frame", "object", "embed", "fencedframe"]
                .iter()
                .any(|tag| node.IsHTMLElement(*tag))
        })
        .unwrap_or(false)
    }
    pub fn IsFencedFrameElement(&self, element: Element) -> bool {
        self.ReadElement(element, |document, index| {
            document.Node(index).IsHTMLElement("fencedframe")
        })
        .unwrap_or(false)
    }
    pub fn IsPlugin(&self, element: Element) -> bool {
        self.ReadElement(element, |document, index| {
            document.ContextMenuIsPluginElement(index)
        })
        .unwrap_or(false)
    }
    pub fn IsRootEditableElement(&self, element: Element) -> bool {
        self.Owns(element.AsNode())
            && super::element::IsRootEditableElement(&self.dom, element.Id())
    }
    pub fn IsEditable(&self, element: Element) -> bool {
        self.ReadElement(element, |document, index| {
            document.IsEditableForEditing(index)
        })
        .unwrap_or(false)
    }
    pub fn HasRootEditableElement(&self, element: Element) -> bool {
        self.ReadElement(element, |document, _| {
            foundation::editable::RootEditableElement(
                &dom::persistent_document::DOMEditableFacts(document),
                element.Id(),
                foundation::editable::EditableFeatures::default(),
            )
            .is_some()
        })
        .unwrap_or(false)
    }
    // Source: element.cc Element::Focus.
    pub fn FocusElement(
        &self,
        element: Element,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) {
        self.Host().Focus(element.Id(), params, scope)
    }
    // Source: html_frame_owner_element.h ContentFrame.
    pub fn ContentFrame(&self, element: Element) -> Option<FocusFrameRef> {
        self.Host().ContentFrame(element.Id())
    }
    // Source: element.cc Element::IsKeyboardFocusable.
    pub fn IsKeyboardFocusable(&self, element: Element) -> bool {
        self.Host().IsKeyboardFocusable(element.Id())
    }
    pub fn HandleInterestForHoverOrFocus(&self, element: Element, focused: bool) {
        self.Host()
            .HandleInterestForHoverOrFocus(element.Id(), focused)
    }
    // Source: element.cc Element::SetFocused.
    pub fn SetElementFocused(&self, element: Element, focused: bool, _focus_type: FocusType) {
        StoreElementFocusedState(&self.dom, &self.state, element.Id(), focused)
    }
    // Source: element.cc Element::SetHasFocusWithinUpToAncestor.
    pub fn SetHasFocusWithinUpToAncestor(
        &self,
        element: Element,
        focused: bool,
        need_snap_container_search: bool,
    ) {
        let update = StoreFocusWithinUpToAncestor(
            &self.dom,
            element.Id(),
            focused,
            None,
            need_snap_container_search,
        );
        if need_snap_container_search {
            self.Host().UpdateFocusDataForSnapAreas(update);
        }
    }
    // Source: element.cc DispatchBlurEvent / DispatchFocusEvent /
    // DispatchFocusInEvent / DispatchFocusOutEvent.
    pub fn DispatchElementFocusEvent(
        &self,
        element: Element,
        event_type: &'static str,
        focus_type: FocusType,
        scope: &FocusDispatchScope<'_>,
    ) {
        scope
            .focus_events
            .expect("focus requires a call-scoped canonical dispatcher")
            .DispatchElementFocusEventInDocument(
                self.Identity(),
                element.Id(),
                event_type,
                None,
                focus_type,
            )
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
            .SetFocusedElement(element.map(Element::Id), params, scope)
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
                .focused_element
                .and_then(|focused| focused.Index(document));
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
                    self.SetHasFocusWithinUpToAncestor(element, false, false);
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
        crate::core::page::focus_controller::FocusFrame::HasView(self.Host().as_ref())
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
    pub fn FocusNavigation(&self) -> Rc<FocusNavigationTree> {
        self.Host().FocusNavigation()
    }
    // Source: document.cc:6257-6351
    pub fn SequentialFocusNavigationStartingPoint(
        &self,
        direction: FocusType,
    ) -> Option<FocusNavigationNode> {
        let focused = self.state.borrow().focused_element;
        let owner = self.dom.borrow();
        let document = owner.GetDocument();
        let focused = focused.and_then(|focused| focused.Index(document));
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
