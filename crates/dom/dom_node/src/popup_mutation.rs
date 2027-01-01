//! HTMLDialogElement and HTMLElement popover commits. The Document owns the
//! top layer, invalidation and open sets. Interaction dispatches events and
//! schedules tasks outside the write (html_element.cc and html_dialog_element.cc).
use dom_values::popup_types::{CloseWatcherOwner, PopoverVisibilityState, PopupTopLayerReason};
pub enum PopupMutation {
    DetailsParsing(bool),
    Modal {
        node: u64,
        modal: bool,
    },
    ScheduleRemoval {
        node: u64,
        reason: PopupTopLayerReason,
    },
    InvalidateStyles,
    AddToTopLayer(u64),
    SuppressFocusInterest(u64),
    EnsureMenuAncestors(u64),
    Hide(u64),
    Show {
        node: u64,
        invoker: Option<u64>,
        stack_hint: Option<bool>,
    },
    Remove(u64),
    FinalizeAutofocus,
    RemoveFromTopLayer(u64),
    InvalidateStyle(u64),
}
impl PopupMutation {
    pub fn Emit(self, owner: &std::cell::RefCell<crate::DOM>) {
        use crate::DocumentInteractionMutation::Popup;
        if let Err(Popup(local)) = crate::DOM::TryEmitInteraction(owner, Popup(self)) {
            local.Apply(&mut owner.borrow_mut());
        }
    }

    pub(crate) fn Apply(self, owner: &mut crate::DOM) {
        let d = owner.GetDocumentMut();
        match self {
            Self::DetailsParsing(value) => d.SetDetailsToggleDuringParsing(value),
            Self::AddToTopLayer(node) => {
                if let Some(node) = d.FindNodeById(node) {
                    d.AddToTopLayer(node);
                }
            }
            Self::InvalidateStyles => d.InvalidateAllStyles(),
            Self::ScheduleRemoval { node, reason } => {
                if let Some(node) = d.FindNodeById(node) {
                    d.ScheduleForTopLayerRemoval(node, reason);
                }
            }
            Self::Modal { node, modal } => {
                d.PopupLifecycleStateMut()
                    .dialogs
                    .entry(node)
                    .or_default()
                    .is_modal = modal;
                if let Some(index) = d.FindNodeById(node) {
                    d.InvalidateNodeStyle(index);
                }
            }
            Self::SuppressFocusInterest(invoker) => d.SuppressNextFocusInterest(invoker),
            Self::EnsureMenuAncestors(invoker) => {
                if let Some(node) = d.FindNodeById(invoker) {
                    d.EnsureMenuItemAncestorCache(node);
                }
            }
            Self::Remove(node) => {
                if let Some(index) = d.FindNodeById(node) {
                    d.SetPopoverInvoker(index, None);
                }
                d.PopupLifecycleStateMut().popovers.remove(&node);
            }
            Self::Show {
                node,
                invoker,
                stack_hint,
            } => {
                let Some(index) = d.FindNodeById(node) else {
                    return;
                };
                let watcher = stack_hint.map(|_| {
                    d.PopupLifecycleStateMut()
                        .CreateCloseWatcher(CloseWatcherOwner::Popover(node))
                });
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
            }
            Self::Hide(node) => {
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
            }
            Self::InvalidateStyle(node) => {
                if let Some(node) = d.FindNodeById(node) {
                    d.InvalidateNodeStyle(node);
                }
            }
            Self::RemoveFromTopLayer(node) => {
                if let Some(node) = d.FindNodeById(node) {
                    d.RemoveFromTopLayerImmediately(node);
                }
            }
            Self::FinalizeAutofocus => {
                if d.IsActive() {
                    d.FinalizeAutofocus();
                }
            }
        }
    }
}
