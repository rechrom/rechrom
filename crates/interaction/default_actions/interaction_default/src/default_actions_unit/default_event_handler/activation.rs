//! Translate the current node and event at Blink's activation hooks.
//! The event dispatcher owns the click state. No borrowed view spans script.
use super::{
    anchor, DefaultEvent, DefaultEventHandler, HTMLElementClass, HTMLInputElement, ReadNode,
};
use crate::{
    activation::{
        ActivationInput, ActivationInputType, ActivationTarget, ClickHandlingState,
        IActivationFrame, ICheckableFrame,
    },
    core::html::forms::{
        input_type::{TextFieldEventBehavior, Type},
        radio_input_type::RadioInputType,
    },
};
use interaction_event_dispatch::core::dom::events::event_dispatcher::{
    EventDispatchHandlingState, EventDispatchHandlingStateRef,
};
use std::{any::Any, rc::Rc};

struct InputClick(ClickHandlingState);
impl EventDispatchHandlingState for InputClick {}

impl DefaultEventHandler<'_> {
    pub fn HasActivationBehavior(&self, node: u64) -> bool {
        let Some(engine) = self.context.host.ActivationEngine() else {
            return false;
        };
        // Scroll marker/button and interest button pseudo-elements supply
        // their own virtual, before HTML element classification.
        let target = ReadNode(&self.context.document, node, |document, _, index| {
            if let Some(facts) = document.PseudoElementFacts(index) {
                return Some(ActivationTarget::Pseudo {
                    interactive: facts.HasActivationBehavior(),
                });
            }
            document
                .IsDisabledFormControl(index)
                .then_some(ActivationTarget::Disabled)
        });
        let Some(target) = target else { return false };
        let target = target.unwrap_or_else(|| match self.ClassOf(node) {
            class if class.IsAnchor() => ActivationTarget::Anchor {
                link: anchor::IsLink(&self.context, node),
            },
            HTMLElementClass::Label => ActivationTarget::Label,
            HTMLElementClass::Summary => ActivationTarget::Summary,
            HTMLElementClass::Input => ActivationTarget::Input,
            HTMLElementClass::Button => ActivationTarget::Button,
            _ => ActivationTarget::Other,
        });
        engine.HasActivationBehavior(node, target)
    }

    pub(in crate::default_actions_unit) fn LegacyPreActivationBehavior(
        &self,
        node: u64,
        event: &DefaultEvent<'_>,
    ) -> Option<EventDispatchHandlingStateRef> {
        let engine = self.context.host.ActivationEngine()?;
        if !matches!(self.ClassOf(node), HTMLElementClass::Input) {
            return None;
        }
        let frame = ActivationFrame {
            element: self.InputElement(node),
            event: *event,
        };
        let state = engine.LegacyPreActivationBehavior(&frame.Input())?;
        Some(Rc::new(InputClick(state)))
    }

    pub(in crate::default_actions_unit) fn RunActivationBehavior(
        &self,
        node: u64,
        event: &DefaultEvent<'_>,
        state: &EventDispatchHandlingStateRef,
    ) {
        // HTMLInputElement::RunActivationBehavior, html_input_element.cc:1584-1600.
        // The state belongs to this dispatch, the type to the live element.
        let Some(state) = (state.as_ref() as &dyn Any).downcast_ref::<InputClick>() else {
            return;
        };
        let Some(engine) = self.context.host.ActivationEngine() else {
            return;
        };
        let frame = ActivationFrame {
            element: self.InputElement(node),
            event: *event,
        };
        engine.RunActivationBehavior(&frame.Input(), &state.0);
    }
}

struct ActivationFrame<'a, 'e> {
    element: HTMLInputElement<'a>,
    event: DefaultEvent<'e>,
}

impl ActivationFrame<'_, '_> {
    fn Input(&self) -> ActivationInput<'_> {
        ActivationInput {
            node: self.element.NodeId(),
            kind: match self.element.FormControlType() {
                Some(Type::kCheckbox) => ActivationInputType::Checkbox,
                Some(Type::kRadio) => ActivationInputType::Radio,
                _ => ActivationInputType::Other,
            },
            frame: self,
        }
    }
}

impl IActivationFrame for ActivationFrame<'_, '_> {
    fn IsPrimaryClick(&self) -> bool {
        self.event.IsType("click")
            && self.event.Native().borrow().IsMouseEvent()
            && self.event.Button() == Some(0)
    }
    fn IsImplicitSubmissionTextInput(&self) -> bool {
        self.event.IsType("textInput")
            && self
                .element
                .CreateInputTypeView()
                .ShouldSubmitImplicitly(&self.event)
    }
    fn StopPropagation(&self) {
        self.event
            .Native()
            .borrow_mut()
            .BaseEventMut()
            .stopPropagation();
    }
    fn SetDefaultHandled(&self) {
        self.event.SetDefaultHandled();
    }
}

impl ICheckableFrame for ActivationFrame<'_, '_> {
    fn Checked(&self) -> bool {
        self.element.Checked()
    }
    fn Indeterminate(&self) -> bool {
        self.element.indeterminate()
    }
    fn CheckedRadioButtonForGroup(&self) -> Option<u64> {
        RadioInputType::CheckedButtonFor(&self.element)
    }
    fn SetChecked(&self, checked: bool) {
        self.element
            .SetChecked(checked, TextFieldEventBehavior::kDispatchChangeEvent);
    }
    fn SetIndeterminate(&self, value: bool) {
        self.element.setIndeterminate(value);
    }
    fn RestoreChecked(&self, checked: bool) {
        self.element
            .SetChecked(checked, TextFieldEventBehavior::kDispatchNoEvent);
    }
    fn RestoreRadioIfInSameGroup(&self, previous: u64) {
        if RadioInputType::IsInSameGroup(&self.element, previous) {
            HTMLInputElement::new(self.element.Context().clone(), previous)
                .SetChecked(true, TextFieldEventBehavior::kDispatchNoEvent);
        }
    }
    fn DefaultPreventedOrHandled(&self) -> bool {
        self.event.DefaultPrevented() || self.event.DefaultHandled()
    }
    fn CommitChange(&self) {
        if self.event.Trusted()
            && (self.element.FormControlType() != Some(Type::kRadio)
                || foundation::RuntimeEnabledFeatures::CSSUserValidAndUserInvalidForRadioEnabled())
        {
            self.element.SetUserHasEditedTheField();
        }
        self.element.DispatchInputAndChangeEventIfNeeded();
    }
}
