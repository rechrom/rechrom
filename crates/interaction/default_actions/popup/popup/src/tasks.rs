//! Dispatch and coalescing of deferred element events.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
use crate::DetailsOpenChange;
use crate::DialogEvent;
use crate::PopoverEvent;
use crate::PopupTask;
use crate::{InterestAction, MenuTriangleEvent};
use crate::{PointerDomError, PopupTurn};
use dom::dom_mutation::DOMMutation;
use dom::dom_mutation::DOMMutationType;

impl PopupTurn<'_> {
    /// The Document's posted popup tasks, run when the Page's task runner
    /// reaches them (each one task Blink posts; none is batched).
    pub(super) fn RunPopupTask(&self, task: PopupTask) -> Result<(), PointerDomError> {
        let e = self;
        match task {
            PopupTask::InterestGained { invoker, target } => {
                e.HandleInterest(InterestAction::GainTask { invoker, target })?
            }
            PopupTask::InterestLost { invoker, target } => {
                e.HandleInterest(InterestAction::LossTask { invoker, target })?
            }
            PopupTask::Toggle {
                node,
                old_open,
                new_open,
                source,
                dialog,
            } => {
                if dialog {
                    return e.HandleDialog(DialogEvent::Toggle {
                        node,
                        old_open,
                        new_open,
                        source,
                    });
                }
                e.HandlePopover(PopoverEvent::Toggle {
                    node,
                    old_open,
                    new_open,
                    source,
                })?;
            }
            PopupTask::DialogClose { node } => e.HandleDialog(DialogEvent::CloseEvent(node))?,
            PopupTask::DetailsToggle { node, by_parser } => {
                e.details.DispatchPending(e.frame, node, by_parser);
            }
            PopupTask::MenuTriangleExpire { triangle } => {
                e.HandleTriangle(MenuTriangleEvent::Expire(triangle))?
            }
        }
        Ok(())
    }
    pub(super) fn ApplyPopupMutation(
        &self,
        mutation: &DOMMutation,
    ) -> Result<bool, PointerDomError> {
        let e = self;
        match mutation.mutation_type {
            DOMMutationType::kSetPopoverOpen => {
                e.HandlePopover(PopoverEvent::SetOpen {
                    node: mutation.target_node_id,
                    open: mutation.bool_value,
                    source: (mutation.source_node_id != 0).then_some(mutation.source_node_id),
                })?;
                Ok(true)
            }
            DOMMutationType::kSetDialogModal => {
                let node = mutation.target_node_id;
                if !e.frame.Read(|d| {
                    d.FindNodeById(node)
                        .is_some_and(|node| d.Node(node).IsHTMLElement("dialog"))
                }) {
                    return Err(PointerDomError::Lifecycle(
                        "dialog method requires a dialog receiver".into(),
                    ));
                }
                e.HandleDialog(if mutation.bool_value {
                    DialogEvent::ShowModal(node)
                } else {
                    DialogEvent::Close {
                        node,
                        value: mutation.utf16_value.as_deref(),
                    }
                })?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
    /// The attribute-changed / inserted / removed steps of HTMLElement,
    /// HTMLDialogElement and HTMLDetailsElement for the changes DOM recorded
    /// at their commit points, in commit order.
    pub(super) fn DrainPopupLifecycle(&self) -> Result<(), PointerDomError> {
        let e = self;
        let queue = e.frame.Read(|d| d.AttributeLifecycle().clone());
        let mut changes = queue.TakePopupLifecycleChanges();
        while let Some(change) = changes.pop_front() {
            match change {
                dom::attribute_lifecycle::PopupLifecycleChange::Attribute(change) => {
                    let (dialog, details) = e.frame.Read(|d| {
                        d.FindNodeById(change.node).map_or((false, false), |node| {
                            let node = d.Node(node);
                            (node.IsHTMLElement("dialog"), node.IsHTMLElement("details"))
                        })
                    });
                    match change.name.as_str() {
                        "popover" => {
                            e.HandlePopover(PopoverEvent::AttributeChanged(change.node))?
                        }
                        "open" if details && change.namespace.is_empty() => {
                            e.details.OpenChanged(e.frame, DetailsOpenChange {
                                node: change.node,
                                was_open: change.old_value.is_some(),
                                open: change.new_value.is_some(),
                                by_parser: change.reason == dom::attribute_lifecycle::AttributeModificationReason::ByParser,
                            })?
                        }
                        "open" if dialog => e.HandleDialog(DialogEvent::OpenChanged {
                            node: change.node,
                            was_open: change.old_value.is_some(),
                            open: change.new_value.is_some(),
                        })?,
                        "closedby" if dialog => {
                            e.HandleDialog(DialogEvent::ClosedByChanged(change.node))?
                        }
                        "interestfor" => {
                            e.HandleInterest(InterestAction::AttributeChanged(change.node))?
                        }
                        _ => {}
                    }
                }
                dom::attribute_lifecycle::PopupLifecycleChange::DialogInserted(node, connected) => {
                    if connected {
                        e.HandleDialog(DialogEvent::Inserted(node))?;
                    }
                }
                dom::attribute_lifecycle::PopupLifecycleChange::Removed(node) => {
                    // HTMLElement/HTMLDialogElement::RemovedFrom suppress events
                    // and focus restoration; original rare-data identities survive.
                    if e.frame.PopoverOpen(node) {
                        e.HandlePopover(PopoverEvent::Removed(node))?;
                    }
                    if e.frame.Read(|d| {
                        d.FindNodeById(node)
                            .is_some_and(|node| d.Node(node).IsHTMLElement("dialog"))
                    }) {
                        e.HandleDialog(DialogEvent::Removed(node))?;
                    }
                    e.HandleInterest(InterestAction::Removed(node))?;
                }
            }
            // A source handler's nested setter completes new facts before this
            // outer continuation resumes with its older siblings.
            for nested in queue.TakePopupLifecycleChanges().into_iter().rev() {
                changes.push_front(nested);
            }
        }
        Ok(())
    }
}
