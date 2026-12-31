//! Blink CloseWatcher and the per-Window watcher stack.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/closewatcher/close_watcher.cc:28-295.
#![allow(non_snake_case)]

mod native;
mod stack;
use dom_values::popup_types::{CloseWatcherId, CloseWatcherOwner};
use interaction_event_dispatch::core::{
    dom::events::{event_target::EventTarget, node_event_targets::DomEventTargets},
    events::keyboard_event::KeyboardEventRef,
};
use interaction_input::public::common::frame::history_user_activation_state::HistoryUserActivationState;
pub use native::NativeCloseWatcher;
use std::{cell::RefCell, rc::Rc};

/// The caller dispatches on the actual dialog, popover or script target.
/// E preserves its error unchanged across synchronous listener reentry.
// Kept: CloseWatcher native listeners live in the parent popup engine.
pub trait ICloseWatcherEvents<E> {
    fn DispatchCancel(&self, watcher: CloseWatcherId, cancelable: bool) -> Result<bool, E>;
    fn DispatchClose(&self, watcher: CloseWatcherId) -> Result<(), E>;
    fn ConsumeHistoryUserActivation(&self);
}

pub struct CloseWatcherInput<'a, E> {
    pub document: &'a RefCell<dom::DOM>,
    pub targets: &'a DomEventTargets,
    pub history_activation: &'a RefCell<HistoryUserActivationState>,
    pub events: &'a dyn ICloseWatcherEvents<E>,
}

/// One installed engine operates on the calling Window's canonical stack.
/// Native controls publish the watcher ID alongside the owning element
/// before registration can invoke another component.
// Kept: script and native CloseWatcher behavior injected into PopupEngine.
pub trait ICloseWatcherEngine<E> {
    fn CreateScript(
        &self,
        input: &CloseWatcherInput<'_, E>,
        host_id: u64,
        target: Rc<EventTarget>,
        aborted: bool,
    ) -> Option<Rc<NativeCloseWatcher>>;
    fn Register(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId);
    fn SetEnabled(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId, enabled: bool);
    fn SetHadUserInteraction(&self, input: &CloseWatcherInput<'_, E>, active: bool);
    fn HandleEscape(
        &self,
        input: &CloseWatcherInput<'_, E>,
        event: &KeyboardEventRef,
    ) -> Result<(), E>;
    fn Signal(&self, input: &CloseWatcherInput<'_, E>) -> Result<(), E>;
    fn RequestClose(
        &self,
        input: &CloseWatcherInput<'_, E>,
        watcher: CloseWatcherId,
    ) -> Result<bool, E>;
    fn Close(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId) -> Result<(), E>;
    fn Destroy(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId);
}

pub struct CloseWatcherEngine;

impl<E> ICloseWatcherEngine<E> for CloseWatcherEngine {
    fn CreateScript(
        &self,
        input: &CloseWatcherInput<'_, E>,
        host_id: u64,
        target: Rc<EventTarget>,
        aborted: bool,
    ) -> Option<Rc<NativeCloseWatcher>> {
        if !input.HasWindow() || !input.IsDocumentActive() {
            return None;
        }
        let native = input.Write(|document| {
            let state = document.PopupLifecycleStateMut();
            let watcher = state.CreateCloseWatcher(CloseWatcherOwner::Script);
            let native = Rc::new(NativeCloseWatcher {
                watcher,
                host_id,
                target,
                abort_handle: RefCell::new(None),
                did_destroy: RefCell::new(None),
            });
            let record = state.close_watchers.get_mut(&watcher).unwrap();
            record.closed = aborted;
            record.script_owner = Some(native.clone());
            native
        });
        if !aborted {
            self.Register(input, native.watcher);
        }
        Some(native)
    }
    fn Register(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId) {
        input.Add(watcher)
    }
    fn SetHadUserInteraction(&self, input: &CloseWatcherInput<'_, E>, active: bool) {
        input.SetHadUserInteraction(active);
    }
    fn HandleEscape(
        &self,
        input: &CloseWatcherInput<'_, E>,
        event: &KeyboardEventRef,
    ) -> Result<(), E> {
        use interaction_event_dispatch::core::dom::events::event::EventInterface;
        // close_watcher.cc:158-163. Release the key before calling listeners.
        let signal = {
            let event = event.borrow();
            !event.BaseEvent().DefaultHandled()
                && event.BaseEvent().isTrusted()
                && event.keyCode() == 0x1b
        };
        if signal {
            self.Signal(input)?;
        }
        Ok(())
    }
    fn Signal(&self, input: &CloseWatcherInput<'_, E>) -> Result<(), E> {
        if !input.AnyEnabledWatchers() {
            return Ok(());
        }
        // close_watcher.cc:165-179. A listener can mutate the stack. Snapshot
        // just the IDs of the last group and consult live state for each ID.
        let group = input.ReadGroups(|groups| groups.last().unwrap().clone());
        let result = (|| {
            for watcher in group.into_iter().rev() {
                if !self.Request(input, watcher, false)? {
                    break;
                }
            }
            Ok(())
        })();
        if input.AllowedGroups() > 1 {
            input.SetAllowedGroups(input.AllowedGroups() - 1);
        }
        result
    }
    fn RequestClose(
        &self,
        input: &CloseWatcherInput<'_, E>,
        watcher: CloseWatcherId,
    ) -> Result<bool, E> {
        self.Request(input, watcher, true)
    }
    // Source: close_watcher.cc:69-80.
    fn SetEnabled(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId, enabled: bool) {
        if input.CloseWatcherState(watcher).enabled == enabled {
            return;
        }
        if enabled && !input.AnyEnabledWatchers() {
            input.BindCloseListener();
        }
        input.SetEnabledState(watcher, enabled);
        if !enabled {
            input.MaybeCloseReceiver();
        }
    }
    // Source: close_watcher.cc:273-284.
    fn Close(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId) -> Result<(), E> {
        let state = input.CloseWatcherState(watcher);
        if state.closed || !input.HasWindow() || !input.IsDocumentActive() || !state.enabled {
            return Ok(());
        }
        self.Destroy(input, watcher);
        input.events.DispatchClose(watcher)
    }
    // Source: close_watcher.cc:286-295.
    fn Destroy(&self, input: &CloseWatcherInput<'_, E>, watcher: CloseWatcherId) {
        if input.CloseWatcherState(watcher).closed {
            return;
        }
        if input.HasWindow() {
            input.Remove(watcher);
        }
        input.SetClosedAndClearAbortAlgorithm(watcher);
    }
}

struct DispatchingCancel<'a, 'p, E>(&'a CloseWatcherInput<'p, E>, CloseWatcherId);
impl<E> Drop for DispatchingCancel<'_, '_, E> {
    fn drop(&mut self) {
        self.0.SetDispatchingCancel(self.1, false);
    }
}
impl CloseWatcherEngine {
    // Source: close_watcher.cc:242-271.
    fn Request<E>(
        &self,
        input: &CloseWatcherInput<'_, E>,
        watcher: CloseWatcherId,
        always_cancelable: bool,
    ) -> Result<bool, E> {
        let state = input.CloseWatcherState(watcher);
        if state.closed || state.dispatching_cancel || !input.HasWindow() || !state.enabled {
            return Ok(true);
        }
        let cancelable = always_cancelable || input.CancelEventCanBeCancelable();
        let prevented = {
            input.SetDispatchingCancel(watcher, true);
            let _reset = DispatchingCancel(input, watcher);
            input.events.DispatchCancel(watcher, cancelable)?
        };
        if prevented {
            if input.HasWindow() {
                input.events.ConsumeHistoryUserActivation();
            }
            return Ok(false);
        }
        self.Close(input, watcher)?;
        Ok(true)
    }
}
