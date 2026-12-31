// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_element.cc:3101-3189.
// The document retains the actual stacks and pointerdown identities. Every
// lifecycle call releases the query borrow before invoking script.
use crate::{PointerDomError, PopoverInput};
use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::EventInterface;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::events::pointer_event::PointerEventRef;

// Source: html_element.cc:3101-3132.
fn FindTopmostRelatedPopover(e: &PopoverInput<'_>, node: u64) -> Option<u64> {
    let direct = e.NearestOpenPopover(node);
    let invoker = e.NearestTargetPopoverForInvoker(node);
    if invoker.is_none() || e.PopoverStackPosition(direct) > e.PopoverStackPosition(invoker) {
        direct
    } else {
        invoker
    }
}

// Source: html_element.cc:3136-3174. Called before EventPath construction.
fn HandlePopoverLightDismiss(
    e: &PopoverInput<'_>,
    event_type: &str,
    target: u64,
) -> Result<(), PointerDomError> {
    if e.TopmostPopoverOrHint().is_none() {
        return Ok(());
    }
    if event_type == "pointerdown" {
        e.SetPopoverPointerdownTarget(FindTopmostRelatedPopover(e, target));
    } else if event_type == "pointerup" {
        let ancestor = FindTopmostRelatedPopover(e, target);
        let same = ancestor == e.PopoverPointerdownTarget();
        e.SetPopoverPointerdownTarget(None);
        if same {
            e.HideAllPopoversUntil(
                ancestor,
                HidePopoverFocusBehavior::None,
                HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
            )?;
        }
    }
    Ok(())
}

// Source: html_element.cc:3177-3189.
pub(super) fn HandlePopoverLightDismissForClick(
    e: &PopoverInput<'_>,
    down: u64,
    up: u64,
) -> Result<(), PointerDomError> {
    let down = FindTopmostRelatedPopover(e, down);
    let up = FindTopmostRelatedPopover(e, up);
    if down == up {
        e.HideAllPopoversUntil(
            up,
            HidePopoverFocusBehavior::None,
            HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
        )?;
    }
    Ok(())
}

impl PopoverInput<'_> {
    fn TopmostPopoverOrHint(&self) -> Option<u64> {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .hint_stack
                .last()
                .or(d.PopupLifecycleState().auto_stack.last())
                .copied()
        })
    }
    pub(super) fn NearestOpenPopover(&self, node: u64) -> Option<u64> {
        self.frame.Read(|d| {
            let mut node = d.FindNodeById(node);
            while let Some(index) = node {
                if d.PopoverOpen(index)
                    && d.PopupLifecycleState()
                        .popovers
                        .get(&d.Node(index).Id())
                        .is_some_and(|p| p.popover_type != PopoverValueType::Manual)
                {
                    return Some(d.Node(index).Id());
                }
                node = d.FlatTreeParent(index);
            }
            None
        })
    }
    fn NearestTargetPopoverForInvoker(&self, node: u64) -> Option<u64> {
        let mut node = Some(node);
        while let Some(id) = node {
            let target = self.frame.Read(|d| {
                let index = d.FindNodeById(id)?;
                let n = d.Node(index);
                let command = (n.IsHTMLElement("button") || n.IsHTMLElement("menuitem"))
                    .then(|| d.GetElementAttributeResolvingReferenceTarget(index, "commandfor"))
                    .flatten();
                let popover_target =
                    d.GetElementAttributeResolvingReferenceTarget(index, "popovertarget");

                command.or(popover_target).map(|target| d.Node(target).Id())
            });
            // Release the Document before calling the interest owner.
            let target = target.or_else(|| self.host.InterestForElement(id));
            if let Some(target) = target.filter(|&id| {
                self.frame.Read(|d| {
                    d.FindNodeById(id)
                        .is_some_and(|target| d.PopoverOpen(target))
                        && d.PopupLifecycleState()
                            .popovers
                            .get(&id)
                            .is_some_and(|p| p.popover_type != PopoverValueType::Manual)
                })
            }) {
                return Some(target);
            }
            node = self.frame.FlatTreeParent(id);
        }
        None
    }

    fn PopoverStackPosition(&self, node: Option<u64>) -> Option<usize> {
        node.and_then(|id| self.StackPosition(id, None))
    }
    fn PopoverPointerdownTarget(&self) -> Option<u64> {
        self.frame
            .Read(|d| d.PopupLifecycleState().popover_pointerdown_target)
    }
    fn SetPopoverPointerdownTarget(&self, target: Option<u64>) {
        self.frame
            .Write(|d| d.PopupLifecycleStateMut().popover_pointerdown_target = target);
    }
    pub(super) fn HideAllPopoversUntil(
        &self,
        endpoint: Option<u64>,
        focus: HidePopoverFocusBehavior,
        transition: HidePopoverTransitionBehavior,
    ) -> Result<(), PointerDomError> {
        crate::stack::HideAllPopoversUntil(self, endpoint, focus, transition, &mut Vec::new())?;
        Ok(())
    }
    /// HTMLElement::HandlePopoverLightDismiss (html_element.cc), from
    /// PointerEventManager on pointerdown / pointerup.
    pub(super) fn HandlePopoverLightDismiss(
        &self,
        event: &PointerEventRef,
        target: &EventTargetRef,
    ) -> Result<(), PointerDomError> {
        let Some(target) = self.frame.Id(target) else {
            return Ok(());
        };
        let kind = event.borrow().BaseEvent().r#type().to_owned();
        self::HandlePopoverLightDismiss(self, &kind, target)
    }
}
