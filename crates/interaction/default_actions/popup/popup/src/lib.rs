//! HTML popovers, dialogs, CloseWatcher and deferred element events.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! html_element.cc, html_dialog_element.cc, close_watcher.cc, element.cc.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

mod context;
mod listeners;
mod tasks;
pub use interest::{IInterestEngine, IInterestHost, InterestAction, InterestEngine, InterestInput};
pub use menu_triangle::{
    IMenuTriangleEngine, IMenuTriangleHost, MenuTriangleEngine, MenuTriangleEvent,
    MenuTriangleInput,
};
pub use popup_context::InterestChange;

pub use close_watcher::{
    CloseWatcherEngine, CloseWatcherInput, ICloseWatcherEngine, ICloseWatcherEvents,
    NativeCloseWatcher,
};
use context::PopupTurn;
pub use details_toggle::{DetailsOpenChange, DetailsToggleEngine, IDetailsToggleEngine};
pub use dialog::{DialogEngine, DialogEvent, DialogInput, IDialogEngine, IDialogHost};
use dom::dom_mutation::DOMMutation;
use dom_values::popup_types::CloseWatcherId;
use interaction_event_dispatch::core::{
    dom::events::node_event_targets::HostTargetId, events::pointer_event_factory::PointerTargetRef,
};
use interaction_event_dispatch::core::{
    dom::events::{event::EventTargetRef, event_target::EventTarget},
    events::{keyboard_event::KeyboardEventRef, pointer_event::PointerEventRef},
};
use interaction_input::{
    base::time::time::TimeTicks, public::common::input::web_mouse_event::WebMouseEvent,
};
pub use popover::{
    IPopoverEngine, IPopoverHost, PopoverEngine, PopoverEvent, PopoverInput, PopoverTriggerAction,
};
pub use popover_invoker::{IPopoverInvokerEngine, PopoverInvokerEngine, PopoverTarget};
pub use popup_context::{IPopupFrame, IPopupServices, PointerDomError, PopupContext, PopupTask};
use std::rc::Rc;

/// A synchronous input notification to the Document's popup and watcher
/// owners. The event and its target remain owned by the input turn.
pub enum PopupInput<'a> {
    FormControlActivated {
        invoker: u64,
        raw_target: Option<u64>,
    },
    ShowSelectPicker {
        picker: u64,
        select: u64,
    },
    HideSelectPicker {
        picker: u64,
        normal: bool,
    },
    Escape(&'a KeyboardEventRef),
    MouseMove(&'a WebMouseEvent),
    RecheckMenuTriangle,
    TrackAnchor(&'a PointerEventRef, &'a EventTargetRef),
    DismissPopover(&'a PointerEventRef, &'a EventTargetRef),
    DismissDialog(&'a PointerEventRef, &'a EventTargetRef),
    Interest(&'a EventTargetRef, &'a str),
    FocusInterest {
        node: u64,
        focused: bool,
    },
    PopoverClick(&'a EventTargetRef, &'a EventTargetRef),
    DialogClick(&'a PointerTargetRef, &'a PointerTargetRef),
}

/// One policy per Page. The caller owns the Document and the live event
/// across reentrant script calls. Only the scheduled task changes hands.
// Kept: injected HTML element, CloseWatcher and LocalFrame behavior.
pub trait IPopupEngine {
    fn HandleInput(
        &self,
        popup: &PopupContext<'_>,
        input: PopupInput<'_>,
    ) -> Result<(), PointerDomError>;
    fn ApplyMutation(
        &self,
        popup: &PopupContext<'_>,
        mutation: &DOMMutation,
    ) -> Result<bool, PointerDomError>;
    fn Drain(&self, popup: &PopupContext<'_>) -> Result<(), PointerDomError>;
    fn RunTask(&self, popup: &PopupContext<'_>, task: PopupTask) -> Result<(), PointerDomError>;
    fn RecordUserInteraction(&self, popup: &PopupContext<'_>, now: TimeTicks);
    fn CloseDialogForForm(&self, popup: &PopupContext<'_>, dialog: u64, result: &[u16]);
    fn CreateScriptCloseWatcher(
        &self,
        popup: &PopupContext<'_>,
        host_id: u64,
        target: Rc<EventTarget>,
        aborted: bool,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError>;
    fn InvokeScriptCloseWatcher(
        &self,
        popup: &PopupContext<'_>,
        watcher: CloseWatcherId,
        request: bool,
    ) -> Result<(), PointerDomError>;
    fn DestroyScriptCloseWatcher(&self, popup: &PopupContext<'_>, watcher: CloseWatcherId);
    fn SignalCloseWatchers(&self, popup: &PopupContext<'_>) -> Result<(), PointerDomError>;
}

pub struct PopupEngine {
    popovers: Box<dyn IPopoverEngine>,
    dialogs: Box<dyn IDialogEngine>,
    watchers: Box<dyn ICloseWatcherEngine<PointerDomError>>,
    interest: Box<dyn IInterestEngine>,
    triangle: Box<dyn IMenuTriangleEngine>,
    details: Box<dyn IDetailsToggleEngine>,
    invokers: Box<dyn IPopoverInvokerEngine>,
}

impl PopupEngine {
    pub fn new(
        watchers: Box<dyn ICloseWatcherEngine<PointerDomError>>,
        dialogs: Box<dyn IDialogEngine>,
        popovers: Box<dyn IPopoverEngine>,
        interest: Box<dyn IInterestEngine>,
        triangle: Box<dyn IMenuTriangleEngine>,
        details: Box<dyn IDetailsToggleEngine>,
        invokers: Box<dyn IPopoverInvokerEngine>,
    ) -> Self {
        Self {
            watchers,
            dialogs,
            popovers,
            interest,
            triangle,
            details,
            invokers,
        }
    }

    fn Turn<'a>(&'a self, frame: &'a PopupContext<'a>) -> PopupTurn<'a> {
        PopupTurn {
            frame,
            watchers: self.watchers.as_ref(),
            dialogs: self.dialogs.as_ref(),
            popovers: self.popovers.as_ref(),
            interest: self.interest.as_ref(),
            triangle: self.triangle.as_ref(),
            details: self.details.as_ref(),
        }
    }
}

impl Default for PopupEngine {
    fn default() -> Self {
        Self::new(
            Box::new(CloseWatcherEngine),
            Box::new(DialogEngine),
            Box::new(PopoverEngine),
            Box::new(InterestEngine),
            Box::new(MenuTriangleEngine),
            Box::new(DetailsToggleEngine),
            Box::new(PopoverInvokerEngine),
        )
    }
}

impl IPopupEngine for PopupEngine {
    fn HandleInput(
        &self,
        popup: &PopupContext<'_>,
        input: PopupInput<'_>,
    ) -> Result<(), PointerDomError> {
        let popup = &self.Turn(popup);
        match input {
            PopupInput::FormControlActivated {
                invoker,
                raw_target,
            } => {
                let Some(target) = self.invokers.Resolve(popup.frame, invoker, raw_target) else {
                    return Ok(());
                };
                popup.HandlePopover(PopoverEvent::Invoke {
                    node: target.node,
                    invoker,
                    action: target.action,
                })
            }
            PopupInput::ShowSelectPicker { picker, select } => {
                popup.HandlePopover(PopoverEvent::ShowSelectPicker {
                    node: picker,
                    select,
                })
            }
            PopupInput::HideSelectPicker { picker, normal } => {
                popup.HandlePopover(PopoverEvent::HideSelectPicker {
                    node: picker,
                    normal,
                })
            }
            PopupInput::Escape(event) => self.watchers.HandleEscape(&popup.WatcherInput(), event),
            // pointer_event_manager.cc and event_handler.cc:1093-1098
            // skip these notifications without AnchorElementInteractionTracker.
            PopupInput::MouseMove(_) | PopupInput::TrackAnchor(..) => Ok(()),
            PopupInput::RecheckMenuTriangle => popup.HandleTriangle(MenuTriangleEvent::Recheck),
            PopupInput::DismissPopover(event, target) => {
                popup.HandlePopover(PopoverEvent::Pointer(event, target))
            }
            PopupInput::DismissDialog(event, target) => {
                popup.HandleDialog(DialogEvent::Pointer(event, target))
            }
            PopupInput::FocusInterest { node, focused } => {
                popup.HandleInterest(InterestAction::Focus { node, focused })
            }
            PopupInput::PopoverClick(down, up) => match (HostTargetId(down), HostTargetId(up)) {
                (Some(down), Some(up)) => popup.HandlePopover(PopoverEvent::Click { down, up }),
                _ => Ok(()),
            },
            PopupInput::DialogClick(down, up) => {
                // Resolve weak targets before a layout update or script can reenter.
                let point = |target: &PointerTargetRef| {
                    let target = target.borrow();
                    let node = target.node.as_ref()?.upgrade()?;
                    Some((HostTargetId(&node)?, target.client_x, target.client_y))
                };
                match (point(down), point(up)) {
                    (Some(down), Some(up)) => popup.HandleDialog(DialogEvent::Click { down, up }),
                    _ => Ok(()),
                }
            }
            PopupInput::Interest(target, kind) => {
                popup.HandleInterest(InterestAction::Pointer(target, kind))
            }
        }
    }
    fn ApplyMutation(
        &self,
        popup: &PopupContext<'_>,
        mutation: &DOMMutation,
    ) -> Result<bool, PointerDomError> {
        self.Turn(popup).ApplyPopupMutation(mutation)
    }
    fn Drain(&self, popup: &PopupContext<'_>) -> Result<(), PointerDomError> {
        self.Turn(popup).DrainPopupLifecycle()
    }
    fn RunTask(&self, popup: &PopupContext<'_>, task: PopupTask) -> Result<(), PointerDomError> {
        self.Turn(popup).RunPopupTask(task)
    }
    fn RecordUserInteraction(&self, popup: &PopupContext<'_>, now: TimeTicks) {
        popup.history_activation.borrow_mut().Activate(now);
        self.watchers
            .SetHadUserInteraction(&self.Turn(popup).WatcherInput(), true);
    }
    fn CloseDialogForForm(&self, popup: &PopupContext<'_>, dialog: u64, result: &[u16]) {
        // method=dialog preserves the exact submitter DOMString and skips cancel.
        self.Turn(popup)
            .HandleDialog(DialogEvent::Close {
                node: dialog,
                value: Some(result),
            })
            .unwrap_or_else(|error| std::panic::panic_any(error))
    }
    fn CreateScriptCloseWatcher(
        &self,
        popup: &PopupContext<'_>,
        host_id: u64,
        target: Rc<EventTarget>,
        aborted: bool,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
        self.watchers
            .CreateScript(&self.Turn(popup).WatcherInput(), host_id, target, aborted)
            .ok_or_else(|| {
                PointerDomError::Lifecycle(
                    "CloseWatchers cannot be created in detached Windows".into(),
                )
            })
    }
    fn InvokeScriptCloseWatcher(
        &self,
        popup: &PopupContext<'_>,
        watcher: CloseWatcherId,
        request: bool,
    ) -> Result<(), PointerDomError> {
        let turn = self.Turn(popup);
        let input = turn.WatcherInput();
        if request {
            self.watchers.RequestClose(&input, watcher)?;
            Ok(())
        } else {
            self.watchers.Close(&input, watcher)
        }
    }
    fn DestroyScriptCloseWatcher(&self, popup: &PopupContext<'_>, watcher: CloseWatcherId) {
        self.watchers
            .Destroy(&self.Turn(popup).WatcherInput(), watcher)
    }
    fn SignalCloseWatchers(&self, popup: &PopupContext<'_>) -> Result<(), PointerDomError> {
        self.watchers.Signal(&self.Turn(popup).WatcherInput())
    }
}
