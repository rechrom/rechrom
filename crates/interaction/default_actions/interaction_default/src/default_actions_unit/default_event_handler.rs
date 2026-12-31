//! Node default actions dispatched by the element's Blink class over the
//! live DOM owner (HTMLElementFactory classes, `HTMLElementClass`).
mod activation;
pub(crate) mod keyboard;
mod label;
mod summary;
pub(crate) mod anchor;
pub(crate) mod button;
pub(crate) mod scroll_marker;

use super::{
    default_event::DefaultEvent,
    input_types::IsDisabledFormControl,
    InputTypeContext, ReadNode,
};
use crate::core::html::forms::html_input_element::HTMLInputElement;
use crate::{
    core::dom::node,
    core::html::forms::text_control_inner_elements::SearchFieldCancelButtonElement,
    core::html::html_element_class::HTMLElementClass,
};

/// HTMLFormControlElement::DefaultEventHandler (html_form_control_element.cc:437-455).
fn HandleFormControlPopoverTarget(
    context: &InputTypeContext<'_>,
    node: u64,
    event: &DefaultEvent<'_>,
) {
    if !event.DefaultHandled() && event.IsType("DOMActivate") {
        context
            .host
            .DispatchPopupInput(crate::popup::PopupInput::FormControlActivated {
                invoker: node,
                raw_target: event.RawTargetNodeId(),
            });
    }
}

// cpp: interaction/default_event_handler.h:24-44
// cpp: interaction/default_event_handler.cc:40-54
pub struct DefaultEventHandler<'a> {
    context: InputTypeContext<'a>,
}
impl<'a> DefaultEventHandler<'a> {
    pub fn new(context: InputTypeContext<'a>) -> Self {
        Self { context }
    }
    /// The turn borrow these default actions run on.
    pub fn Context(&self) -> &InputTypeContext<'a> {
        &self.context
    }
    /// The HTMLInputElement at `node` for this turn.
    fn InputElement(&self, node: u64) -> HTMLInputElement<'a> {
        HTMLInputElement::new(self.context.clone(), node)
    }
    /// The Blink class HTMLElementFactory constructed this element as; the
    /// default actions below match on it in place of Blink's virtual calls.
    fn ClassOf(&self, id: u64) -> HTMLElementClass {
        super::input_types::ElementClass(&self.context, id)
    }
    /// TextControlInnerEditorElement's OwnerShadowHost: the text control
    /// whose inner editor `id` is; None for any other node.
    fn TextControlInnerEditorHost(&self, id: u64) -> Option<u64> {
        ReadNode(&self.context.document, id, |document, _, index| {
            document
                .TextControlInnerEditorHost(index)
                .map(|host| document.Node(host).Id())
        })
        .flatten()
    }
    fn SearchCancelButtonHost(&self, id: u64) -> Option<u64> {
        ReadNode(&self.context.document, id, |document, _, index| {
            document
                .SearchCancelButtonHost(index)
                .map(|host| document.Node(host).Id())
        })
        .flatten()
    }
    // cpp: interaction/default_event_handler.cc:101-120
    pub fn Handle(&self, node: u64, event: &DefaultEvent<'_>) {
        if event.DefaultHandled() || event.DefaultPrevented() {
            return;
        }
        // ScrollMarkerPseudoElement::DefaultEventHandler (scroll_marker_
        // pseudo_element.cc:58-114); what it does not intercept falls through
        // to PseudoElement / Element / Node below.
        if scroll_marker::HandleDefaultEvent(&self.context, node, event) {
            return;
        }
        // DateTimeFieldElement::DefaultEventHandler (date_time_field_element.
        // cc:54-70): a field of a temporal input handles its keyboard events
        // before HTMLElement / Node.
        if (event.IsType("keydown") || event.IsType("keypress"))
            && super::ReadNode(&self.context.document, node, |d, _, i| {
                d.DateTimeFieldOwner(i).is_some()
            })
            .unwrap_or(false)
        {
            super::form_validation::HandleDateTimeFieldKeyboardEvent(&self.context, node, event);
            if event.DefaultHandled() {
                return;
            }
        }
        // Each arm is that class's DefaultEventHandler; an arm that does not
        // handle the event falls through to HTMLElement / Node below, as
        // Blink's overrides call their base class.
        match self.ClassOf(node) {
            class if class.IsAnchor() => {
                if anchor::HandleDefaultEvent(&self.context, node, event) {
                    return;
                }
            }
            HTMLElementClass::Summary => {
                if self.HandleSummary(node, event) {
                    return;
                }
            }
            HTMLElementClass::Option => {
                crate::select_frame::OptionDefaultEventHandler(&self.context, node, event);
            }
            HTMLElementClass::Label if event.IsType("click") => {
                if self.HandleLabelClick(node, event) {
                    event.SetDefaultHandled();
                    return;
                }
            }
            class if class.IsFormControl() => {
                // HTMLInputElement::DefaultEventHandler's (and
                // HTMLFormControlElement's) disabled-control return.
                if IsDisabledFormControl(&self.context.document, node) {
                    return;
                }
                match class {
                    HTMLElementClass::Input => {
                        if event.IsType("mousedown") {
                            browser_tracing::instant(
                                "input",
                                "DefaultEventHandler.InputMousedown",
                                &[("target_is_input", (event.TargetNodeId() == node) as u8 as f64)],
                            );
                        }
                        self.InputElement(node).DefaultEventHandler(event);
                        // HTMLInputElement::DefaultEventHandler's tail reaches
                        // HTMLFormControlElement::DefaultEventHandler.
                        HandleFormControlPopoverTarget(&self.context, node, event);
                    }
                    HTMLElementClass::Button => {
                        button::HandleDefaultEvent(&self.context, node, event)
                    }
                    HTMLElementClass::Select => super::input_types::SelectDefaultEventHandler(
                        &self.context,
                        node,
                        event,
                    ),
                    // HTMLTextAreaElement: TextControlElement's defaults are the
                    // editing path and the Node tail.
                    _ => {}
                }
            }
            HTMLElementClass::Other
                if ReadNode(&self.context.document, node, |d, _, i| {
                    d.TextFieldSpinButtonHost(i).is_some()
                }).unwrap_or(false) =>
            {
                // SpinButtonElement::DefaultEventHandler (spin_button_element.
                // cc:66-127); an event it leaves unhandled continues to the
                // HTMLDivElement / Node defaults below.
                self.context.HandleSpinMouse(node, event);
            }
            HTMLElementClass::Other => {
                // TextControlInnerEditorElement::DefaultEventHandler
                // (text_control_inner_elements.cc:97-106): the text control's
                // scroller is its UA-shadow inner editor, whose non-composed
                // scroll / scrollend event stops at the shadow root
                // (Document::EnqueueScrollEventForNode, document.cc:
                // 6609-6628), so the same event is dispatched again at the
                // shadow host for the page to hear; the handler continues.
                if event.IsType("scroll") || event.IsType("scrollend") {
                    if let Some(host) = self.TextControlInnerEditorHost(node) {
                        let _ = self.context.DispatchEvent(host, event.Native().clone());
                    }
                }
                // cpp: SearchFieldCancelButtonElement::DefaultEventHandler. The
                // retained UA-shadow cancel button of <input type=search> clears
                // its host on a primary click, dispatches the SetValueForUser
                // change event, then the search event.
                if event.IsType("click")
                    && event.TargetNodeId() == node
                    && event.Button() == Some(0)
                {
                    if let Some(host) = self.SearchCancelButtonHost(node) {
                        let input = HTMLInputElement::new(self.context.clone(), host);
                        if SearchFieldCancelButtonElement::HandleDefaultEventWithInput(
                            &input,
                            true,
                            Some(0),
                        ) {
                            event.SetDefaultHandled();
                        }
                        return;
                    }
                }
            }
            _ => {}
        }
        if !event.DefaultHandled()
            && event.IsType("click")
            && event.TargetNodeId() == node
        {
            if node::HandleClickDefaultAction(|| {
                self.context.host.DispatchDOMActivate(node, event.Native())
            }) {
                event.SetDefaultHandled();
            }
        }
    }
}
