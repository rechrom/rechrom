//! The focus operations LocalFrame uses during one input dispatch.
//! IDs name nodes in this Document. The binding owns neither a snapshot
//! nor an independent selection and cannot outlive the listener turn.

use interaction_default::public::mojom::input::focus_type::FocusType;
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef,
    events::{keyboard_event::KeyboardEventRef, ui_event::InputDeviceCapabilitiesRef},
};

// Kept: the injected focus engine lends its current Document and Page
// operations to input without exposing a navigation controller.
pub trait IInputFocus {
    fn IsFocusedOrMainFrame(&self) -> bool;
    fn AdvanceFocus(&self, direction: FocusType, capabilities: InputDeviceCapabilitiesRef) -> bool;
    fn HandleFocusgroupKeyboardEvent(&self, event: &KeyboardEventRef) -> bool;
    fn FocusAccessKey(&self, element: &EventTargetRef);

    fn FocusDocumentView(&self);
    fn SetSequentialFocusNavigationStartingPoint(&self, node: Option<u64>);
    fn IsInsideFocusableElementOrARIAWidget(&self, node: u64) -> bool;
    fn IsMouseFocusable(&self, node: u64) -> bool;
    fn IsFocusedElementInDocument(&self, node: u64) -> bool;
    fn IsShadowHostWithDelegatesFocus(&self, node: u64) -> bool;
    fn FlatTreeParentElement(&self, node: u64) -> Option<u64>;
    fn IsScrollControlPseudoElement(&self, node: u64) -> bool;
    fn IsDescendantOfFocusedElement(&self, node: u64) -> bool;
    fn GetFocusableArea(&self, node: u64) -> Option<u64>;
    fn FocusDelegatedTargetWithMouseAndResetSelection(&self, node: u64);
    fn SetFocusedElementWithMouse(
        &self,
        node: Option<u64>,
        capabilities: Option<&InputDeviceCapabilitiesRef>,
    ) -> bool;
}
