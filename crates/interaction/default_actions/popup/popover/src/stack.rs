// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_element.cc:1938-2245,2260-2478,2498-2803.
use crate::{HidePopoverInternal, PointerDomError, PopoverInput};
use dom_values::popup_types::*;
fn Top(e: &PopoverInput<'_>, hint: bool) -> Option<u64> {
    e.StackLen(hint).checked_sub(1).map(|i| e.StackAt(hint, i))
}
pub(super) fn TopIgnoring(e: &PopoverInput<'_>, hint: bool, held: &[u64]) -> Option<u64> {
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
pub(super) fn CloseEntirePopoverStack(
    e: &PopoverInput<'_>,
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
    e: &PopoverInput<'_>,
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
        while e.frame.PopoverOpen(last) {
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
pub(super) fn HideAllPopoversUntil(
    e: &PopoverInput<'_>,
    endpoint: Option<u64>,
    focus: HidePopoverFocusBehavior,
    transition: HidePopoverTransitionBehavior,
    held: &mut Vec<u64>,
) -> Result<PopoverHideResult, PointerDomError> {
    if endpoint.is_some_and(|node| !e.frame.PopoverOpen(node)) {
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

impl PopoverInput<'_> {
    pub(super) fn StackLen(&self, hint: bool) -> usize {
        self.frame.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack.len()
            } else {
                d.PopupLifecycleState().auto_stack.len()
            }
        })
    }
    fn StackAt(&self, hint: bool, index: usize) -> u64 {
        self.frame.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack[index]
            } else {
                d.PopupLifecycleState().auto_stack[index]
            }
        })
    }
    pub(super) fn StackContains(&self, hint: bool, node: u64) -> bool {
        self.frame.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack.contains(&node)
            } else {
                d.PopupLifecycleState().auto_stack.contains(&node)
            }
        })
    }
    fn StackPop(&self, hint: bool) -> Option<u64> {
        self.frame.Write(|d| {
            if hint {
                d.PopupLifecycleStateMut().hint_stack.pop()
            } else {
                d.PopupLifecycleStateMut().auto_stack.pop()
            }
        })
    }
    fn StackPush(&self, hint: bool, node: u64) {
        self.frame.Write(|d| {
            if hint {
                d.PopupLifecycleStateMut().hint_stack.push(node)
            } else {
                d.PopupLifecycleStateMut().auto_stack.push(node)
            }
        });
    }
    pub(super) fn HintParent(&self) -> Option<u64> {
        self.frame
            .Read(|d| d.PopupLifecycleState().hint_stack_parent)
    }
    pub(super) fn SetHintParent(&self, node: Option<u64>) {
        self.frame
            .Write(|d| d.PopupLifecycleStateMut().hint_stack_parent = node);
    }

    // Rank a candidate in the requested stack. No script runs during
    // this read. An opening node is ordered above every live entry.
    pub(super) fn StackPosition(&self, id: u64, hint: Option<bool>) -> Option<usize> {
        self.frame.Read(|d| {
            let state = d.PopupLifecycleState();
            if hint != Some(false) {
                if let Some(i) = state.hint_stack.iter().rposition(|&n| n == id) {
                    return Some(state.auto_stack.len() + i);
                }
            }
            if hint == Some(true) {
                return None;
            }
            state.auto_stack.iter().rposition(|&n| n == id)
        })
    }
    pub(super) fn FindAncestor(
        &self,
        node: u64,
        invoker: Option<u64>,
        stack_hint: Option<bool>,
    ) -> Option<u64> {
        let mut best = None;
        let mut best_position = None;
        for mut candidate in [self.frame.ParentElementOrLocalOwner(node), invoker] {
            while let Some(current) = candidate {
                let Some(ancestor) = self.NearestOpenPopover(current) else {
                    break;
                };
                let position = if ancestor == node {
                    Some(usize::MAX)
                } else {
                    self.StackPosition(ancestor, stack_hint)
                };
                if position.is_none() {
                    break;
                }
                if !self.HintNewBehavior()
                    && self.Kind(node) != PopoverValueType::Hint
                    && self.Kind(ancestor) != PopoverValueType::Auto
                {
                    candidate = self.frame.ParentElementOrLocalOwner(ancestor);
                    continue;
                }
                if best_position < position {
                    best_position = position;
                    best = Some(ancestor);
                }
                break;
            }
        }
        best
    }
    pub(super) fn HidePopoversForDialog(&self, node: u64) -> Result<(), PointerDomError> {
        let endpoint = self.FindAncestor(
            node,
            None,
            if self.HintNewBehavior() {
                None
            } else if self.FindAncestor(node, None, Some(true)).is_some() {
                Some(true)
            } else {
                Some(false)
            },
        );
        self.HideAllPopoversUntil(
            endpoint,
            HidePopoverFocusBehavior::None,
            HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
        )
    }
}
