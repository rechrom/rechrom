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
    HandleKeyboardActivation(context, node, event);
}

/// HTMLElement::HandleKeyboardActivation (html_element.cc:4208-4240) over
/// the live element: HTMLButtonElement::DefaultEventHandler and
/// HTMLSummaryElement::DefaultEventHandler (html_summary_element.cc:188-204)
/// both call it. Returns the source's `true` (the event matched an
/// activation key).
pub(crate) fn HandleKeyboardActivation(
    context: &InputTypeContext<'_>,
    node: u64,
    event: &DefaultEvent<'_>,
) -> bool {
    let keyboard = ButtonKeyboard {
        context,
        node,
        event: *event,
    };
    let result = HTMLElement::HandleKeyboardActivationWithOperations(
        &event.TypeName(),
        &event.Key(),
        event.CharCode() as i32,
        &keyboard,
    );
    if result.default_handled {
        event.SetDefaultHandled();
    }
    result.matched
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
    // Element::SetActive (element.cc:13146-13193): the element's own
    // UserActionElementSet flag, not Document::active_element_ (the frozen
    // pointer active chain, document.cc:8977-9000). Writing the chain made a
    // hover recompute between keydown and keyup (the fake mouse move with no
    // button pressed, Document::UpdateActiveState(false, ...)) drop the
    // keyboard activation, so a Space keyup under the mouse never clicked.
    pub(crate) fn SetActive(&self, active: bool) {
        let mut document = self.context.document.borrow_mut();
        let document = document.GetDocumentMut();
        if let Some(index) = document.FindNodeById(self.node) {
            document.SetElementActive(index, active);
        }
    }
    // Element::IsActive (element.h): the same UserActionElementSet flag.
    pub(crate) fn IsActive(&self) -> bool {
        ReadNode(&self.context.document, self.node, |document, _, index| {
            document.IsElementActive(index)
        })
        .unwrap_or(false)
    }
    // HTMLElement::DispatchSimulatedClick(&event).
    pub(crate) fn DispatchSimulatedClick(&self) {
        self.context
            .host
            .DispatchSimulatedClick(self.node, self.event.Native());
    }
}
