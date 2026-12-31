//! Document-owned watcher records and groups. No DOM borrow crosses a listener.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/closewatcher/close_watcher.cc:46-156.
use crate::{CloseWatcherInput, NativeCloseWatcher};
use dom_values::popup_types::CloseWatcherId;

#[derive(Clone, Copy)]
pub struct WatcherState {
    pub closed: bool,
    pub enabled: bool,
    pub dispatching_cancel: bool,
}

impl<E> CloseWatcherInput<'_, E> {
    fn Read<T>(&self, read: impl FnOnce(&dom::Document) -> T) -> T {
        let owner = self.document.borrow();
        read(owner.GetDocument())
    }
    pub(super) fn Write<T>(&self, write: impl FnOnce(&mut dom::Document) -> T) -> T {
        let mut owner = self.document.borrow_mut();
        write(owner.GetDocumentMut())
    }
    fn IsHistoryUserActivationActive(&self) -> bool {
        self.history_activation.borrow().IsActive()
    }
    pub(super) fn ReadGroups<T>(&self, read: impl FnOnce(&[Vec<CloseWatcherId>]) -> T) -> T {
        self.Read(|d| read(&d.PopupLifecycleState().close_watcher_stack.watcher_groups))
    }
    fn WriteGroups<T>(&self, write: impl FnOnce(&mut Vec<Vec<CloseWatcherId>>) -> T) -> T {
        self.Write(|d| {
            write(
                &mut d
                    .PopupLifecycleStateMut()
                    .close_watcher_stack
                    .watcher_groups,
            )
        })
    }
    pub(super) fn AllowedGroups(&self) -> usize {
        self.Read(|d| d.PopupLifecycleState().close_watcher_stack.allowed_groups)
    }
    pub(super) fn SetAllowedGroups(&self, count: usize) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watcher_stack
                .allowed_groups = count
        });
    }
    fn NextUserInteractionCreatesANewAllowedGroup(&self) -> bool {
        self.Read(|d| {
            d.PopupLifecycleState()
                .close_watcher_stack
                .next_user_interaction_creates_a_new_allowed_group
        })
    }
    fn SetNextUserInteractionCreatesANewAllowedGroup(&self, value: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watcher_stack
                .next_user_interaction_creates_a_new_allowed_group = value
        });
    }
    pub(super) fn CloseWatcherState(&self, watcher: CloseWatcherId) -> WatcherState {
        self.Read(|d| {
            let w = d
                .PopupLifecycleState()
                .close_watchers
                .get(&watcher)
                .expect("canonical CloseWatcher identity");
            WatcherState {
                closed: w.closed,
                enabled: w.enabled,
                dispatching_cancel: w.dispatching_cancel,
            }
        })
    }
    pub(super) fn SetDispatchingCancel(&self, watcher: CloseWatcherId, value: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .expect("canonical CloseWatcher identity")
                .dispatching_cancel = value
        });
    }
    pub(super) fn SetEnabledState(&self, watcher: CloseWatcherId, enabled: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .expect("canonical watcher")
                .enabled = enabled
        });
    }
    pub(super) fn BindCloseListener(&self) {
        self.Write(|d| {
            let stack = &mut d.PopupLifecycleStateMut().close_watcher_stack;
            stack.close_listener = Some(
                stack
                    .close_signal_host
                    .clone()
                    .expect("LocalFrame close-signal host is bound"),
            );
        });
    }
    fn ResetCloseListener(&self) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watcher_stack
                .close_listener = None
        });
    }
    pub(super) fn SetClosedAndClearAbortAlgorithm(&self, watcher: CloseWatcherId) {
        let owner = self.Write(|d| {
            let w = d
                .PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .expect("canonical CloseWatcher identity");
            w.closed = true;
            w.abort_algorithm = None;
            w.script_owner.clone()
        });
        if let Some(owner) = owner {
            let owner = owner
                .downcast::<NativeCloseWatcher>()
                .expect("CloseWatcher native owner");
            owner.abort_handle.borrow_mut().take();
            let notify = owner.did_destroy.borrow_mut().take();
            if let Some(notify) = notify {
                notify();
            }
        }
    }
    pub(super) fn HasWindow(&self) -> bool {
        self.targets.WindowDocument().IsAttached()
    }
    pub(super) fn IsDocumentActive(&self) -> bool {
        self.Read(|d| d.IsActive())
    }
    // Source: close_watcher.cc:46-55.
    pub(super) fn AnyEnabledWatchers(&self) -> bool {
        self.ReadGroups(|groups| {
            groups
                .iter()
                .flatten()
                .any(|&watcher| self.CloseWatcherState(watcher).enabled)
        })
    }
    // Source: close_watcher.cc:57-67. The embedding's typed close-signal
    // connection replaces Mojo transport; registration lifetime is identical.
    pub(super) fn MaybeCloseReceiver(&self) {
        if !self.AnyEnabledWatchers() {
            self.ResetCloseListener();
        }
    }
    // Source: close_watcher.cc:82-99 (group insertion).
    pub(super) fn Add(&self, watcher: CloseWatcherId) {
        if !self.AnyEnabledWatchers() && self.CloseWatcherState(watcher).enabled {
            self.BindCloseListener();
        }
        let allowed = self.AllowedGroups();
        self.WriteGroups(|groups| {
            if groups.len() < allowed {
                groups.push(vec![watcher]);
            } else {
                groups
                    .last_mut()
                    .expect("allowed_groups is at least one")
                    .push(watcher);
            }
        });
        self.SetNextUserInteractionCreatesANewAllowedGroup(true);
    }
    // Source: close_watcher.cc:101-116 (group removal).
    pub(super) fn Remove(&self, watcher: CloseWatcherId) {
        self.WriteGroups(|groups| {
            for index in 0..groups.len() {
                if let Some(position) = groups[index].iter().position(|&id| id == watcher) {
                    groups[index].remove(position);
                    if groups[index].is_empty() {
                        groups.remove(index);
                    }
                    break;
                }
            }
        });
        self.MaybeCloseReceiver();
    }
    // Source: close_watcher.cc:118-151.
    pub(super) fn SetHadUserInteraction(&self, had_user_interaction: bool) {
        if had_user_interaction {
            if self.NextUserInteractionCreatesANewAllowedGroup() {
                self.SetAllowedGroups(self.AllowedGroups() + 1);
            }
            self.SetNextUserInteractionCreatesANewAllowedGroup(false);
        } else {
            self.SetAllowedGroups(1);
            self.SetNextUserInteractionCreatesANewAllowedGroup(true);
        }
    }
    // Source: close_watcher.cc:153-156.
    pub(super) fn CancelEventCanBeCancelable(&self) -> bool {
        self.ReadGroups(|groups| groups.len()) < self.AllowedGroups()
            && self.IsHistoryUserActivationActive()
    }
}
