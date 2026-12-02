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
    forms::html_button_element::{
        ButtonFormActivationOperations, ButtonFormDefaultOperations, ButtonFormDefaultResult,
        HTMLButtonElement, Type,
    },
    html_element::{HTMLElement, HTMLElementKeyboardActivationOperations},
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

struct ButtonFormDefaults<'a, 'b> {
    context: &'a InputTypeContext<'b>,
    node: u64,
}
impl ButtonFormActivationOperations<u64> for ButtonFormDefaults<'_, '_> {
    fn Form(&self) -> Option<u64> {
        ReadNode(&self.context.document, self.node, |document, _, index| {
            document
                .FormOwner(index)
                .map(|form| document.Node(form).Id())
        })
        .flatten()
    }
    fn IsDisabledFormControl(&self) -> bool {
        IsDisabledFormControl(&self.context.document, self.node)
    }
    // HTMLFormElement::PrepareForSubmission(&event, this).
    fn PrepareForSubmission(&self, form: &u64) {
        SubmitForm(self.context, *form, Some(self.node), true);
    }
    // HTMLFormElement::reset().
    fn ResetForm(&self, form: &u64) {
        ResetForm(*form, self.context);
    }
}
impl ButtonFormDefaultOperations<u64> for ButtonFormDefaults<'_, '_> {
    fn ControlType(&self) -> Type {
        HTMLButtonElement::TypeForAttributes(
            &self.TypeAttribute(),
            self.HasCommandOrCommandForAttribute(),
        )
    }
    fn TypeAttribute(&self) -> String {
        Attribute(&self.context.document, self.node, "type")
    }
    fn HasCommandOrCommandForAttribute(&self) -> bool {
        HasAttribute(&self.context.document, self.node, "command")
            || HasAttribute(&self.context.document, self.node, "commandfor")
    }
}

struct ButtonKeyboard<'a, 'b> {
    context: &'a InputTypeContext<'b>,
    node: u64,
    event: DefaultEvent<'a>,
}
impl HTMLElementKeyboardActivationOperations for ButtonKeyboard<'_, '_> {
    // Element::SetActive: the Document's active (pressed) element.
    fn SetActive(&self, active: bool) {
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
    fn IsActive(&self) -> bool {
        self.context
            .interaction_state
            .borrow()
            .active_element
            .is_some_and(|element| element.Id() == self.node)
    }
    // HTMLElement::DispatchSimulatedClick(&event).
    fn DispatchSimulatedClick(&self) {
        self.context
            .host
            .DispatchSimulatedClick(self.node, self.event.Native());
    }
}
