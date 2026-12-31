// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_element.cc:1938-2245,2260-2478,2498-2803.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

mod dismiss;
mod focus;
mod stack;

use close_watcher::{CloseWatcherInput, ICloseWatcherEngine};
use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::events::pointer_event::PointerEventRef;
use popup_context::{PointerDomError, PopupContext, PopupTask};
use stack::{CloseEntirePopoverStack, HideAllPopoversUntil, TopIgnoring};

pub use popup_context::PopoverTriggerAction;

/// The current Page lends the same watcher policy to dialogs and popovers.
/// Event listeners may reenter this engine on the same Document.
pub struct PopoverInput<'a> {
    pub frame: &'a PopupContext<'a>,
    pub watchers: &'a dyn ICloseWatcherEngine<PointerDomError>,
    pub watcher_input: CloseWatcherInput<'a, PointerDomError>,
    pub host: &'a dyn IPopoverHost,
}

// Kept: HTMLElement::ShowPopoverInternal and HidePopoverInternal call
// HTMLDialogElement, Element interest and HTMLMenuListElement synchronously.
pub trait IPopoverHost {
    fn FocusDialog(&self, node: u64);
    fn InterestForElement(&self, node: u64) -> Option<u64>;
    fn SuppressNextFocus(&self, invoker: u64, target: u64);
    fn LoseInterestWithoutClosing(&self, node: u64) -> Result<(), PointerDomError>;
    fn MaybeCreateMenuTriangle(
        &self,
        node: u64,
        invoker: Option<u64>,
    ) -> Result<(), PointerDomError>;
    fn RecheckMenuTriangle(&self) -> Result<(), PointerDomError>;
}

/// Script commands validate the receiver. Native listeners have already
/// selected their target and enter the corresponding internal steps.
pub enum PopoverEvent<'a> {
    ShowSelectPicker {
        node: u64,
        select: u64,
    },
    HideSelectPicker {
        node: u64,
        normal: bool,
    },
    SetOpen {
        node: u64,
        open: bool,
        source: Option<u64>,
    },
    Invoke {
        node: u64,
        invoker: u64,
        action: PopoverTriggerAction,
    },
    AttributeChanged(u64),
    Removed(u64),
    InterestGained {
        node: u64,
        invoker: u64,
    },
    InterestLost {
        node: u64,
        invoker: u64,
    },
    WatcherClosed(u64),
    DialogOpening(u64),
    Pointer(&'a PointerEventRef, &'a EventTargetRef),
    Click {
        down: u64,
        up: u64,
    },
    Toggle {
        node: u64,
        old_open: bool,
        new_open: bool,
        source: Option<u64>,
    },
}

// Kept: Page-selected HTMLElement popover behavior (html_element.cc)
// and the menu safe triangle's two queries over the auto popover stack.
pub trait IPopoverEngine {
    fn Handle(
        &self,
        input: &PopoverInput<'_>,
        event: PopoverEvent<'_>,
    ) -> Result<(), PointerDomError>;
    fn IsTopmostMenu(&self, frame: &PopupContext<'_>, submenu: u64) -> bool;
    fn IsInMenuChain(&self, frame: &PopupContext<'_>, submenu: u64, target: u64) -> bool;
}

pub struct PopoverEngine;

impl IPopoverEngine for PopoverEngine {
    fn Handle(&self, e: &PopoverInput<'_>, event: PopoverEvent<'_>) -> Result<(), PointerDomError> {
        match event {
            // select_type.cc:773-797,857-873. These are internal calls on the
            // select's UA shadow picker. No script receiver validation or
            // popovertarget command is involved.
            PopoverEvent::ShowSelectPicker { node, select } => {
                if e.PickerOwner(node) == Some(select) {
                    UpdatePopoverAttribute(e, node)?;
                    ShowPopoverInternal(e, node, Some(select))?;
                    e.FocusSelectPicker(node, select);
                }
            }
            PopoverEvent::HideSelectPicker { node, normal } => {
                if e.PickerOwner(node).is_some() && e.frame.PopoverOpen(node) {
                    if normal {
                        e.HideWithFocusRestore(node, None)?;
                    } else {
                        HidePopoverInternal(
                            e,
                            node,
                            None,
                            HidePopoverFocusBehavior::None,
                            HidePopoverTransitionBehavior::NoEventsNoWaiting,
                        )?;
                    }
                }
            }
            PopoverEvent::SetOpen { node, open, source } => e.SetPopoverOpen(node, open, source)?,
            PopoverEvent::Invoke {
                node,
                invoker,
                action,
            } => HandlePopoverInvokerCommand(e, node, invoker, action)?,
            PopoverEvent::AttributeChanged(node) => UpdatePopoverAttribute(e, node)?,
            PopoverEvent::Removed(node) => {
                e.frame.RemoveImmediately(node);
                e.CommitHidden(node);
                e.RestoreFocusOnHide(node, HidePopoverFocusBehavior::None);
            }
            PopoverEvent::InterestGained { node, invoker } => {
                if e.frame.Read(|d| {
                    d.FindNodeById(node)
                        .is_some_and(|target| d.IsPopover(target) && !d.PopoverOpen(target))
                }) {
                    ShowPopoverInternal(e, node, Some(invoker))?;
                }
            }
            PopoverEvent::InterestLost { node, invoker } => {
                if e.frame.PopoverOpen(node) {
                    e.HideWithFocusRestore(node, Some(invoker))?;
                }
            }
            PopoverEvent::WatcherClosed(node) => e.HideWithFocusRestore(node, None)?,
            PopoverEvent::DialogOpening(node) => e.HidePopoversForDialog(node)?,
            PopoverEvent::Pointer(event, target) => e.HandlePopoverLightDismiss(event, target)?,
            PopoverEvent::Click { down, up } => {
                dismiss::HandlePopoverLightDismissForClick(e, down, up)?
            }
            PopoverEvent::Toggle {
                node,
                old_open,
                new_open,
                source,
            } => {
                e.frame.Write(|d| {
                    if let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) {
                        data.pending_toggle_event_task = None;
                    }
                });
                e.frame
                    .Toggle(node, "toggle", old_open, new_open, source, false);
            }
        }
        Ok(())
    }
    fn IsTopmostMenu(&self, frame: &PopupContext<'_>, submenu: u64) -> bool {
        frame.Read(|d| {
            let stack = &d.PopupLifecycleState().auto_stack;
            stack
                .iter()
                .position(|&node| node == submenu)
                .is_some_and(|index| {
                    !stack[index + 1..].iter().any(|&id| {
                        d.FindNodeById(id)
                            .is_some_and(|node| d.Node(node).IsHTMLElement("menulist"))
                    })
                })
        })
    }
    fn IsInMenuChain(&self, frame: &PopupContext<'_>, submenu: u64, target: u64) -> bool {
        frame.Read(|d| {
            let stack = &d.PopupLifecycleState().auto_stack;
            stack
                .iter()
                .position(|&node| node == submenu)
                .is_some_and(|index| stack[..=index].contains(&target))
        })
    }
}

// Source: html_element.cc:3288-3329, HTMLElement::HandleCommandInternal's
// popover branch, reached from HTMLFormControlElement::DefaultEventHandler
// (html_form_control_element.cc:446-488) with popovertargetaction mapped to
// togglePopover / showPopover / hidePopover; the hide case wins over show.
fn HandlePopoverInvokerCommand(
    e: &PopoverInput<'_>,
    node: u64,
    invoker: u64,
    action: PopoverTriggerAction,
) -> Result<(), PointerDomError> {
    UpdatePopoverAttribute(e, node)?;
    if e.Kind(node) == PopoverValueType::None {
        return Ok(());
    }
    let can_show = e.Ready(node, true)
        && matches!(
            action,
            PopoverTriggerAction::Toggle | PopoverTriggerAction::Show
        );
    let can_hide = e.Ready(node, false)
        && matches!(
            action,
            PopoverTriggerAction::Toggle | PopoverTriggerAction::Hide
        );
    if can_hide {
        e.HideWithFocusRestore(node, Some(invoker))?;
    } else if can_show {
        // HTMLElement::InvokePopover (html_element.cc:3191-3194).
        ShowPopoverInternal(e, node, Some(invoker))?;
    }
    Ok(())
}

// Source: html_element.cc:1295-1372. Re-read the live attribute after any
// beforetoggle listener has changed it; never restore a stale parsed type.
fn UpdatePopoverAttribute(e: &PopoverInput<'_>, node: u64) -> Result<(), PointerDomError> {
    if e.DatalistManagesPopover(node) {
        return Ok(());
    }
    let mut kind = e.AttributeType(node);
    if e.Kind(node) != PopoverValueType::None {
        if e.Kind(node) == kind {
            return Ok(());
        }
        if e.frame.PopoverOpen(node) {
            e.HideWithFocusRestore(node, None)?;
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
    e: &'a PopoverInput<'p>,
    node: u64,
    was: bool,
}
impl Drop for Hiding<'_, '_> {
    fn drop(&mut self) {
        self.e.EndHide(self.node, self.was);
    }
}
struct Showing<'a, 'p> {
    e: &'a PopoverInput<'p>,
    was: bool,
}
impl Drop for Showing<'_, '_> {
    fn drop(&mut self) {
        self.e.EndShow(self.was);
    }
}
// Source: html_element.cc:2498-2803.
fn HidePopoverInternal(
    e: &PopoverInput<'_>,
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
        e.host.LoseInterestWithoutClosing(node)?;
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
        e.frame.RemoveImmediately(node);
    }
    e.CommitHidden(node);
    if e.IsMenuList(node) {
        e.host.RecheckMenuTriangle()?;
    }
    e.RestoreFocusOnHide(node, focus);
    Ok(PopoverHideResult::Hidden)
}

// Source: html_element.cc:1938-2245.
fn ShowPopoverInternal(
    e: &PopoverInput<'_>,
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
    let originally_focused = e.frame.FocusedElement();
    e.MarkInvokersDirty(node);
    e.CommitShown(node, invoker, stack_hint);
    e.host.MaybeCreateMenuTriangle(node, invoker)?;
    e.FocusOnShow(node);
    if restore && e.frame.PopoverOpen(node) {
        e.RememberPreviouslyFocused(node, originally_focused);
    }
    e.QueueToggle(node, true, invoker)
}

impl PopoverInput<'_> {
    fn Ready(&self, node: u64, show: bool) -> bool {
        self.frame.Read(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return false;
            };
            d.IsActive()
                && d.IsPopover(index)
                && d.IsConnectedToDocument(index)
                && d.PopoverOpen(index) != show
                && (!show || (!d.DialogIsModal(index) && d.FullscreenElement() != Some(index)))
        })
    }
    fn Kind(&self, node: u64) -> PopoverValueType {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .popovers
                .get(&node)
                .map_or(PopoverValueType::None, |p| p.popover_type)
        })
    }
    fn HintNewBehavior(&self) -> bool {
        foundation::RuntimeEnabledFeatures::PopoverHintNewBehaviorEnabled()
    }
    fn HidingNestingCount(&self) -> usize {
        self.frame
            .Read(|d| d.PopupLifecycleState().popover_hiding_nesting_count)
    }
    fn BeginHide(&self, node: u64) -> bool {
        self.frame.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            let was = s.popovers.get(&node).is_some_and(|p| p.hiding_this_popover);
            if let Some(p) = s.popovers.get_mut(&node) {
                p.hiding_this_popover = true;
            }
            s.popover_hiding_nesting_count += 1;
            was
        })
    }
    fn EndHide(&self, node: u64, was_hiding: bool) {
        self.frame.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            if let Some(p) = s.popovers.get_mut(&node) {
                p.hiding_this_popover = was_hiding;
            }
            s.popover_hiding_nesting_count = s
                .popover_hiding_nesting_count
                .checked_sub(1)
                .expect("balanced ScopedPopoverHiding");
        });
    }
    fn BeginShow(&self) -> bool {
        self.frame
            .Write(|d| std::mem::replace(&mut d.PopupLifecycleStateMut().popover_showing, true))
    }
    fn EndShow(&self, was: bool) {
        self.frame
            .Write(|d| d.PopupLifecycleStateMut().popover_showing = was);
    }
    fn ForcedOpen(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .inspector_forced_popovers
                .contains(&node)
        })
    }
    fn BeforeToggle(&self, node: u64, opening: bool, source: Option<u64>) -> bool {
        self.frame
            .Toggle(node, "beforetoggle", !opening, opening, source, opening)
    }
    fn QueueToggle(
        &self,
        node: u64,
        opening: bool,
        source: Option<u64>,
    ) -> Result<(), PointerDomError> {
        let services = self.frame.Services()?;
        let (old_open, pending) = self.frame.Write(|d| {
            let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) else {
                return (!opening, None);
            };
            let pending = data.pending_toggle_event_task.take();
            let old = if pending.is_some() {
                !data.pending_toggle_event_started_closed
            } else {
                !opening
            };
            if pending.is_none() {
                data.pending_toggle_event_started_closed = opening;
            }
            (old, pending)
        });
        if let Some(pending) = pending {
            services.CancelTask(pending);
        }
        let task = services.PostTask(
            0.0,
            PopupTask::Toggle {
                node,
                old_open,
                new_open: opening,
                source,
                dialog: false,
            },
        );
        self.frame.Write(|d| {
            if let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) {
                data.pending_toggle_event_task = Some(task);
            }
        });
        Ok(())
    }
    fn MarkInvokersDirty(&self, node: u64) {
        self.frame.InvalidateNodeStyle(node);
    }
    fn SchedulePopoverForTopLayerRemoval(&self, node: u64) {
        self.frame.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.ScheduleForTopLayerRemoval(node, PopupTopLayerReason::Popover);
            }
        });
    }
    fn CommitHidden(&self, node: u64) {
        self.frame.Write(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return;
            };
            {
                let s = d.PopupLifecycleStateMut();
                s.auto_stack.retain(|&id| id != node);
                s.hint_stack.retain(|&id| id != node);
                if s.hint_stack.is_empty() {
                    s.hint_stack_parent = None;
                }
                if let Some(data) = s.popovers.get_mut(&node) {
                    data.visibility_state = PopoverVisibilityState::Hidden;
                }
            }
            d.SetPopoverInvoker(index, None);
            d.RemoveAllOpenPopover(index);
            d.InvalidateNodeStyle(index);
            if let Some(host) = d.ShadowHost(d.TreeScopeRoot(index)) {
                d.InvalidateNodeStyle(host);
            }
        });
    }
    fn CommitShown(&self, node: u64, invoker: Option<u64>, stack_hint: Option<bool>) {
        self.frame.Write(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return;
            };
            let watcher = stack_hint.map(|_| {
                d.PopupLifecycleStateMut()
                    .CreateCloseWatcher(CloseWatcherOwner::Popover(node))
            });
            // Stack insertion follows after releasing this DOM write borrow.
            {
                let s = d.PopupLifecycleStateMut();
                if let Some(hint) = stack_hint {
                    let stack = if hint {
                        &mut s.hint_stack
                    } else {
                        &mut s.auto_stack
                    };
                    assert!(!stack.contains(&node));
                    stack.push(node);
                }
                let data = s.popovers.entry(node).or_default();
                data.previously_focused_element = None;
                data.visibility_state = PopoverVisibilityState::Showing;
                data.implicit_anchor = invoker;
                data.close_watcher = watcher;
            }
            d.AddToTopLayer(index);
            let source = invoker.and_then(|id| d.FindNodeById(id));
            d.SetPopoverInvoker(index, source);
            d.AddAllOpenPopover(index);
            d.InvalidateNodeStyle(index);
            if let Some(host) = d.ShadowHost(d.TreeScopeRoot(index)) {
                d.InvalidateNodeStyle(host);
            }
        });
        let watcher = self.frame.Read(|d| {
            d.PopupLifecycleState()
                .popovers
                .get(&node)
                .and_then(|data| data.close_watcher)
        });
        if let Some(watcher) = watcher {
            self.watchers.Register(&self.watcher_input, watcher);
        }
    }
    fn WarningReentrantPopover(&self) {
        eprintln!("rechrom-popup-warning\tbeforetoggle handler opened another popover");
    }
    fn AttributeType(&self, node: u64) -> PopoverValueType {
        self.frame.Read(|d| {
            let Some(node) = d.FindNodeById(node) else {
                return PopoverValueType::None;
            };
            match d
                .Node(node)
                .FindAttribute("popover")
                .map(|attr| attr.value.to_ascii_lowercase())
                .as_deref()
            {
                Some("" | "auto") => PopoverValueType::Auto,
                Some("hint") => PopoverValueType::Hint,
                Some(_) => PopoverValueType::Manual,
                None => PopoverValueType::None,
            }
        })
    }
    fn SetType(&self, node: u64, kind: PopoverValueType) {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .popovers
                .entry(node)
                .or_default()
                .popover_type = kind
        });
    }
    fn RemoveData(&self, node: u64) {
        self.frame.Write(|d| {
            if let Some(index) = d.FindNodeById(node) {
                d.SetPopoverInvoker(index, None);
            }
            d.PopupLifecycleStateMut().popovers.remove(&node);
        });
    }
    fn IsMenuList(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.Node(node).IsHTMLElement("menulist"))
        })
    }
    fn DatalistManagesPopover(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.SelectSourceFeatures().customizable_combobox
                && d.FindNodeById(node)
                    .is_some_and(|node| d.Node(node).IsHTMLElement("datalist"))
        })
    }
    /// HTMLElement::showPopover / hidePopover (html_element.cc).
    fn SetPopoverOpen(
        &self,
        node: u64,
        open: bool,
        source: Option<u64>,
    ) -> Result<(), PointerDomError> {
        let e = self;
        self::UpdatePopoverAttribute(e, node)?;
        if e.Kind(node) == PopoverValueType::None {
            return Err(PointerDomError::Lifecycle(
                "element is not a popover".into(),
            ));
        }
        if !e.frame.IsDocumentActive() || !e.frame.Connected(node) {
            return Err(PointerDomError::Lifecycle(
                "popover requires a connected active Document".into(),
            ));
        }
        if !e.Ready(node, open) {
            return Ok(());
        }
        if open {
            if e.HintNewBehavior()
                && e.frame.Read(|d| {
                    d.PopupLifecycleState().popover_showing
                        || d.PopupLifecycleState().popover_hiding_nesting_count != 0
                })
            {
                return Err(PointerDomError::Lifecycle(
                    "invalid nested showPopover operation".into(),
                ));
            }
            self::ShowPopoverInternal(e, node, source)
        } else {
            e.HideWithFocusRestore(node, source)
        }
    }

    fn HideWithFocusRestore(&self, node: u64, invoker: Option<u64>) -> Result<(), PointerDomError> {
        HidePopoverInternal(
            self,
            node,
            invoker,
            HidePopoverFocusBehavior::FocusPreviousElement,
            HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
        )?;
        Ok(())
    }
}
