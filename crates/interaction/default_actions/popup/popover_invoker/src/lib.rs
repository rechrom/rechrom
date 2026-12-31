//! Form control popover targets and DOMActivate eligibility.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/html_form_control_element.cc:392-490.
#![allow(non_snake_case)]

use dom::persistent_document::{DOMInputType, DOMNamespace};
use popup_context::{PopoverTriggerAction, PopupContext};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopoverTarget {
    pub node: u64,
    pub action: PopoverTriggerAction,
}

// Kept: HTMLFormControlElement::popoverTargetElement and the nested
// popover check run before the parent invokes the selected HTMLElement.
pub trait IPopoverInvokerEngine {
    fn Resolve(
        &self,
        frame: &PopupContext<'_>,
        invoker: u64,
        raw_target: Option<u64>,
    ) -> Option<PopoverTarget>;
}

pub struct PopoverInvokerEngine;

impl IPopoverInvokerEngine for PopoverInvokerEngine {
    fn Resolve(
        &self,
        frame: &PopupContext<'_>,
        invoker: u64,
        raw_target: Option<u64>,
    ) -> Option<PopoverTarget> {
        frame.Read(|document| {
            let index = document.FindNodeById(invoker)?;
            let element = document.Node(index);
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
            if !supports
                || !document.IsInTreeScope(index)
                || document.IsDisabledFormControl(index)
                || (document.FormOwner(index).is_some()
                    && document.CanBeSuccessfulSubmitButton(index))
            {
                return None;
            }
            let popover =
                document.GetElementAttributeResolvingReferenceTarget(index, "popovertarget")?;
            let target = document.Node(popover);
            if target.Namespace() != DOMNamespace::kHTML
                || target.FindAttribute("popover").is_none()
            {
                return None;
            }
            // DefaultEventHandler checks the original target even if dispatch
            // retargeted the event outside a shadow tree (cc:448-455).
            if popover != index
                && document.IsShadowIncludingInclusiveAncestor(index, popover)
                && raw_target
                    .and_then(|id| document.FindNodeById(id))
                    .is_some_and(|raw| document.IsShadowIncludingInclusiveAncestor(popover, raw))
            {
                return None;
            }
            let action = match element.FindAttribute("popovertargetaction") {
                Some(a) if a.value.eq_ignore_ascii_case("show") => PopoverTriggerAction::Show,
                Some(a) if a.value.eq_ignore_ascii_case("hide") => PopoverTriggerAction::Hide,
                _ => PopoverTriggerAction::Toggle,
            };
            Some(PopoverTarget {
                node: target.Id(),
                action,
            })
        })
    }
}
