//! HTMLButtonElement::DefaultEventHandler (html_button_element.cc:230-273)
//! over the live DOM owner: the form submit / reset of its DOMActivate, and
//! HTMLElement::HandleKeyboardActivation (html_element.cc) for its keys.
//! A `<button>` is not an HTMLInputElement and has no InputType.

use super::super::{
    default_event::DefaultEvent,
    input_types::{IsDisabledFormControl, PrepareForSubmission, ResetForm},
    InputTypeContext, ReadNode,
};
use crate::core::html::forms::html_button_element::{
    ButtonFormDefaultResult, HTMLButtonElement, Type,
};

pub(super) fn HandleDefaultEvent(context: &InputTypeContext<'_>, node: u64, event: &DefaultEvent<'_>) {
    if event.IsType("DOMActivate") {
        let operations = ButtonFormDefaults { context, node };
        match HTMLButtonElement::HandleFormDOMActivateWithOperations(&operations) {
            ButtonFormDefaultResult::Handled => {
                event.SetDefaultHandled();
                return;
            }
            ButtonFormDefaultResult::Stop => return,
            ButtonFormDefaultResult::Continue => {}
        }
        // HandleCommandForActivation (html_button_element.cc:264-266): the
        // command / commandfor invokers are not connected yet. A DOMActivate
        // is no keyboard event, so HandleKeyboardActivation does not match
        // and the HTMLFormControlElement tail runs (cc:269-272).
        super::HandleFormControlPopoverTarget(context, node, event);
        return;
    }
    super::keyboard::HandleKey(
        context, node, crate::activation::KeyboardActivationTarget::Button, event,
    );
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
        PrepareForSubmission(self.context, *form, self.node);
    }
    // HTMLFormElement::reset().
    pub(crate) fn ResetForm(&self, form: &u64) {
        ResetForm(*form, self.context);
    }
    pub(crate) fn ControlType(&self) -> Type {
        ReadNode(&self.context.document, self.node, |_, node, _| node.ButtonType())
            .flatten()
            .expect("live form button")
    }
    pub(crate) fn HasAmbiguousCommand(&self) -> bool {
        ReadNode(&self.context.document, self.node, |_, node, _| {
            let attribute = |name: &str| {
                node.AttributesWithoutUpdate()
                    .iter()
                    .find(|attr| attr.namespace_uri.is_empty() && attr.local_name == name)
            };
            (attribute("command").is_some() || attribute("commandfor").is_some())
                && !attribute("type").is_some_and(|attr| attr.value.eq_ignore_ascii_case("button"))
        })
        .unwrap_or(false)
    }
}
