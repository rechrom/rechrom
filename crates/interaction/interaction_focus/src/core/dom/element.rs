// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element.h:231-235
// Source: third_party/blink/renderer/core/dom/element.cc SetFocused,
// SetHasFocusWithinUpToAncestor, IsKeyboardFocusable, Focus,
// DispatchBlurEvent / DispatchFocusEvent / DispatchFocusInEvent /
// DispatchFocusOutEvent; html_input_element.cc SetFocused (radio group slot).
// Only Element's focus ranges live here; its default-action and editing
// ranges stay in interaction_default's core/dom/element.rs. The element is
// the one `dom::Element` handle; the focus members that reach its frame are
// `Document` methods taking it (core/dom/document.rs).

use std::{cell::RefCell, rc::Rc};

use dom::UserInteractionState;

use super::document::DOMOwner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionBehaviorOnFocus {
    kReset,
    kRestore,
    kNone,
}

/// editing_utilities.cc IsRootEditableElement over the live DOM arena.
pub fn IsRootEditableElement(dom: &DOMOwner, id: u64) -> bool {
    let owner = dom.borrow();
    let document = owner.GetDocument();
    dom_values::editable::IsRootEditableElement(
        &dom::persistent_document::DOMEditableFacts(document),
        id,
        dom_values::editable::EditableFeatures::default(),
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
        if state
            .focus_visible_element
            .is_some_and(|element| element.Id() == id)
        {
            state.focus_visible_element = None;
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

// Source: element.cc:9026-9042. Element's own native arrow-key virtual over
// the live element; ComputedStyle remains retained by Element.
pub fn NativeArrowKeyAxes(
    state: &crate::core::page::focus_navigation_owner::NativeArrowKeyElement<'_, '_>,
) -> dom_values::focusgroup_flags::FocusgroupFlags {
    use dom_values::focusgroup_flags::FocusgroupFlags as F;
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

// The live Element (element_focusability::ElementView) supplies the inputs
// IsFocusableState/IsMouseFocusable read. The concrete subclass remains
// responsible for SupportsFocus and DefaultTabIndex; this translation must
// not infer those virtual results from a copied tree.
// Source: third_party/blink/renderer/core/dom/element.cc:8954-8975,8994-9017.
use super::element_focusability::ElementView;

// Source: third_party/blink/renderer/core/dom/element.cc:8994-8999.
pub fn IsFocusableState(element: &ElementView<'_, '_>) -> FocusableState {
    if !element.IsConnected() || !element.IsFocusableStyle() {
        FocusableState::kNotFocusable
    } else {
        element.SupportsFocus()
    }
}

// Source: third_party/blink/renderer/core/dom/element.cc:8954-8975.
pub fn IsMouseFocusable(element: &ElementView<'_, '_>) -> bool {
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
