// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: element.cc:1930-2086,12865-13148.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

mod schedule;

use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::EventInterface;
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::events::interest_event::InterestEvent;
use popup_context::{InterestChange, PointerDomError, PopupContext};
use schedule::{HandleInterestForHoverOrFocus, HandlePointerEventsForInterestFor, InterestSource};

/// Element borrows the active Document and calls back through the owning
/// popup turn. A queued task holds only the invoker and target identities.
pub struct InterestInput<'a> {
    pub frame: &'a PopupContext<'a>,
    pub host: &'a dyn IInterestHost,
}

// Kept: Element::InterestGained and InterestLost consult MenuSafeTriangle
// before dispatch and enter the HTMLElement steps after dispatch.
pub trait IInterestHost {
    fn ShouldDefer(&self, change: InterestChange) -> Result<bool, PointerDomError>;
    fn ShowForInterest(&self, node: u64, invoker: u64) -> Result<(), PointerDomError>;
    fn HideForInterest(&self, node: u64, invoker: u64) -> Result<(), PointerDomError>;
}

pub enum InterestAction<'a> {
    Pointer(&'a EventTargetRef, &'a str),
    Focus { node: u64, focused: bool },
    GainTask { invoker: u64, target: u64 },
    LossTask { invoker: u64, target: u64 },
    Replay(InterestChange),
    PopoverHiding(u64),
    AttributeChanged(u64),
    Removed(u64),
}

// Kept: Page-selected Element interest behavior (element.cc:1930-2086,
// 12865-13148), including focus restoration and live target resolution.
pub trait IInterestEngine {
    fn Handle(
        &self,
        input: &InterestInput<'_>,
        action: InterestAction<'_>,
    ) -> Result<(), PointerDomError>;
    fn InterestForElement(&self, input: &InterestInput<'_>, node: u64) -> Option<u64>;
    fn SuppressNextFocus(&self, input: &InterestInput<'_>, invoker: u64, target: u64);
}

pub struct InterestEngine;
impl IInterestEngine for InterestEngine {
    fn InterestForElement(&self, input: &InterestInput<'_>, node: u64) -> Option<u64> {
        input.InterestForElement(node)
    }
    fn SuppressNextFocus(&self, input: &InterestInput<'_>, invoker: u64, target: u64) {
        if input.InterestForElement(invoker) == Some(target) {
            input
                .frame
                .Apply(popup_context::PopupMutation::SuppressFocusInterest(invoker));
        }
    }
    fn Handle(
        &self,
        e: &InterestInput<'_>,
        action: InterestAction<'_>,
    ) -> Result<(), PointerDomError> {
        match action {
            InterestAction::Pointer(target, kind) => {
                if let Some(node) = e.frame.Id(target) {
                    HandlePointerEventsForInterestFor(e, node, kind)?;
                }
            }
            InterestAction::Focus { node, focused } => {
                let source = if focused {
                    InterestSource::Focus
                } else {
                    InterestSource::Blur
                };
                HandleInterestForHoverOrFocus(e, node, source)?;
            }
            InterestAction::GainTask { invoker, target } => {
                InterestGained(e, invoker, Some(target), InterestState::FullInterest)?;
            }
            InterestAction::LossTask { invoker, target } => {
                InterestLost(
                    e,
                    invoker,
                    Some(target),
                    InterestLostCancelable::Cancelable,
                    InterestLostPopoverBehavior::ClosePopovers,
                )?;
            }
            InterestAction::Replay(InterestChange::Gain(gain)) => {
                InterestGained(e, gain.invoker, Some(gain.target), gain.state)?;
            }
            InterestAction::Replay(InterestChange::Loss(loss)) => {
                InterestLost(
                    e,
                    loss.invoker,
                    Some(loss.target),
                    loss.cancelable,
                    loss.behavior,
                )?;
            }
            InterestAction::PopoverHiding(node) => {
                if let Some(invoker) = e.SourceInterestInvoker(node) {
                    InterestLost(
                        e,
                        invoker,
                        Some(node),
                        InterestLostCancelable::Cancelable,
                        InterestLostPopoverBehavior::DontClosePopovers,
                    )?;
                }
            }
            InterestAction::AttributeChanged(node) => {
                let target = e.ActiveTarget(node);
                if target != e.InterestForElement(node) {
                    e.ChangeInterestState(node, target, InterestState::NoInterest);
                }
            }
            InterestAction::Removed(node) => {
                if let Some(target) = e.ActiveTarget(node) {
                    e.ChangeInterestState(node, Some(target), InterestState::NoInterest);
                }
            }
        }
        Ok(())
    }
}
fn Continue(
    e: &InterestInput<'_>,
    invoker: u64,
    target: Option<u64>,
    state: InterestState,
) -> bool {
    target.is_some_and(|target| {
        e.IsInActiveTreeScope(invoker)
            && e.InterestForElement(invoker) == Some(target)
            && (state != InterestState::NoInterest
                || e.SourceInterestInvoker(target) == Some(invoker))
    })
}

// Source: element.cc:1945-2023.
fn InterestGained(
    e: &InterestInput<'_>,
    invoker: u64,
    target: Option<u64>,
    state: InterestState,
) -> Result<bool, PointerDomError> {
    assert_ne!(state, InterestState::NoInterest);
    if !Continue(e, invoker, target, state) {
        return Ok(false);
    }
    let target = target.unwrap();
    if e.host
        .ShouldDefer(InterestChange::Gain(DeferredInterestGain {
            invoker,
            target,
            state,
        }))?
    {
        return Ok(false);
    }
    if let Some(existing) = e.SourceInterestInvoker(target) {
        if existing == invoker {
            if state == InterestState::ExplicitInterest {
                e.ChangeInterestState(invoker, Some(target), state);
            }
            e.CancelLostTask(invoker);
            return Ok(false);
        }
        if !InterestLost(
            e,
            existing,
            Some(target),
            InterestLostCancelable::Cancelable,
            InterestLostPopoverBehavior::ClosePopovers,
        )? || !Continue(e, invoker, Some(target), state)
        {
            return Ok(false);
        }
    }
    if e.DispatchInterest("interest", target, invoker, true) {
        return Ok(false);
    }
    e.SetSourceInterestInvoker(target, invoker);
    e.ChangeInterestState(invoker, Some(target), state);
    e.host.ShowForInterest(target, invoker)?;
    Ok(true)
}

// Source: element.cc:2025-2075.
fn InterestLost(
    e: &InterestInput<'_>,
    invoker: u64,
    target: Option<u64>,
    cancelable: InterestLostCancelable,
    behavior: InterestLostPopoverBehavior,
) -> Result<bool, PointerDomError> {
    if e.ForcedInterest(invoker) || !Continue(e, invoker, target, InterestState::NoInterest) {
        return Ok(false);
    }
    let target = target.unwrap();
    if e.host
        .ShouldDefer(InterestChange::Loss(DeferredInterestLoss {
            invoker,
            target,
            cancelable,
            behavior,
        }))?
    {
        return Ok(false);
    }
    if e.DispatchInterest(
        "loseinterest",
        target,
        invoker,
        cancelable == InterestLostCancelable::Cancelable,
    ) {
        return Ok(false);
    }
    if e.SourceInterestInvoker(target) == Some(invoker) {
        e.ChangeInterestState(invoker, Some(target), InterestState::NoInterest);
    }
    if behavior == InterestLostPopoverBehavior::ClosePopovers {
        e.host.HideForInterest(target, invoker)?;
    }
    Ok(true)
}

impl InterestInput<'_> {
    fn InterestForElement(&self, node: u64) -> Option<u64> {
        self.frame.Read(|d| {
            let index = d.FindNodeById(node)?;
            let element = d.Node(index);
            let target = d
                .GetElementAttributeResolvingReferenceTarget(index, "interestfor")
                .or_else(|| d.MenuItemInvokedSubmenu(index))?;
            if !d.IsInTreeScope(index) || !d.IsInTreeScope(target) {
                return None;
            }
            let valid = if element.IsHTMLElement("button") {
                !d.IsDisabledFormControl(index)
            } else if element.IsHTMLElement("a") || element.IsHTMLElement("area") {
                element.FindAttribute("href").is_some()
            } else if element.IsHTMLElement("menuitem") {
                element.FindAttribute("disabled").is_none()
            } else {
                false
            };
            valid.then(|| d.Node(target).Id())
        })
    }

    fn ActiveTarget(&self, node: u64) -> Option<u64> {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .interest_invokers
                .get(&node)
                .and_then(|data| data.active_target)
        })
    }
    fn IsInActiveTreeScope(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.IsActive()
                && d.FindNodeById(node)
                    .is_some_and(|node| d.IsInTreeScope(node))
        })
    }
    fn SourceInterestInvoker(&self, node: u64) -> Option<u64> {
        let invoker = self
            .frame
            .Read(|d| d.PopupLifecycleState().interest_targets.get(&node).copied())?;
        self.InterestForElement(invoker).map(|_| invoker)
    }
    fn GetInterestState(&self, node: u64) -> InterestState {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .interest_invokers
                .get(&node)
                .map_or(InterestState::NoInterest, |data| data.state)
        })
    }
    fn ForcedInterest(&self, invoker: u64) -> bool {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .inspector_forced_interest_invokers
                .contains(&invoker)
        })
    }
    fn DispatchInterest(
        &self,
        kind: &'static str,
        target: u64,
        invoker: u64,
        cancelable: bool,
    ) -> bool {
        let Some(source) = self.frame.event_targets.ResolveTarget(invoker) else {
            return false;
        };
        let references = foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled();
        let mut event = InterestEvent::new(
            kind,
            source,
            cancelable,
            !references,
            references,
            self.frame.clock,
        );
        event.BaseEventMut().SetTrusted(true);
        let event = EventRef::new(event);
        self.frame.host.DispatchPopupEvent(target, event.clone());
        let canceled = event.borrow().BaseEvent().defaultPrevented();
        canceled
    }
    fn ChangeInterestState(&self, invoker: u64, target: Option<u64>, state: InterestState) {
        if self.GetInterestState(invoker) == state {
            return;
        }
        if state == InterestState::NoInterest {
            self.Cancel(invoker, true);
            self.Cancel(invoker, false);
        } else {
            self.Cancel(invoker, true);
        }
        self.frame.UpdateState(|s| {
            let data = s.interest_invokers.entry(invoker).or_default();
            if state == InterestState::NoInterest {
                s.elements_with_interest.retain(|&n| n != invoker);
                data.active_target = None;
                if let Some(target) = target {
                    s.interest_targets.remove(&target);
                }
            } else if data.state == InterestState::NoInterest {
                s.elements_with_interest.push(invoker);
                data.active_target = target;
            }
            data.state = state;
        });
        self.frame.InvalidateNodeStyle(invoker);
        if let Some(target) = target {
            self.frame.InvalidateNodeStyle(target);
        }
    }
    fn SetSourceInterestInvoker(&self, target: u64, invoker: u64) {
        self.frame.UpdateState(|popup| {
            popup
                .interest_targets
                .insert(target, invoker);
        });
    }
}
