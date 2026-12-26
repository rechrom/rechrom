//! Node default actions dispatched by the element's Blink class over the
//! live DOM owner (HTMLElementFactory classes, `HTMLElementClass`).
pub(crate) mod anchor;
pub(crate) mod button;
pub(crate) mod scroll_marker;

use super::{
    default_event::DefaultEvent,
    input_types::IsDisabledFormControl,
    InputTypeContext, ReadNode,
};
use crate::core::html::forms::{
    html_input_element::HTMLInputElement,
    input_type_view::{ClickHandlingState, InputTypeView},
};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use crate::{
    core::dom::{
        element,
        node,
    },
    core::html::forms::{
        html_label_element::{
            HTMLLabelElement, LabelClickValues, PreparedLabelSelection,
        },
        spin_button_element::SpinButtonElement,
        text_control_inner_elements::SearchFieldCancelButtonElement,
    },
    core::html::html_element_class::HTMLElementClass,
    core::html::html_summary_element::HTMLSummaryElement,
    public::mojom::input::focus_type::FocusType,
    public::web::web_autofill_state::WebAutofillState,
};

/// The search field's host input, borrowed for the cancel button's default
/// action (text_control_inner_elements.cc:231-247).
pub(crate) struct SearchCancelHost<'a, 'b> {
    context: &'a InputTypeContext<'b>,
    host: u64,
}
impl SearchCancelHost<'_, '_> {
    pub(crate) fn IsDisabledOrReadOnly(&self) -> bool {
        IsDisabledFormControl(&self.context.document, self.host)
            || super::HasAttribute(&self.context.document, self.host, "readonly")
    }
    pub(crate) fn SetValueForUser(&self, value: &[u16]) {
        let value = String::from_utf16_lossy(value);
        let changed = ReadNode(&self.context.document, self.host, |document, _, index| {
            document.ControlValue(index) != value
        })
        .unwrap_or(false);
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: self.host,
            value,
            ..Default::default()
        });
        if changed {
            // HTMLInputElement::SetValueForUser sets the value with
            // TextFieldEventBehavior::kDispatchChangeEvent, which
            // TextFieldInputType::SetValue (text_field_input_type.cc) turns
            // into an input event while the user is still editing the
            // focused field (the change event follows when editing ends),
            // and a change event otherwise.
            let focused = self
                .context
                .interaction_state
                .borrow()
                .focused_element
                .map(dom::Element::Id)
                == Some(self.host);
            if focused {
                self.context.DispatchInputEvent(self.host);
            } else {
                self.context.DispatchChangeEvent(self.host);
            }
        }
    }
    pub(crate) fn SetAutofillState(&self, state: WebAutofillState) {
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlAutofillState,
            target_node_id: self.host,
            autofill_state: match state {
                WebAutofillState::kNotFilled => dom::DOMAutofillState::kNotFilled,
                WebAutofillState::kPreviewed => dom::DOMAutofillState::kPreviewed,
                WebAutofillState::kAutofilled => dom::DOMAutofillState::kAutofilled,
            },
            ..Default::default()
        });
    }
    pub(crate) fn OnSearch(&self) {
        // Source search_input_type.cc DispatchSearchEvent:
        // GetElement().DispatchEvent(*Event::CreateBubble(event_type_names::kSearch)).
        use interaction_event_dispatch::core::dom::events::event::{Event, EventRef};
        let search = Event::CreateBubble("search", self.context.clock.as_ref());
        self.context.DispatchEvent(self.host, EventRef::new(search));
    }
}

/// HTMLFormControlElement::DefaultEventHandler's popover-invoker tail
/// (html_form_control_element.cc:437-490): a DOMActivate not yet handled on
/// a valid popover trigger (IsValidPopoverTrigger, cc:392-399) runs its
/// popovertarget's HandleCommandInternal with the popovertargetaction
/// (popoverTargetElement, cc:406-435), unless the activation came from
/// inside that popover nested in the invoker (cc:448-455).
pub(crate) fn HandleFormControlPopoverTarget(
    context: &InputTypeContext<'_>,
    node: u64,
    event: &DefaultEvent<'_>,
) {
    use crate::core::html::popover_lifecycle::PopoverTriggerAction;
    use dom::persistent_document::DOMInputType;
    if event.DefaultHandled() || !event.IsType("DOMActivate") {
        return;
    }
    let raw_target = event.TargetNodeId();
    let target = ReadNode(&context.document, node, |document, element, index| {
        // SupportsPopoverTriggering: HTMLButtonElement, and the button-like
        // input types (button, submit, reset, image).
        let supports = element.IsHTMLElement("button")
            || (element.IsHTMLElement("input")
                && matches!(
                    document.InputType(index),
                    Some(
                        DOMInputType::kButton
                            | DOMInputType::kSubmit
                            | DOMInputType::kReset
                            | DOMInputType::kImage
                    )
                ));
        if !document.IsInTreeScope(index) || !supports || document.IsDisabledFormControl(index) {
            return None;
        }
        // !(Form() && IsSuccessfulSubmitButton()).
        if document.FormOwner(index).is_some() && document.CanBeSuccessfulSubmitButton(index) {
            return None;
        }
        let popover = document.GetElementAttributeResolvingReferenceTarget(index, "popovertarget")?;
        // DynamicTo<HTMLElement> + IsPopover(); the popover owner re-checks
        // the parsed popover type before acting.
        if document.Node(popover).Namespace() != dom::persistent_document::DOMNamespace::kHTML
            || document.Node(popover).FindAttribute("popover").is_none()
        {
            return None;
        }
        let action = match element
            .FindAttribute("popovertargetaction")
            .map(|attribute| attribute.value.to_ascii_lowercase())
            .as_deref()
        {
            Some("show") => PopoverTriggerAction::Show,
            Some("hide") => PopoverTriggerAction::Hide,
            _ => PopoverTriggerAction::Toggle,
        };
        let nested = document.FindNodeById(raw_target).is_some_and(|raw| {
            popover != index
                && document.IsShadowIncludingInclusiveAncestor(index, popover)
                && document.IsShadowIncludingInclusiveAncestor(popover, raw)
        });
        (!nested).then(|| (document.Node(popover).Id(), action))
    })
    .flatten();
    if let Some((popover, action)) = target {
        context.host.HandlePopoverInvokerCommand(popover, node, action);
    }
}

/// What Node::PreDispatchEventHandler handed EventDispatcher for one
/// dispatch: for an HTMLInputElement, its InputTypeView (whose
/// is_in_click_handler_ spans the pair) and the ClickHandlingState
/// (html_input_element.cc:1566-1600).
#[derive(Default)]
pub struct DefaultActivationState<'a> {
    pub input_type_view: Option<Box<dyn InputTypeView<'a> + 'a>>,
    pub input_state: Option<ClickHandlingState>,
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
    // cpp: interaction/default_event_handler.cc:11-32,67-72
    fn LabelControl(&self, label: u64) -> Option<u64> {
        ReadNode(&self.context.document, label, |document, _, index| {
            document
                .LabelControl(index)
                .map(|control| document.Node(control).Id())
        })
        .flatten()
    }
    /// The Blink class HTMLElementFactory constructed this element as; the
    /// default actions below match on it in place of Blink's virtual calls.
    fn ClassOf(&self, id: u64) -> HTMLElementClass {
        super::input_types::ElementClass(&self.context, id)
    }
    fn MainDetailsForSummary(&self, id: u64) -> Option<(u64, bool)> {
        ReadNode(&self.context.document, id, |document, node, index| {
            if !document.IsDetailsMainSummary(index) {
                return None;
            }
            let details = node
                .Parent()
                .filter(|&index| document.Node(index).IsHTMLElement("details"))
                .or_else(|| document.OwnerShadowHost(index))?;
            Some((
                document.Node(details).Id(),
                document.Node(details).FindAttribute("open").is_some(),
            ))
        })
        .flatten()
    }
    fn ClickTargetIsControlInsideSummary(&self, target: u64, summary: u64) -> bool {
        element::IsClickableControlWithOperations(&summary, Some(target), &ClickableControlNodes(self))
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
    // cpp: interaction/default_event_handler.cc:74-78
    pub fn HasActivationBehavior(&self, node: u64) -> bool {
        // The interactive PseudoElement overrides: ScrollMarkerPseudoElement,
        // ScrollButtonPseudoElement and InterestButtonPseudoElement
        // (scroll_marker_pseudo_element.h:24, scroll_button_pseudo_element.h:26,
        // interest_button_pseudo_element.h:20).
        let pseudo_activation = ReadNode(&self.context.document, node, |document, _, index| {
            document
                .PseudoElementFacts(index)
                .map(|facts| facts.HasActivationBehavior())
        })
        .flatten();
        if let Some(has_activation_behavior) = pseudo_activation {
            return has_activation_behavior;
        }
        if IsDisabledFormControl(&self.context.document, node) {
            return false;
        }
        match self.ClassOf(node) {
            // HTMLAnchorElement::HasActivationBehavior: a link.
            class if class.IsAnchor() && anchor::IsLink(&self.context, node) => true,
            HTMLElementClass::Label => self.LabelControl(node).is_some(),
            HTMLElementClass::Summary if self.MainDetailsForSummary(node).is_some() => true,
            HTMLElementClass::Input => self.InputElement(node).HasActivationBehavior(),
            HTMLElementClass::Button => button::HasActivationBehavior(),
            _ => false,
        }
    }
    // cpp: interaction/default_event_handler.cc:81-90
    pub fn LegacyPreActivationBehavior(
        &self,
        node: u64,
        event: &DefaultEvent<'_>,
    ) -> Option<DefaultActivationState<'a>> {
        match self.ClassOf(node) {
            HTMLElementClass::Label => return None,
            HTMLElementClass::Summary if self.MainDetailsForSummary(node).is_some() => {
                return Some(DefaultActivationState::default());
            }
            HTMLElementClass::Input => {
                // HTMLInputElement::PreDispatchEventHandler: the view stays
                // with this dispatch until PostDispatchEventHandler.
                let element = self.InputElement(node);
                let view = element.CreateInputTypeView();
                let input_state = element.LegacyPreActivationBehavior(&*view, event);
                return Some(DefaultActivationState {
                    input_type_view: Some(view),
                    input_state,
                });
            }
            _ => {}
        }
        Some(DefaultActivationState::default())
    }
    // cpp: interaction/default_event_handler.cc:92-99
    pub fn RunActivationBehavior(
        &self,
        node: u64,
        event: &DefaultEvent<'_>,
        state: Option<&DefaultActivationState<'a>>,
    ) {
        match self.ClassOf(node) {
            HTMLElementClass::Summary if self.MainDetailsForSummary(node).is_some() => return,
            HTMLElementClass::Label => return,
            _ => {}
        }
        if let Some(state) = state {
            if let Some(view) = &state.input_type_view {
                // HTMLInputElement::PostDispatchEventHandler.
                view.GetElement().RunActivationBehavior(
                    &**view,
                    event,
                    state.input_state.as_ref(),
                );
            }
        }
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
                if let Some((details, open)) = self.MainDetailsForSummary(node) {
                    if HTMLSummaryElement::HandleDOMActivate(
                        true,
                        event.IsType("DOMActivate"),
                        || self.ClickTargetIsControlInsideSummary(event.TargetNodeId(), node),
                        || {
                            (self.context.emit_mutation)(&DOMMutation {
                                mutation_type: if open {
                                    DOMMutationType::kRemoveAttribute
                                } else {
                                    DOMMutationType::kSetAttribute
                                },
                                target_node_id: details,
                                name: "open".into(),
                                ..Default::default()
                            })
                        },
                    ) {
            event.SetDefaultHandled();
        };
                    if event.DefaultHandled() {
                        return;
                    }
                    // html_summary_element.cc:198-200: a main summary's
                    // Enter keypress / Space keyup dispatch the simulated
                    // click whose DOMActivate toggles its details.
                    if button::HandleKeyboardActivation(&self.context, node, event) {
                        return;
                    }
                }
            }
            HTMLElementClass::Label => {
                let state = self.context.default_action_state.Label(node);
                if HTMLLabelElement::HandleDefaultEventWithOperations(
                    &state,
                    &PageLabelDefault {
                        handler: self,
                        label: node,
                        event: *event,
                    },
                    event.IsType("click"),
                    event.Trusted(),
                ) {
            event.SetDefaultHandled();
        };
                if event.DefaultHandled() {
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
                if SpinButtonElement::IsSpinButtonElement(&self.context, node) =>
            {
                // SpinButtonElement::DefaultEventHandler (spin_button_element.
                // cc:66-127); an event it leaves unhandled continues to the
                // HTMLDivElement / Node defaults below.
                SpinButtonElement::new(self.context.clone(), node).DefaultEventHandler(event);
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
                        let input = SearchCancelHost {
                            context: &self.context,
                            host,
                        };
                        if SearchFieldCancelButtonElement::HandleDefaultEventWithInput(
                            &input,
                            true,
                            Some(0),
                        ) {
            event.SetDefaultHandled();
        };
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
        };
        }
    }
}

/// HTMLLabelElement::DefaultEventHandler's reads and effects over the live
/// label, its control and the click (html_label_element.cc:186-293).
pub(crate) struct PageLabelDefault<'a, 'b> {
    handler: &'a DefaultEventHandler<'b>,
    label: u64,
    event: DefaultEvent<'a>,
}
impl PageLabelDefault<'_, '_> {
    pub(crate) fn Control(&self) -> Option<u64> {
        self.handler.LabelControl(self.label)
    }
    pub(crate) fn RawTarget(&self) -> Option<u64> {
        Some(self.event.TargetNodeId())
    }
    pub(crate) fn ControlContains(&self, control: &u64, target: &u64) -> bool {
        ReadNode(
            &self.handler.context.document,
            *target,
            |document, _, index| {
                document.FindNodeById(*control).is_some_and(|control| {
                    document.IsShadowIncludingInclusiveAncestor(control, index)
                })
            },
        )
        .unwrap_or(false)
    }
    pub(crate) fn TargetIsInteractiveContent(&self, _: &u64) -> bool {
        let Some(path) = self.event.PathNodeIds() else {
            return false;
        };
        HTMLLabelElement::IsInteractiveContentInPath(
            path.into_iter(),
            &self.label,
            |left, right| left == right,
            |id| {
                ReadNode(
                    &self.handler.context.document,
                    *id,
                    |document, node, index| {
                        node.IsHTMLElement("button")
                            || node.IsHTMLElement("label")
                            || document.IsNativeHTMLInteractiveContent(index)
                    },
                )
                .unwrap_or(false)
            },
        )
    }
    pub(crate) fn PreparedSelection(&self) -> PreparedLabelSelection {
        PreparedLabelSelection {
            has_frame: true,
            label_layout_selectable: self.handler.context.host.CanStartSelection(self.label),
            selection_is_range: self.handler.context.host.DocumentSelectionIsRange(),
            mouse_down_was_single_click_in_selection: self
                .handler
                .context
                .selection_controller_state
                .MouseDownWasSingleClickInSelection(),
        }
    }
    pub(crate) fn MouseClickValues(&self) -> Option<LabelClickValues> {
        // HTMLLabelElement::DefaultEventHandler reads the click's MouseEvent.
        let owner = self.event.Native().borrow();
        let mouse = owner.AsMouseEvent()?;
        Some(LabelClickValues {
            has_position: mouse.HasPosition(),
            click_count: mouse.ClickCount().max(1) as _,
        })
    }
    pub(crate) fn TargetCanStartSelection(&self, target: &u64) -> bool {
        self.handler.context.host.CanStartSelection(*target)
    }
    pub(crate) fn ControlIsMouseFocusableOrDelegatesFocus(&self, control: &u64) -> bool {
        !IsDisabledFormControl(&self.handler.context.document, *control)
    }
    pub(crate) fn FocusControl(&self, control: &u64, focus_type: FocusType) {
        self.handler
            .context
            .host
            .FocusWithParams(*control, &HTMLLabelElement::ControlFocusParams(focus_type));
    }
    pub(crate) fn DispatchSimulatedClick(&self, control: &u64) {
        // Source html_label_element.cc:274-275: keep the original event and
        // source node guard/active-state lifecycle for the control click.
        self.handler.context.host.DispatchSimulatedClick(*control, self.event.Native());
    }
}

/// Element::IsClickableControl's node reads over the live DOM
/// (element.cc:9184-9205).
pub(crate) struct ClickableControlNodes<'a, 'b>(pub(crate) &'a DefaultEventHandler<'b>);
impl ClickableControlNodes<'_, '_> {
    pub(crate) fn IsElement(&self, node: &u64) -> bool {
        ReadNode(&self.0.context.document, *node, |_, node, _| {
            node.Type() == dom::persistent_document::DOMNodeType::kElement
        })
        .unwrap_or(false)
    }
    pub(crate) fn IsFormControlElement(&self, node: &u64) -> bool {
        ReadNode(&self.0.context.document, *node, |document, _, index| {
            document.IsFormControlElement(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn OwnerShadowHost(&self, node: &u64) -> Option<u64> {
        ReadNode(&self.0.context.document, *node, |document, _, index| {
            document
                .OwnerShadowHost(index)
                .map(|index| document.Node(index).Id())
        })
        .flatten()
    }
    pub(crate) fn ParentOrShadowHostNode(&self, node: &u64) -> Option<u64> {
        ReadNode(&self.0.context.document, *node, |document, node, index| {
            node.Parent()
                .or_else(|| document.OwnerShadowHost(index))
                .map(|index| document.Node(index).Id())
        })
        .flatten()
    }
    pub(crate) fn HasActivationBehavior(&self, node: &u64) -> bool {
        DefaultEventHandler::HasActivationBehavior(self.0, *node)
            || ReadNode(&self.0.context.document, *node, |_, node, _| {
                node.IsHTMLElement("a") && node.FindAttribute("href").is_some()
            })
            .unwrap_or(false)
    }
    pub(crate) fn SameNode(&self, left: &u64, right: &u64) -> bool {
        left == right
    }
}
