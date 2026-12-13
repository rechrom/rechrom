// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_element.cc:1938-2245,2260-2478,2498-2803.
// PopupLifecycle provides atomic operations on the existing element/document
// owner. Event calls and focus calls may reenter every function below.
use dom_values::popup_types::*;
use crate::default_actions_unit::popup_lifecycle::{PointerDomError, PopupLifecycle};

/// html_element.h PopoverTriggerAction: the `popovertargetaction` of a
/// popover invoker (html_form_control_element.cc:425-434). kNone is the
/// absent-target value, represented by the invoker having no target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverTriggerAction {
    Toggle,
    Show,
    Hide,
}

// Source: html_element.cc:3288-3329, HTMLElement::HandleCommandInternal's
// popover branch, reached from HTMLFormControlElement::DefaultEventHandler
// (html_form_control_element.cc:446-488) with popovertargetaction mapped to
// togglePopover / showPopover / hidePopover; the hide case wins over show.
pub fn HandlePopoverInvokerCommand(
    e: &PopupLifecycle<'_>,
    node: u64,
    invoker: u64,
    action: PopoverTriggerAction,
) -> Result<(), PointerDomError> {
    UpdatePopoverAttribute(e, node)?;
    if e.Kind(node) == PopoverValueType::None {
        return Ok(());
    }
    let can_show = e.Ready(node, true)
        && matches!(action, PopoverTriggerAction::Toggle | PopoverTriggerAction::Show);
    let can_hide = e.Ready(node, false)
        && matches!(action, PopoverTriggerAction::Toggle | PopoverTriggerAction::Hide);
    if can_hide {
        HidePopoverInternal(
            e,
            node,
            Some(invoker),
            HidePopoverFocusBehavior::FocusPreviousElement,
            HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
        )?;
    } else if can_show {
        // HTMLElement::InvokePopover (html_element.cc:3191-3194).
        ShowPopoverInternal(e, node, Some(invoker))?;
    }
    Ok(())
}

// Source: html_element.cc:1295-1372. Re-read the live attribute after any
// beforetoggle listener has changed it; never restore a stale parsed type.
pub fn UpdatePopoverAttribute(
    e: &PopupLifecycle<'_>,
    node: u64,
) -> Result<(), PointerDomError> {
    if e.DatalistManagesPopover(node) {
        return Ok(());
    }
    let mut kind = e.AttributeType(node);
    if e.Kind(node) != PopoverValueType::None {
        if e.Kind(node) == kind {
            return Ok(());
        }
        if e.PopoverOpen(node) {
            HidePopoverInternal(
                e,
                node,
                None,
                HidePopoverFocusBehavior::FocusPreviousElement,
                HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
            )?;
            kind = e.AttributeType(node);
        }
    }
    if kind == PopoverValueType::None {
        if e.Kind(node) != PopoverValueType::None {
            if e.IsMenuList(node) {
                e.SetType(node, PopoverValueType::Auto);
            } else {
                e.RemoveData(node);
            }
        }
    } else {
        e.SetType(node, kind);
    }
    Ok(())
}
struct Hiding<'a, 'p> {
    e: &'a PopupLifecycle<'p>,
    node: u64,
    was: bool,
}
impl Drop for Hiding<'_, '_> {
    fn drop(&mut self) {
        self.e.EndHide(self.node, self.was);
    }
}
struct Showing<'a, 'p> {
    e: &'a PopupLifecycle<'p>,
    was: bool,
}
impl Drop for Showing<'_, '_> {
    fn drop(&mut self) {
        self.e.EndShow(self.was);
    }
}
fn Top(e: &PopupLifecycle<'_>, hint: bool) -> Option<u64> {
    e.StackLen(hint).checked_sub(1).map(|i| e.StackAt(hint, i))
}
fn TopIgnoring(
    e: &PopupLifecycle<'_>,
    hint: bool,
    held: &[u64],
) -> Option<u64> {
    let mut index = e.StackLen(hint);
    for expected in held {
        index = index.checked_sub(1)?;
        if e.StackAt(hint, index) != *expected {
            return None;
        }
    }
    index.checked_sub(1).map(|i| e.StackAt(hint, i))
}

// Source: html_element.cc:2260-2290.
pub fn CloseEntirePopoverStack(
    e: &PopupLifecycle<'_>,
    hint: bool,
    focus: HidePopoverFocusBehavior,
    transition: HidePopoverTransitionBehavior,
) -> Result<PopoverHideResult, PointerDomError> {
    let mut held = Vec::new();
    while let Some(top) = Top(e, hint) {
        if HidePopoverInternal(e, top, None, focus, transition)?
            == PopoverHideResult::ForcedOpenByInspector
        {
            assert_eq!(e.StackPop(hint), Some(top));
            held.push(top);
        }
    }
    let forced = !held.is_empty();
    for node in held.into_iter().rev() {
        e.StackPush(hint, node);
    }
    Ok(if forced {
        PopoverHideResult::ForcedOpenByInspector
    } else {
        PopoverHideResult::Hidden
    })
}

fn HideStackUntil(
    e: &PopupLifecycle<'_>,
    hint: bool,
    endpoint: u64,
    focus: HidePopoverFocusBehavior,
    mut transition: HidePopoverTransitionBehavior,
    held_out: &mut Vec<u64>,
) -> Result<PopoverHideResult, PointerDomError> {
    if e.HintNewBehavior() && !e.StackContains(hint, endpoint) {
        return CloseEntirePopoverStack(e, hint, focus, transition);
    }
    let mut result = PopoverHideResult::Hidden;
    loop {
        held_out.clear();
        if e.HintNewBehavior() && !e.StackContains(hint, endpoint) {
            return Ok(PopoverHideResult::Hidden);
        }
        let mut last = None;
        for index in (0..e.StackLen(hint)).rev() {
            let node = e.StackAt(hint, index);
            if node == endpoint {
                break;
            }
            last = Some(node);
        }
        let Some(last) = last else {
            return Ok(PopoverHideResult::Hidden);
        };
        while e.PopoverOpen(last) {
            let top = Top(e, hint).expect("source popover stack contains last to hide");
            if HidePopoverInternal(e, top, None, focus, transition)?
                == PopoverHideResult::ForcedOpenByInspector
            {
                held_out.push(top);
                assert_eq!(e.StackPop(hint), Some(top));
                if e.HintNewBehavior() && hint && e.StackLen(hint) == 0 {
                    e.SetHintParent(None);
                }
                if top == last {
                    break;
                }
            }
        }
        let repeating = (held_out.is_empty() || e.StackLen(hint) != 0)
            && e.StackContains(hint, endpoint)
            && Top(e, hint) != Some(endpoint);
        if repeating {
            assert!(!e.HintNewBehavior());
            transition = HidePopoverTransitionBehavior::NoEventsNoWaiting;
            e.WarningReentrantPopover();
        }
        if !held_out.is_empty() {
            for &node in held_out.iter().rev() {
                e.StackPush(hint, node);
            }
            result = PopoverHideResult::ForcedOpenByInspector;
        }
        if !repeating {
            return Ok(result);
        }
    }
}

// Source: html_element.cc:2300-2478. The caller's inspector list is in the
// source's top-to-bottom order and refers to the original popover identities.
pub fn HideAllPopoversUntil(
    e: &PopupLifecycle<'_>,
    endpoint: Option<u64>,
    focus: HidePopoverFocusBehavior,
    transition: HidePopoverTransitionBehavior,
    held: &mut Vec<u64>,
) -> Result<PopoverHideResult, PointerDomError> {
    if endpoint.is_some_and(|node| !e.PopoverOpen(node)) {
        return Ok(PopoverHideResult::Hidden);
    }
    let Some(endpoint) = endpoint else {
        if CloseEntirePopoverStack(e, true, focus, transition)?
            == PopoverHideResult::ForcedOpenByInspector
        {
            return Ok(PopoverHideResult::ForcedOpenByInspector);
        }
        if e.HintNewBehavior() {
            e.SetHintParent(None);
        }
        return CloseEntirePopoverStack(e, false, focus, transition);
    };
    if e.StackContains(true, endpoint) {
        let result = HideStackUntil(e, true, endpoint, focus, transition, held)?;
        if e.HintNewBehavior() && e.HidingNestingCount() == 0 {
            let result = if let Some(parent) = e
                .HintParent()
                .filter(|&parent| e.StackContains(false, parent))
            {
                HideStackUntil(e, false, parent, focus, transition, &mut Vec::new())?
            } else {
                CloseEntirePopoverStack(e, false, focus, transition)?
            };
            if result == PopoverHideResult::ForcedOpenByInspector {
                return Ok(result);
            }
        }
        return Ok(result);
    }
    if e.StackContains(false, endpoint) {
        if CloseEntirePopoverStack(e, true, focus, transition)?
            == PopoverHideResult::ForcedOpenByInspector
        {
            return Ok(PopoverHideResult::ForcedOpenByInspector);
        }
        if e.HintNewBehavior() {
            e.SetHintParent(None);
        }
        return HideStackUntil(e, false, endpoint, focus, transition, held);
    }
    Ok(PopoverHideResult::Hidden)
}

// Source: html_element.cc:2498-2803.
pub fn HidePopoverInternal(
    e: &PopupLifecycle<'_>,
    node: u64,
    invoker: Option<u64>,
    focus: HidePopoverFocusBehavior,
    mut transition: HidePopoverTransitionBehavior,
) -> Result<PopoverHideResult, PointerDomError> {
    if e.ForcedOpen(node) {
        return Ok(PopoverHideResult::ForcedOpenByInspector);
    }
    if !e.Ready(node, false) {
        return Ok(PopoverHideResult::Hidden);
    }
    let was = e.BeginHide(node);
    let _scope = Hiding { e, node, was };
    if was {
        transition = HidePopoverTransitionBehavior::NoEventsNoWaiting;
    }
    let mut held = Vec::new();
    let mut hint = None;
    if matches!(
        e.Kind(node),
        PopoverValueType::Auto | PopoverValueType::Hint
    ) {
        if e.HintNewBehavior() && e.HintParent() == Some(node) {
            CloseEntirePopoverStack(e, true, focus, transition)?;
            e.SetHintParent(None);
        }
        HideAllPopoversUntil(e, Some(node), focus, transition, &mut held)?;
        if !e.Ready(node, false) {
            return Ok(PopoverHideResult::Hidden);
        }
        hint = Some(TopIgnoring(e, false, &held) != Some(node));
    }
    e.MarkInvokersDirty(node);
    if transition == HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions {
        if !e.BeforeToggle(node, false, invoker) {
            return Ok(PopoverHideResult::Hidden);
        }
        if !e.Ready(node, false) {
            return Ok(PopoverHideResult::Hidden);
        }
        if hint
            .is_some_and(|hint| e.StackLen(hint) != 0 && TopIgnoring(e, hint, &held) != Some(node))
        {
            e.WarningReentrantPopover();
            HideAllPopoversUntil(
                e,
                Some(node),
                focus,
                HidePopoverTransitionBehavior::NoEventsNoWaiting,
                &mut held,
            )?;
            if !e.Ready(node, false) {
                return Ok(PopoverHideResult::Hidden);
            }
        }
        e.LoseInterestWithoutClosing(node)?;
        if !e.Ready(node, false) {
            return Ok(PopoverHideResult::Hidden);
        }
        if hint
            .is_some_and(|hint| e.StackLen(hint) != 0 && TopIgnoring(e, hint, &held) != Some(node))
        {
            HideAllPopoversUntil(
                e,
                Some(node),
                focus,
                HidePopoverTransitionBehavior::NoEventsNoWaiting,
                &mut held,
            )?;
            if !e.Ready(node, false) {
                return Ok(PopoverHideResult::Hidden);
            }
        }
        e.QueueToggle(node, false, invoker)?;
        e.SchedulePopoverForTopLayerRemoval(node);
    } else {
        e.RemoveImmediately(node);
    }
    e.CommitHidden(node);
    e.RecheckMenuTriangleIfMenuList(node)?;
    e.RestoreFocusOnHide(node, focus);
    Ok(PopoverHideResult::Hidden)
}

// Source: html_element.cc:1938-2245.
pub fn ShowPopoverInternal(
    e: &PopupLifecycle<'_>,
    node: u64,
    invoker: Option<u64>,
) -> Result<(), PointerDomError> {
    if !e.Ready(node, true) {
        return Ok(());
    }
    let was = e.BeginShow();
    let _scope = Showing { e, was };
    let transition = if was || e.HidingNestingCount() != 0 {
        HidePopoverTransitionBehavior::NoEventsNoWaiting
    } else {
        HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions
    };
    if !e.BeforeToggle(node, true, invoker) || !e.Ready(node, true) {
        return Ok(());
    }
    let kind = e.Kind(node);
    let auto = kind == PopoverValueType::Auto;
    let mut stack_hint = None;
    if matches!(kind, PopoverValueType::Auto | PopoverValueType::Hint) {
        let focus = HidePopoverFocusBehavior::None;
        if !e.HintNewBehavior() {
            if let Some(ancestor) = (kind == PopoverValueType::Hint)
                .then(|| e.FindAncestor(node, invoker, Some(true)))
                .flatten()
            {
                HideAllPopoversUntil(e, Some(ancestor), focus, transition, &mut Vec::new())?;
                stack_hint = Some(true);
            } else {
                CloseEntirePopoverStack(e, true, focus, transition)?;
                if e.Kind(node) != kind || !e.Ready(node, true) {
                    return Ok(());
                }
                let ancestor = e.FindAncestor(node, invoker, Some(false));
                if auto || ancestor.is_some() {
                    HideAllPopoversUntil(e, ancestor, focus, transition, &mut Vec::new())?;
                    stack_hint = Some(false);
                } else {
                    stack_hint = Some(true);
                }
            }
        } else {
            let parent = e.FindAncestor(node, invoker, None);
            if parent.is_some_and(|parent| e.StackContains(true, parent)) {
                HideAllPopoversUntil(e, parent, focus, transition, &mut Vec::new())?;
                stack_hint = Some(true);
            } else {
                let result = CloseEntirePopoverStack(e, true, focus, transition)?;
                if result != PopoverHideResult::ForcedOpenByInspector {
                    e.SetHintParent(None);
                }
                if e.Kind(node) != kind || !e.Ready(node, true) {
                    return Ok(());
                }
                let parent = e.FindAncestor(node, invoker, None);
                if auto {
                    HideAllPopoversUntil(e, parent, focus, transition, &mut Vec::new())?;
                    if e.Kind(node) != kind || !e.Ready(node, true) {
                        return Ok(());
                    }
                    stack_hint = Some(false);
                } else {
                    if parent.is_some() && e.StackLen(true) == 0 {
                        e.SetHintParent(parent);
                    }
                    stack_hint = Some(true);
                }
            }
        }
        if e.Kind(node) != kind || !e.Ready(node, true) {
            return Ok(());
        }
    }
    let restore = stack_hint.is_some() && e.StackLen(true) == 0 && e.StackLen(false) == 0;
    let originally_focused = e.FocusedElement();
    e.MarkInvokersDirty(node);
    e.CommitShown(node, invoker, stack_hint);
    e.MaybeCreateMenuTriangle(node, invoker)?;
    e.FocusOnShow(node);
    if restore && e.PopoverOpen(node) {
        e.RememberPreviouslyFocused(node, originally_focused);
    }
    e.QueueToggle(node, true, invoker)
}
