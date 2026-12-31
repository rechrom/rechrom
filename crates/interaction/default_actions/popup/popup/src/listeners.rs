//! Native dialog, popover and script listeners for CloseWatcher.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
use crate::DialogEvent;
use crate::ICloseWatcherEvents;
use crate::NativeCloseWatcher;
use crate::PopoverEvent;
use crate::{PointerDomError, PopupTurn};
use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::core::dom::events::event_init::EventInit;
use std::rc::Rc;

impl PopupTurn<'_> {
    fn ScriptWatcher(
        &self,
        watcher: CloseWatcherId,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
        self.frame
            .Read(|d| {
                d.PopupLifecycleState().close_watchers[&watcher]
                    .script_owner
                    .clone()
            })
            .and_then(|owner| owner.downcast().ok())
            .ok_or_else(|| {
                PointerDomError::Lifecycle("CloseWatcher native EventTarget owner is absent".into())
            })
    }
}

impl ICloseWatcherEvents<PointerDomError> for PopupTurn<'_> {
    fn ConsumeHistoryUserActivation(&self) {
        self.frame.host.ConsumeHistoryUserActivation();
    }
    // HTMLDialogElement::CloseWatcherFiredCancel and the native popover
    // listener. Only the dialog listener forwards cancel to its DOM element.
    fn DispatchCancel(
        &self,
        watcher: CloseWatcherId,
        cancelable: bool,
    ) -> Result<bool, PointerDomError> {
        let owner = self
            .frame
            .Read(|d| d.PopupLifecycleState().close_watchers[&watcher].owner);
        match owner {
            CloseWatcherOwner::Dialog(node) => {
                self.dialogs
                    .DispatchCancel(&self.DialogInput(), node, cancelable)
            }
            CloseWatcherOwner::Popover(_) => Ok(false),
            CloseWatcherOwner::Script => {
                let target = self.ScriptWatcher(watcher)?;
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "cancel",
                        &EventInit {
                            cancelable,
                            ..Default::default()
                        },
                        self.frame.clock,
                    );
                event.SetTrusted(true);
                let event = EventRef::new(event);
                self.frame
                    .host
                    .DispatchCloseWatcherEvent(&target, event.clone());
                let prevented = event.borrow().BaseEvent().defaultPrevented();
                Ok(prevented)
            }
        }
    }
    // Native close listeners reenter the existing lifecycle, sharing the same
    // watcher, top-layer, focus restoration, task and mutation owners.
    fn DispatchClose(&self, watcher: CloseWatcherId) -> Result<(), PointerDomError> {
        let owner = self
            .frame
            .Read(|d| d.PopupLifecycleState().close_watchers[&watcher].owner);
        match owner {
            CloseWatcherOwner::Dialog(node) => self.HandleDialog(DialogEvent::WatcherClosed(node)),
            CloseWatcherOwner::Popover(node) => {
                self.HandlePopover(PopoverEvent::WatcherClosed(node))
            }
            CloseWatcherOwner::Script => {
                let target = self.ScriptWatcher(watcher)?;
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "close",
                        &EventInit::default(),
                        self.frame.clock,
                    );
                event.SetTrusted(true);
                self.frame
                    .host
                    .DispatchCloseWatcherEvent(&target, EventRef::new(event));
                Ok(())
            }
        }
    }
}
