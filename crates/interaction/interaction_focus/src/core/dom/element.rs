// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element.h:231-235
// Source: third_party/blink/renderer/core/dom/element.cc SetFocused,
// SetHasFocusWithinUpToAncestor, IsKeyboardFocusable, Focus,
// DispatchBlurEvent / DispatchFocusEvent / DispatchFocusInEvent /
// DispatchFocusOutEvent; html_input_element.cc SetFocused (radio group slot).
// Only Element's focus ranges live here; its default-action and editing
// ranges stay in interaction_default's core/dom/element.rs.

use std::{cell::RefCell, rc::Rc};

use dom::UserInteractionState;

use super::document::{DOMOwner, DocumentRef};
use super::focus_params::FocusParams;
use crate::core::page::focus_controller::{FocusDispatchScope, FocusFrameRef};
use crate::public::mojom::input::focus_type::FocusType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionBehaviorOnFocus {
    kReset,
    kRestore,
    kNone,
}

/// Blink's `Member<Element>`: the element's document and its node id in that
/// document's arena. Two handles are the same element when they name the same
/// Document object and node.
#[derive(Clone)]
pub struct Element {
    document: DocumentRef,
    id: u64,
}

impl PartialEq for Element {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Rc::ptr_eq(&self.document, &other.document)
    }
}
impl Eq for Element {}

impl Element {
    pub(crate) fn new(document: DocumentRef, id: u64) -> Self {
        Self { document, id }
    }
    pub fn NodeId(&self) -> u64 {
        self.id
    }
    pub fn GetDocument(&self) -> &DocumentRef {
        &self.document
    }
    pub fn Document(&self) -> DocumentRef {
        self.document.clone()
    }

    fn Read<T>(&self, read: impl FnOnce(&dom::Document, usize) -> T) -> Option<T> {
        let owner = self.document.DOMOwner().borrow();
        let document = owner.GetDocument();
        Some(read(document, document.FindNodeById(self.id)?))
    }

    // Source: html_frame_owner_element.h IsFrameOwnerElement (HTMLFrameOwnerElement
    // subclasses: iframe, frame, object, embed, fencedframe).
    pub fn IsFrameOwnerElement(&self) -> bool {
        self.Read(|document, index| {
            let node = document.Node(index);
            ["iframe", "frame", "object", "embed", "fencedframe"]
                .iter()
                .any(|tag| node.IsHTMLElement(*tag))
        })
        .unwrap_or(false)
    }
    pub fn IsFencedFrameElement(&self) -> bool {
        self.Read(|document, index| document.Node(index).IsHTMLElement("fencedframe"))
            .unwrap_or(false)
    }
    pub fn IsPlugin(&self) -> bool {
        self.Read(|document, index| document.ContextMenuIsPluginElement(index))
            .unwrap_or(false)
    }
    pub fn IsRootEditableElement(&self) -> bool {
        IsRootEditableElement(self.document.DOMOwner(), self.id)
    }
    pub fn IsEditable(&self) -> bool {
        self.Read(|document, index| document.IsEditableForEditing(index))
            .unwrap_or(false)
    }
    pub fn HasRootEditableElement(&self) -> bool {
        self.Read(|document, _| {
            foundation::editable::RootEditableElement(
                &dom::persistent_document::DOMEditableFacts(document),
                self.id,
                foundation::editable::EditableFeatures::default(),
            )
            .is_some()
        })
        .unwrap_or(false)
    }

    pub fn Focus(&self, params: &FocusParams, scope: &FocusDispatchScope<'_>) {
        self.document.Host().Focus(self.id, params, scope)
    }
    pub fn ContentFrame(&self) -> Option<FocusFrameRef> {
        self.document.Host().ContentFrame(self.id)
    }
    pub fn IsKeyboardFocusable(&self) -> bool {
        self.document.Host().IsKeyboardFocusable(self.id)
    }
    pub fn HandleInterestForHoverOrFocus(&self, focused: bool) {
        self.document
            .Host()
            .HandleInterestForHoverOrFocus(self.id, focused)
    }
    pub fn SetFocused(&self, focused: bool, _focus_type: FocusType) {
        StoreElementFocusedState(
            self.document.DOMOwner(),
            self.document.InteractionState(),
            self.id,
            focused,
        )
    }
    pub fn SetHasFocusWithinUpToAncestor(&self, focused: bool, need_snap_container_search: bool) {
        let update = StoreFocusWithinUpToAncestor(
            self.document.DOMOwner(),
            self.id,
            focused,
            None,
            need_snap_container_search,
        );
        if need_snap_container_search {
            self.document.Host().UpdateFocusDataForSnapAreas(update);
        }
    }

    fn DispatchEvent(
        &self,
        event_type: &'static str,
        focus_type: FocusType,
        scope: &FocusDispatchScope<'_>,
    ) {
        scope
            .focus_events
            .expect("focus requires a call-scoped canonical dispatcher")
            .DispatchElementFocusEventInDocument(
                self.document.Identity(),
                self.id,
                event_type,
                None,
                focus_type,
            )
    }
    pub fn DispatchBlurEvent(&self, focus_type: FocusType, scope: &FocusDispatchScope<'_>) {
        self.DispatchEvent("blur", focus_type, scope)
    }
    pub fn DispatchFocusEvent(&self, focus_type: FocusType, scope: &FocusDispatchScope<'_>) {
        self.DispatchEvent("focus", focus_type, scope)
    }
    pub fn DispatchFocusOutEvent(&self, event_type: &'static str, scope: &FocusDispatchScope<'_>) {
        self.DispatchEvent(event_type, FocusType::kNone, scope)
    }
    pub fn DispatchFocusInEvent(
        &self,
        event_type: &'static str,
        focus_type: FocusType,
        scope: &FocusDispatchScope<'_>,
    ) {
        self.DispatchEvent(event_type, focus_type, scope)
    }
}

/// editing_utilities.cc IsRootEditableElement over the live DOM arena.
pub fn IsRootEditableElement(dom: &DOMOwner, id: u64) -> bool {
    let owner = dom.borrow();
    let document = owner.GetDocument();
    foundation::editable::IsRootEditableElement(
        &dom::persistent_document::DOMEditableFacts(document),
        id,
        foundation::editable::EditableFeatures::default(),
    )
}

/// Element::SetHasFocusWithinUpToAncestor's two source traversals expressed as
/// stable DOM identities. `editing_fact_nodes` receive the new focus-within
/// input; `snap_container_candidates` continue past the common ancestor so an
/// unchanged outer snap container still refreshes its descendant focus data.
pub struct FocusWithinSnapUpdate {
    pub editing_fact_nodes: Vec<u64>,
    pub snap_container_candidates: Vec<u64>,
}

/// Element::SetFocused: the focused user-action flag, its :focus and
/// :focus-visible invalidation, and HTMLInputElement's radio-group slot.
pub fn StoreElementFocusedState(
    document: &DOMOwner,
    state: &Rc<RefCell<UserInteractionState>>,
    id: u64,
    focused: bool,
) {
    {
        let mut owner = document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(id) {
            if document.IsElementFocused(index) != focused {
                document.StoreElementFocused(index, focused);
                document
                    .InvalidateFocusPseudo(index, dom::style_state::UserActionPseudoState::Focus);
                document.InvalidateFocusPseudo(
                    index,
                    dom::style_state::UserActionPseudoState::FocusVisible,
                );
            }
            // HTMLInputElement::SetFocused updates the group's retained slot
            // after HTMLElement has stored its focused user-action flag.
            if focused {
                document.UpdateRadioLastFocusedState(index);
            }
        }
    }
    if !focused {
        let mut state = state.borrow_mut();
        if state.focus_visible_node_id == Some(id) {
            state.focus_visible_node_id = None;
        }
    }
}

/// Element::SetHasFocusWithinUpToAncestor over the user-action element chain.
pub fn StoreFocusWithinUpToAncestor(
    document: &DOMOwner,
    id: u64,
    focused: bool,
    stop_id: Option<u64>,
    search_snap_containers: bool,
) -> FocusWithinSnapUpdate {
    let mut owner = document.borrow_mut();
    let document = owner.GetDocumentMut();
    let mut current = document.FindNodeById(id);
    let mut reached_ancestor = false;
    let mut update = FocusWithinSnapUpdate {
        editing_fact_nodes: Vec::new(),
        snap_container_candidates: Vec::new(),
    };
    while let Some(index) = current.filter(|_| search_snap_containers || !reached_ancestor) {
        let current_id = document.Node(index).Id();
        if !reached_ancestor && Some(current_id) != stop_id {
            if document.HasElementFocusWithin(index) != focused {
                document.StoreElementFocusWithin(index, focused);
                document.InvalidateFocusPseudo(
                    index,
                    dom::style_state::UserActionPseudoState::FocusWithin,
                );
            }
            update.editing_fact_nodes.push(current_id);
        }
        if current_id != id && search_snap_containers {
            update.snap_container_candidates.push(current_id);
        }
        reached_ancestor |= Some(current_id) == stop_id;
        current = document.UserActionElementParent(index);
    }
    update
}

/// Scalar leaves of Element's own native arrow-key virtual. ComputedStyle
/// remains retained by Element; no scroll tree or style projection is copied.
pub trait ElementNativeArrowKeyState {
    fn IsFocusable(&self) -> bool;
    fn ScrollsOverflowX(&self) -> bool;
    fn ScrollsOverflowY(&self) -> bool;
}
// Source: element.cc:9026-9042.
pub fn NativeArrowKeyAxes(
    state: &dyn ElementNativeArrowKeyState,
) -> foundation::focusgroup_flags::FocusgroupFlags {
    use foundation::focusgroup_flags::FocusgroupFlags as F;
    let mut axes = F::kNone;
    if state.IsFocusable() {
        if state.ScrollsOverflowX() {
            axes |= F::kInline;
        }
        if state.ScrollsOverflowY() {
            axes |= F::kBlock;
        }
    }
    axes
}

// Source: third_party/blink/renderer/core/dom/element.h:237-241.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusableState {
    kNotFocusable,
    kFocusable,
    kKeyboardFocusableScroller,
}

/// Live Element inputs consumed by IsFocusableState/IsMouseFocusable.  The
/// concrete subclass remains responsible for SupportsFocus and DefaultTabIndex;
/// this translation must not infer those virtual results from a copied tree.
// Source: third_party/blink/renderer/core/dom/element.cc:8954-8975,8994-9017.
pub trait ElementMouseFocusability {
    fn IsConnected(&self) -> bool;
    fn IsFocusableStyle(&self) -> bool;
    fn SupportsFocus(&self) -> FocusableState;
    fn HasExplicitTabIndex(&self) -> bool;
    fn DefaultTabIndex(&self) -> i32;
}

// Source: third_party/blink/renderer/core/dom/element.cc:8994-8999.
pub fn IsFocusableState(element: &dyn ElementMouseFocusability) -> FocusableState {
    if !element.IsConnected() || !element.IsFocusableStyle() {
        FocusableState::kNotFocusable
    } else {
        element.SupportsFocus()
    }
}

// Source: third_party/blink/renderer/core/dom/element.cc:8954-8975.
pub fn IsMouseFocusable(element: &dyn ElementMouseFocusability) -> bool {
    let state = IsFocusableState(element);
    if state == FocusableState::kNotFocusable {
        return false;
    }
    if element.HasExplicitTabIndex() {
        return true;
    }
    if element.DefaultTabIndex() >= 0 {
        return true;
    }
    state != FocusableState::kKeyboardFocusableScroller
}
