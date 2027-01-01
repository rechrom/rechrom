//! FocusController and Document focus operations for a synchronous input.
//! The dispatcher already holds the current document and listener scope.
//! Release the frame's navigation borrow before any call that can run script.

use crate::{
    engine::components::{DispatchContext, FocusParams, FocusType, IInputFocus},
    event_dispatch_unit::dom_event::HostTargetId,
    event_dispatcher::EventDispatcher,
    events::{EventTargetRef, InputDeviceCapabilitiesRef, KeyboardEventRef},
};
use interaction_default::core::html::focus_options::FocusOptions;
use interaction_focus::core::{
    dom::{
        document_focus::{DocumentFocus, SetSequentialFocusNavigationStartingPoint},
        element::SelectionBehaviorOnFocus,
        focus_params::FocusTrigger,
    },
    page::focus_controller::FocusDispatchScope,
};
use std::rc::Rc;

impl EventDispatcher<'_, '_> {
    pub(crate) fn InputFocus(&self) -> Option<&dyn IInputFocus> {
        self.units
            .components
            .focus
            .as_ref()?
            .BindInput(DispatchContext(self))
    }

    fn InputDocumentFocus(&self) -> &DocumentFocus {
        self.focus_services
            .as_deref()
            .expect("FocusEngine binds a live DocumentFocus")
    }

    fn InputFocusScope(&self) -> FocusDispatchScope<'_> {
        FocusDispatchScope {
            focus_events: Some(self),
            ..Default::default()
        }
    }
}

impl IInputFocus for EventDispatcher<'_, '_> {
    fn IsFocusedOrMainFrame(&self) -> bool {
        self.units.focus.Navigation().is_some_and(|navigation| {
            navigation
                .Controller()
                .FocusedOrMainFrame()
                .is_some_and(|current| Rc::ptr_eq(&current, &navigation.Frame()))
        })
    }

    fn AdvanceFocus(&self, direction: FocusType, capabilities: InputDeviceCapabilitiesRef) -> bool {
        self.units.focus.Navigation().is_some_and(|navigation| {
            navigation.AdvanceFocus(direction, capabilities, &self.InputFocusScope())
        })
    }

    fn HandleFocusgroupKeyboardEvent(&self, event: &KeyboardEventRef) -> bool {
        self.units
            .focus
            .Navigation()
            .is_some_and(|navigation| navigation.HandleFocusgroupKeyboardEvent(self, event))
    }

    // KeyboardEventManager::HandleAccessKey focuses before simulated click.
    fn FocusAccessKey(&self, element: &EventTargetRef) {
        let Some(id) = HostTargetId(element) else { return };
        self.FocusWithParams(
            id,
            &FocusParams::new(
                SelectionBehaviorOnFocus::kReset,
                FocusType::kAccessKey,
                None,
                Rc::new(FocusOptions::default()),
                FocusTrigger::kUserGesture,
            ),
        );
    }

    fn Focus(&self, node: u64, focus_visible: bool) {
        self.InputDocumentFocus().Focus(node, focus_visible, self)
    }

    fn FocusWithParams(&self, node: u64, params: &FocusParams) -> bool {
        self.InputDocumentFocus().FocusWithParams(node, params, self)
    }

    fn ClearFocusedElement(&self) {
        self.InputDocumentFocus().ClearFocusedElementWithScope(&self.InputFocusScope())
    }

    fn ElementIsFocusable(&self, node: u64) -> bool {
        self.InputDocumentFocus().ElementIsFocusable(node)
    }

    fn FocusDocumentView(&self) {
        if let Some(navigation) = self.units.focus.Navigation() {
            navigation.Controller().FocusDocumentViewWithScope(
                Some(navigation.Frame()),
                true,
                &self.InputFocusScope(),
            );
        }
    }

    fn SetSequentialFocusNavigationStartingPoint(&self, node: Option<u64>) {
        SetSequentialFocusNavigationStartingPoint(self.InputDocumentFocus().DOMOwner(), node)
    }

    fn IsInsideFocusableElementOrARIAWidget(&self, node: u64) -> bool {
        self.InputDocumentFocus()
            .IsInsideFocusableElementOrARIAWidget(node)
    }

    fn IsMouseFocusable(&self, node: u64) -> bool {
        self.InputDocumentFocus().IsMouseFocusable(node)
    }

    fn IsFocusedElementInDocument(&self, node: u64) -> bool {
        self.InputDocumentFocus().IsFocusedElementInDocument(node)
    }

    fn IsShadowHostWithDelegatesFocus(&self, node: u64) -> bool {
        self.InputDocumentFocus()
            .IsShadowHostWithDelegatesFocus(node)
    }

    fn FlatTreeParentElement(&self, node: u64) -> Option<u64> {
        self.InputDocumentFocus().FlatTreeParentElement(node)
    }

    fn IsScrollControlPseudoElement(&self, node: u64) -> bool {
        self.InputDocumentFocus().IsScrollControlPseudoElement(node)
    }

    fn IsDescendantOfFocusedElement(&self, node: u64) -> bool {
        self.InputDocumentFocus().IsDescendantOfFocusedElement(node)
    }

    fn GetFocusableArea(&self, node: u64) -> Option<u64> {
        self.InputDocumentFocus()
            .GetFocusableArea(node, self.units.focus.Navigation()?.as_ref())
    }

    fn FocusDelegatedTargetWithMouseAndResetSelection(&self, node: u64) {
        self.InputDocumentFocus().SetFocusedElementWithMouse(
            Some(node),
            SelectionBehaviorOnFocus::kReset,
            None,
            FocusTrigger::kUserGesture,
            self,
        );
    }

    fn SetFocusedElementWithMouse(
        &self,
        node: Option<u64>,
        capabilities: Option<&InputDeviceCapabilitiesRef>,
    ) -> bool {
        self.InputDocumentFocus().SetFocusedElementWithMouse(
            node,
            SelectionBehaviorOnFocus::kNone,
            capabilities.cloned(),
            FocusTrigger::kScript,
            self,
        )
    }
}
