//! The frame owners MouseEventManager::HandleMouseFocus runs over.
//!
//! Chromium source: core/input/mouse_event_manager.cc:541-639. The Element
//! focus queries borrow the current turn's IInputFocus. The
//! selection queries borrow the current turn's IPointerSelection. Each
//! EventTarget names its Node in the live Document (Blink's Node is its
//! own EventTarget) and no tree is retained.

use super::{event_handler_managers::IPointerSelection, input_focus::IInputFocus};
use interaction_event_dispatch::core::{
    dom::events::{event::EventTargetRef, node_event_targets::DomEventTargets},
    events::ui_event::InputDeviceCapabilitiesRef,
};

pub struct FrameMouseFocus<'a, 'scope> {
    pub document: &'a DomEventTargets,
    pub selection: Option<&'a dyn IPointerSelection<'scope>>,
    pub focus: &'a dyn IInputFocus,
    pub has_page: bool,
}

impl FrameMouseFocus<'_, '_> {
    /// The Document node id of the Element `target` names.
    fn Id(&self, target: &EventTargetRef) -> Option<u64> {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target)
    }

    /// The EventTarget of the Document's node `id`.
    fn Target(&self, id: u64) -> Option<EventTargetRef> {
        self.document.ResolveTarget(id)
    }

    // frame_->GetPage() (mouse_event_manager.cc:541-639).
    pub fn HasPage(&self) -> bool {
        self.has_page
    }
    // frame_->Selection() IsRange() / Clear() (mouse_event_manager.cc:541-639).
    pub fn IsRange(&self) -> bool {
        self.selection.is_some_and(|selection| selection.IsRange())
    }
    pub fn Clear(&self) {
        if let Some(selection) = self.selection {
            selection.ClearSelection();
        }
    }
    pub fn PseudoElementsFocusableEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::PseudoElementsFocusableEnabled()
    }
    pub fn IsMouseFocusable(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsMouseFocusable(id))
    }

    pub fn IsFocusedElementInDocument(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsFocusedElementInDocument(id))
    }

    pub fn IsShadowHostWithDelegatesFocus(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsShadowHostWithDelegatesFocus(id))
    }

    pub fn FlatTreeParentElement(&self, element: &EventTargetRef) -> Option<EventTargetRef> {
        let parent = self.focus.FlatTreeParentElement(self.Id(element)?)?;
        self.Target(parent)
    }

    pub fn IsScrollControlPseudoElement(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsScrollControlPseudoElement(id))
    }

    pub fn IsNodeFullyContainedInSelection(&self, element: &EventTargetRef) -> bool {
        self.selection
            .is_some_and(|selection| selection.IsNodeFullyContainedInSelection(element))
    }

    pub fn IsDescendantOfFocusedElement(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsDescendantOfFocusedElement(id))
    }

    pub fn GetFocusableArea(&self, element: &EventTargetRef) -> Option<EventTargetRef> {
        let area = self.focus.GetFocusableArea(self.Id(element)?)?;
        self.Target(area)
    }

    pub fn FocusDelegatedTargetWithMouseAndResetSelection(&self, element: &EventTargetRef) {
        if let Some(id) = self.Id(element) {
            self.focus
                .FocusDelegatedTargetWithMouseAndResetSelection(id);
        }
    }

    // Source: mouse_event_manager.cc:541-639: IsTextControl(element), read
    // on the Element's live node (a textarea or a text-field input).
    pub fn IsTextControl(&self, element: &EventTargetRef) -> bool {
        self.document
            .ReadNode(element, |document, index| {
                document.Node(index).IsHTMLElement("textarea")
                    || document
                        .InputType(index)
                        .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
            })
            .unwrap_or(false)
    }

    pub fn SetFocusedElementWithMouse(
        &self,
        element: Option<&EventTargetRef>,
        source_capabilities: Option<&InputDeviceCapabilitiesRef>,
    ) -> bool {
        self.focus.SetFocusedElementWithMouse(
            element.and_then(|element| self.Id(element)),
            source_capabilities,
        )
    }
}

/// The hit's scrollbar facts HandleMouseFocus reads
/// (mouse_event_manager.cc:535-541): whether it is over a scrollbar and
/// whether that scrollbar is the frame view's.
pub struct MouseFocusScrollbarHit {
    pub over_scrollbar: bool,
    pub frame_view_scrollbar: bool,
}
impl MouseFocusScrollbarHit {
    pub fn HasScrollbar(&self) -> bool {
        self.over_scrollbar
    }
    pub fn ScrollbarIsFrameViewScrollbar(&self) -> bool {
        self.frame_view_scrollbar
    }
}
