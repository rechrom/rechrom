//! HTMLButtonElement::DefaultEventHandler (html_button_element.cc:230-273)
//! over the live DOM owner: the form submit / reset of its DOMActivate, and
//! HTMLElement::HandleKeyboardActivation (html_element.cc) for its keys.
//! A `<button>` is not an HTMLInputElement and has no InputType.

use super::super::{
    default_event::DefaultEvent,
    input_types::{IsDisabledFormControl, ResetForm, SubmitForm},
    Attribute, HasAttribute, InputTypeContext, ReadNode,
};
use crate::core::html::{
    forms::html_button_element::{ButtonFormDefaultResult, HTMLButtonElement, Type},
    html_element::HTMLElement,
};

pub(super) fn HasActivationBehavior() -> bool {
    // html_button_element.cc:275-309.
    true
}

pub(super) fn HandleDefaultEvent(context: &InputTypeContext<'_>, node: u64, event: &DefaultEvent<'_>) {
    if event.IsType("DOMActivate") {
        let operations = ButtonFormDefaults { context, node };
        if HTMLButtonElement::HandleFormDOMActivateWithOperations(&operations)
            == ButtonFormDefaultResult::Handled
        {
            event.SetDefaultHandled();
        }
        return;
    }
    let keyboard = ButtonKeyboard {
        context,
        node,
        event: *event,
    };
    if HTMLElement::HandleKeyboardActivationWithOperations(
        &event.TypeName(),
        &event.Key(),
        event.CharCode() as i32,
        &keyboard,
    )
    .default_handled
    {
        event.SetDefaultHandled();
    }
}

/// The form-activation facts of HTMLButtonElement::DefaultEventHandler
/// (html_button_element.cc:230-273) over the live DOM button.
pub(crate) struct ButtonFormDefaults<'a, 'b> {
    context: &'a InputTypeContext<'b>,
    node: u64,
}
impl ButtonFormDefaults<'_, '_> {
    pub(crate) fn Form(&self) -> Option<u64> {
        ReadNode(&self.context.document, self.node, |document, _, index| {
            document
                .FormOwner(index)
                .map(|form| document.Node(form).Id())
        })
        .flatten()
    }
    pub(crate) fn IsDisabledFormControl(&self) -> bool {
        IsDisabledFormControl(&self.context.document, self.node)
    }
    // HTMLFormElement::PrepareForSubmission(&event, this).
    pub(crate) fn PrepareForSubmission(&self, form: &u64) {
        SubmitForm(self.context, *form, Some(self.node), true);
    }
    // HTMLFormElement::reset().
    pub(crate) fn ResetForm(&self, form: &u64) {
        ResetForm(*form, self.context);
    }
    pub(crate) fn ControlType(&self) -> Type {
        HTMLButtonElement::TypeForAttributes(
            &self.TypeAttribute(),
            self.HasCommandOrCommandForAttribute(),
        )
    }
    pub(crate) fn TypeAttribute(&self) -> String {
        Attribute(&self.context.document, self.node, "type")
    }
    pub(crate) fn HasCommandOrCommandForAttribute(&self) -> bool {
        HasAttribute(&self.context.document, self.node, "command")
            || HasAttribute(&self.context.document, self.node, "commandfor")
    }
}

/// HTMLElement::HandleKeyboardActivation's element leaves over the live
/// `<button>` (html_element.cc:4210-4240).
pub(crate) struct ButtonKeyboard<'a, 'b> {
    context: &'a InputTypeContext<'b>,
    node: u64,
    event: DefaultEvent<'a>,
}
impl ButtonKeyboard<'_, '_> {
    // Element::SetActive: the Document's active (pressed) element.
    pub(crate) fn SetActive(&self, active: bool) {
        let Some(element) = self.context.Element(self.node) else {
            return;
        };
        let mut state = self.context.interaction_state.borrow_mut();
        if active {
            state.active_element = Some(element);
        } else if state.active_element == Some(element) {
            state.active_element = None;
        }
    }
    pub(crate) fn IsActive(&self) -> bool {
        self.context
            .interaction_state
            .borrow()
            .active_element
            .is_some_and(|element| element.Id() == self.node)
    }
    // HTMLElement::DispatchSimulatedClick(&event).
    pub(crate) fn DispatchSimulatedClick(&self) {
        self.context
            .host
            .DispatchSimulatedClick(self.node, self.event.Native());
    }
}
