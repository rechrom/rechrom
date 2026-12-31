// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_dialog_element.cc:148-238,552-616,664-676,709-750.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

mod dismiss;
mod focus;
use close_watcher::{CloseWatcherInput, ICloseWatcherEngine};
use dom::dom_mutation::DOMMutation;
use dom::dom_mutation::DOMMutationType;
use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::dom::events::event_init::EventInit;
use interaction_event_dispatch::core::events::pointer_event::PointerEventRef;
use popup_context::{PointerDomError, PopupContext, PopupTask};

// Kept: HTMLDialogElement::showModal unwinds the current Document's
// popover stack before focus (html_dialog_element.cc:552-616).
pub trait IDialogHost {
    fn HidePopoversForDialog(&self, node: u64) -> Result<(), PointerDomError>;
}

/// Borrowed only for this dispatch, including any nested event listeners.
pub struct DialogInput<'a> {
    pub frame: &'a PopupContext<'a>,
    pub watchers: &'a dyn ICloseWatcherEngine<PointerDomError>,
    pub watcher_input: CloseWatcherInput<'a, PointerDomError>,
    pub host: &'a dyn IDialogHost,
}

/// Entry points into HTMLDialogElement, including callbacks that can
/// arrive after a script command has returned.
pub enum DialogEvent<'a> {
    ShowModal(u64),
    Close {
        node: u64,
        value: Option<&'a [u16]>,
    },
    OpenChanged {
        node: u64,
        was_open: bool,
        open: bool,
    },
    ClosedByChanged(u64),
    Inserted(u64),
    Removed(u64),
    WatcherClosed(u64),
    Toggle {
        node: u64,
        old_open: bool,
        new_open: bool,
        source: Option<u64>,
    },
    CloseEvent(u64),
    Pointer(&'a PointerEventRef, &'a EventTargetRef),
    Click {
        down: (u64, f64, f64),
        up: (u64, f64, f64),
    },
}

// Kept: Page-selected HTMLDialogElement behavior (html_dialog_element.cc).
pub trait IDialogEngine {
    fn Handle(
        &self,
        input: &DialogInput<'_>,
        event: DialogEvent<'_>,
    ) -> Result<(), PointerDomError>;
    /// HTMLDialogElement::CloseWatcherFiredCancel returns defaultPrevented.
    fn DispatchCancel(
        &self,
        input: &DialogInput<'_>,
        node: u64,
        cancelable: bool,
    ) -> Result<bool, PointerDomError>;
    fn FocusForPopover(&self, input: &DialogInput<'_>, node: u64);
}

pub struct DialogEngine;

impl IDialogEngine for DialogEngine {
    fn Handle(&self, e: &DialogInput<'_>, event: DialogEvent<'_>) -> Result<(), PointerDomError> {
        match event {
            DialogEvent::ShowModal(node) => ShowModal(e, node, None)?,
            DialogEvent::Close { node, value } => Close(e, node, value, None, false)?,
            DialogEvent::OpenChanged {
                node,
                was_open,
                open,
            } => e.OpenChanged(node, was_open, open)?,
            DialogEvent::ClosedByChanged(node) => e.SetCloseWatcherEnabledState(node),
            DialogEvent::Inserted(node) => e.EnsureOpenDialog(node),
            DialogEvent::Removed(node) => {
                e.SetModal(node, false);
                e.frame.RemoveImmediately(node);
                e.EraseOpenDialog(node);
                e.DestroyCloseWatcher(node);
            }
            DialogEvent::WatcherClosed(node) => e.WatcherClosed(node)?,
            DialogEvent::Toggle {
                node,
                old_open,
                new_open,
                source,
            } => {
                e.frame.Write(|d| {
                    if let Some(data) = d.PopupLifecycleStateMut().dialogs.get_mut(&node) {
                        data.pending_toggle_event_task = None;
                        data.pending_toggle_event = None;
                    }
                });
                e.frame
                    .Toggle(node, "toggle", old_open, new_open, source, false);
            }
            DialogEvent::CloseEvent(node) => {
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "close",
                        &EventInit::default(),
                        e.frame.clock,
                    );
                event.SetTrusted(true);
                e.frame.host.DispatchPopupEvent(node, EventRef::new(event));
            }
            DialogEvent::Pointer(event, target) => e.HandleDialogLightDismiss(event, target)?,
            DialogEvent::Click { down, up } => {
                dismiss::HandleDialogLightDismissForClick(e, down, up)?
            }
        }
        Ok(())
    }
    fn DispatchCancel(
        &self,
        e: &DialogInput<'_>,
        node: u64,
        cancelable: bool,
    ) -> Result<bool, PointerDomError> {
        let mut event =
            interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                "cancel",
                &EventInit {
                    cancelable,
                    ..Default::default()
                },
                e.frame.clock,
            );
        event.SetTrusted(true);
        let event = EventRef::new(event);
        e.frame.host.DispatchPopupEvent(node, event.clone());
        let prevented = event.borrow().BaseEvent().defaultPrevented();
        event.borrow_mut().BaseEventMut().SetDefaultHandled();
        Ok(prevented)
    }
    fn FocusForPopover(&self, e: &DialogInput<'_>, node: u64) {
        e.SetFocusForDialogNewBehavior(node);
    }
}

impl DialogInput<'_> {
    fn OpenChanged(&self, node: u64, was_open: bool, open: bool) -> Result<(), PointerDomError> {
        if self.frame.Read(|d| {
            d.PopupLifecycleState()
                .dialogs
                .get(&node)
                .is_some_and(|data| data.is_closing)
        }) {
            return Ok(());
        }
        if !open {
            if foundation::RuntimeEnabledFeatures::DialogCloseWhenOpenRemovedEnabled() {
                Close(self, node, None, None, true)?;
            } else {
                self.EraseOpenDialog(node);
                self.DestroyCloseWatcher(node);
            }
        } else if !was_open && self.frame.Connected(node) {
            self.EnsureOpenDialog(node);
        }
        Ok(())
    }
    fn WatcherClosed(&self, node: u64) -> Result<(), PointerDomError> {
        // Reentrant script can change the pending result during close().
        // Keep the DOMString snapshot while releasing the document borrow.
        let (value, source) = self.frame.Read(|d| {
            let data = d
                .PopupLifecycleState()
                .dialogs
                .get(&node)
                .expect("CloseWatcher dialog owner");
            (
                data.request_close_return_value.clone(),
                data.request_close_source_element,
            )
        });
        Close(self, node, value.as_deref(), source, false)?;
        self.frame.Write(|d| {
            if let Some(dialog) = d.PopupLifecycleStateMut().dialogs.get_mut(&node) {
                dialog.request_close_source_element = None;
            }
        });
        Ok(())
    }
}

struct Closing<'a, 'p> {
    e: &'a DialogInput<'p>,
    node: u64,
}
impl Drop for Closing<'_, '_> {
    fn drop(&mut self) {
        self.e.EndClose(self.node);
    }
}

// Source: html_dialog_element.cc:148-224.
fn Close(
    e: &DialogInput<'_>,
    node: u64,
    value: Option<&[u16]>,
    source: Option<u64>,
    open_being_removed: bool,
) -> Result<(), PointerDomError> {
    if !e.BeginClose(node) {
        return Ok(());
    }
    let was_modal;
    {
        let _closing = Closing { e, node };
        if !e.DialogIsOpen(node) && !open_being_removed {
            return Ok(());
        }
        e.ToggleEvents(node, false, source, false)?;
        if !e.DialogIsOpen(node) && !open_being_removed {
            return Ok(());
        }
        e.RemoveOpenAttribute(node);
        was_modal = e.DialogIsModal(node);
        e.SetModal(node, false);
        if e.frame.Connected(node) {
            e.EraseOpenDialog(node);
        }
        if was_modal {
            e.ScheduleDialogForTopLayerRemoval(node);
        }
        e.InertSubtreesChanged();
        e.SetReturnValue(node, value);
        e.ScheduleCloseEvent(node)?;
        e.DestroyCloseWatcher(node);
    }
    if !open_being_removed {
        if let Some(previous) = e.TakePreviousFocus(node) {
            if was_modal || e.ContainsFocused(node) {
                e.FocusWithPreventScroll(previous);
            }
        }
    }
    Ok(())
}

// Source: html_dialog_element.cc:225-238. The CloseWatcher owner supplies
// the cancel/close event lifetime; dialog never dispatches a parallel loop.
fn RequestCloseInternal(
    e: &DialogInput<'_>,
    node: u64,
    value: Option<&[u16]>,
    source: Option<u64>,
) -> Result<(), PointerDomError> {
    if !e.DialogIsOpen(node) || !e.frame.IsDocumentActive() {
        return Ok(());
    }
    e.SetRequestClose(node, value, source);
    e.CloseWatcherRequestCloseAlways(node)?;
    e.SetCloseWatcherEnabledState(node);
    Ok(())
}

// Source: html_dialog_element.cc:552-616.
fn ShowModal(e: &DialogInput<'_>, node: u64, source: Option<u64>) -> Result<(), PointerDomError> {
    if e.DialogIsOpen(node) {
        if !e.DialogIsModal(node) {
            return Err(e.InvalidState("dialog is already open as a non-modal dialog"));
        }
        return Ok(());
    }
    if !e.frame.Connected(node) {
        return Err(e.InvalidState("dialog is not in a Document"));
    }
    if e.frame.PopoverOpen(node) {
        return Err(e.InvalidState("dialog is already open as a Popover"));
    }
    if !e.frame.IsDocumentActive() {
        return Err(e.InvalidState("dialog Document is not fully active"));
    }
    if !e.ToggleEvents(node, true, source, true)? {
        return Ok(());
    }
    e.AddToTopLayer(node);
    e.SetModal(node, true);
    e.AddOpenAttribute(node);
    e.InertSubtreesChanged();
    e.SetCloseWatcherEnabledState(node);
    e.host.HidePopoversForDialog(node)?;
    e.SetFocusForDialog(node);
    Ok(())
}

impl DialogInput<'_> {
    fn EnsureOpenDialog(&self, node: u64) {
        if !self.IsOpenAndActiveDialog(node) {
            return;
        }
        self.frame
            .Write(|d| {
                let s = d.PopupLifecycleStateMut();
                if !s.all_open_dialogs.contains(&node) {
                    s.all_open_dialogs.push(node);
                }
                let existing = s.dialogs.entry(node).or_default().close_watcher;
                if existing.is_none() {
                    let watcher = s.CreateCloseWatcher(CloseWatcherOwner::Dialog(node));
                    s.dialogs.get_mut(&node).unwrap().close_watcher = Some(watcher);
                    return Some(watcher);
                }
                None
            })
            .inspect(|&watcher| {
                self.watchers.Register(&self.watcher_input, watcher);
            });
        self.SetCloseWatcherEnabledState(node);
    }
    // Source html_dialog_element.cc:225-238 and close_watcher.cc:242-281.
    fn RequestDialogClose(&self, node: u64) -> Result<(), PointerDomError> {
        self::RequestCloseInternal(self, node, Some(&[]), None)
    }
    fn CloseWatcherRequestCloseAlways(&self, node: u64) -> Result<(), PointerDomError> {
        if !self.IsOpenAndActiveDialog(node) {
            return Ok(());
        }
        let watcher = self
            .frame
            .Read(|d| {
                d.PopupLifecycleState()
                    .dialogs
                    .get(&node)
                    .and_then(|data| data.close_watcher)
            })
            .ok_or_else(|| {
                PointerDomError::Lifecycle("open dialog requires its CloseWatcher owner".into())
            })?;
        self.watchers.RequestClose(&self.watcher_input, watcher)?;
        Ok(())
    }
    // HTMLDialogElement::IsOpen (FastHasAttribute(kOpenAttr)).
    fn DialogIsOpen(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.Node(node).FindAttribute("open").is_some())
        })
    }
    fn BeginClose(&self, node: u64) -> bool {
        self.frame.Write(|d| {
            let data = d.PopupLifecycleStateMut().dialogs.entry(node).or_default();
            if data.is_closing {
                return false;
            }
            data.is_closing = true;
            true
        })
    }
    fn EndClose(&self, node: u64) {
        self.frame.Write(|d| {
            if let Some(data) = d.PopupLifecycleStateMut().dialogs.get_mut(&node) {
                data.is_closing = false;
            }
        });
    }
    fn ToggleEvents(
        &self,
        node: u64,
        opening: bool,
        source: Option<u64>,
        modal: bool,
    ) -> Result<bool, PointerDomError> {
        if !self
            .frame
            .Toggle(node, "beforetoggle", !opening, opening, source, opening)
        {
            return Ok(false);
        }
        if opening
            && (self.DialogIsOpen(node)
                || (modal && (!self.frame.Connected(node) || self.frame.PopoverOpen(node))))
        {
            return Ok(false);
        }
        let services = self.frame.Services()?;
        let (old_open, pending) = self.frame.Write(|d| {
            let data = d.PopupLifecycleStateMut().dialogs.entry(node).or_default();
            let old = data
                .pending_toggle_event
                .map_or(!opening, |event| event.old_open);
            let pending = data.pending_toggle_event_task.take();
            data.pending_toggle_event = Some(PopupToggleEvent {
                old_open: old,
                new_open: opening,
                source,
                composed: source.is_some()
                    && foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled(),
            });
            (old, pending)
        });
        if let Some(task) = pending {
            services.CancelTask(task);
        }
        let task = services.PostTask(
            0.0,
            PopupTask::Toggle {
                node,
                old_open,
                new_open: opening,
                source,
                dialog: true,
            },
        );
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .entry(node)
                .or_default()
                .pending_toggle_event_task = Some(task)
        });
        Ok(true)
    }
    fn RemoveOpenAttribute(&self, node: u64) {
        (self.frame.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kRemoveAttribute,
            target_node_id: node,
            name: "open".into(),
            ..Default::default()
        });
    }
    fn SetModal(&self, node: u64, modal: bool) {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .entry(node)
                .or_default()
                .is_modal = modal;
            if let Some(index) = d.FindNodeById(node) {
                d.InvalidateNodeStyle(index);
            }
        });
    }
    fn EraseOpenDialog(&self, node: u64) {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .all_open_dialogs
                .retain(|&id| id != node)
        });
    }
    fn ScheduleDialogForTopLayerRemoval(&self, node: u64) {
        self.frame.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.ScheduleForTopLayerRemoval(node, PopupTopLayerReason::Dialog);
            }
        });
    }
    fn InertSubtreesChanged(&self) {
        self.frame.Write(|d| d.InvalidateAllStyles());
    }
    fn SetReturnValue(&self, node: u64, value: Option<&[u16]>) {
        if let Some(value) = value {
            self.frame.Write(|d| {
                d.PopupLifecycleStateMut()
                    .dialogs
                    .entry(node)
                    .or_default()
                    .return_value = value.to_vec()
            });
        }
    }
    // Source: html_dialog_element.cc:454-458 ScheduleCloseEvent: the close
    // event goes to Document::EnqueueAnimationFrameEvent and is dispatched
    // by the next animation frame (ScriptedAnimationController::
    // DispatchEvents), after the kDOMManipulation toggle task.
    fn ScheduleCloseEvent(&self, node: u64) -> Result<(), PointerDomError> {
        self.frame
            .Read(|d| d.EnqueueAnimationFrameEvent(node, "close"));
        Ok(())
    }
    fn DestroyCloseWatcher(&self, node: u64) {
        let watcher = self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .get_mut(&node)
                .and_then(|data| data.close_watcher.take())
        });
        if let Some(watcher) = watcher {
            self.watchers.Destroy(&self.watcher_input, watcher);
        }
    }
    fn AddToTopLayer(&self, node: u64) {
        self.frame.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.AddToTopLayer(node);
            }
        });
    }
    fn AddOpenAttribute(&self, node: u64) {
        (self.frame.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: node,
            name: "open".into(),
            ..Default::default()
        });
        self.EnsureOpenDialog(node);
    }
    fn SetCloseWatcherEnabledState(&self, node: u64) {
        let enabled = self.DialogClosedBy(node) != ClosedByState::None;
        let watcher = self.frame.Read(|d| {
            d.PopupLifecycleState()
                .dialogs
                .get(&node)
                .and_then(|data| data.close_watcher)
        });
        if let Some(watcher) = watcher {
            self.watchers
                .SetEnabled(&self.watcher_input, watcher, enabled);
        }
    }
    fn InvalidState(&self, message: &'static str) -> PointerDomError {
        PointerDomError::Lifecycle(message.into())
    }
    fn SetRequestClose(&self, node: u64, value: Option<&[u16]>, source: Option<u64>) {
        let watcher = self.frame.Write(|d| {
            let data = d.PopupLifecycleStateMut().dialogs.entry(node).or_default();
            data.request_close_return_value = value.map(|value| value.to_vec());
            data.request_close_source_element = source;
            data.close_watcher
        });
        if let Some(watcher) = watcher {
            self.watchers.SetEnabled(&self.watcher_input, watcher, true);
        }
    }
}
