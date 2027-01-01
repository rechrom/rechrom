// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/undo_stack.cc:44-93,117-121
//! and undo_step.cc:46-136. Borrow the same frame and editor as typing.
use super::*;
pub use crate::core::editing::commands::undo_stack::HistoryDirection;
use crate::core::editing::{commands::undo_step::UndoStep, editing_owners::ImeTypingSelection};

impl FrameEditingCommands<'_> {
    pub(super) fn MarkUndoRoot(&self, selection: &ImeTypingSelection) {
        let owner = self.selection.document.borrow();
        let document = owner.GetDocument();
        if let Some(index) = selection
            .RootEditableElement(document)
            .and_then(|node| document.FindNodeById(node))
        {
            document.Node(index).SetHasUndoStack(true);
        }
    }
}

pub struct HistoryReplayContext<'a> {
    commands: FrameEditingCommands<'a>,
    pub direction: HistoryDirection,
}

/// Resolve the frame only after the command's cancelable beforeinput.
pub fn WithHistory<T>(
    dispatcher: &dyn EditingEventDispatch,
    direction: HistoryDirection,
    replay: impl FnOnce(&HistoryReplayContext<'_>) -> T,
) -> T {
    let _events = dispatcher.EditorCommandEventQueueScope();
    replay(&HistoryReplayContext {
        commands: EditorSelectionCommands(dispatcher),
        direction,
    })
}

impl HistoryReplayContext<'_> {
    pub fn WithStep(&self, replay: impl FnOnce(Rc<UndoStep<ImeTypingSelection>>)) {
        let owner = &self.commands.selection.editor.ime_typing;
        owner.typing.CloseTyping();
        owner.editor.GetUndoStack().WithStep(self.direction, replay);
    }

    pub fn RootEditableElement(&self, selection: &ImeTypingSelection) -> Option<u64> {
        selection.RootEditableElement(self.commands.selection.document.borrow().GetDocument())
    }

    pub fn UpdateStyleAndLayout(&self) {
        if let Some(frame) = &self.commands.selection.frame {
            frame.PrepareEditing();
        }
    }
    pub fn EventQueueScope(
        &self,
    ) -> interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'_>
    {
        self.commands.dispatcher.EditorCommandEventQueueScope()
    }
    pub fn DispatchEditableContentChangedEvents(
        &self,
        starting: Option<&u64>,
        ending: Option<&u64>,
    ) {
        for root in [
            starting.copied(),
            ending.copied().filter(|r| Some(*r) != starting.copied()),
        ]
        .into_iter()
        .flatten()
        {
            let control = {
                let owner = self.commands.selection.document.borrow();
                crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                    owner.GetDocument(),
                    Some(DOMSelection {
                        anchor: EditingPosition::new(root, 0),
                        focus: EditingPosition::new(root, 0),
                        affinity: EditingTextAffinity::Downstream,
                    }),
                )
            };
            if let Some(control) = control {
                (self.commands.emit)(&DOMMutation {
                    mutation_type: DOMMutationType::kSyncTextControlValueFromInnerEditor,
                    target_node_id: control,
                    ..Default::default()
                });
            }
        }
    }
    pub fn DispatchHistoryInput(&self, starting: Option<&u64>, ending: Option<&u64>) {
        let input_type = match self.direction {
            HistoryDirection::Undo => InputType::kHistoryUndo,
            HistoryDirection::Redo => InputType::kHistoryRedo,
        };
        for root in [
            starting.copied(),
            ending.copied().filter(|r| Some(*r) != starting.copied()),
        ]
        .into_iter()
        .flatten()
        {
            self.commands
                .dispatcher
                // undo_step.cc: history input events carry a null data String.
                .DispatchInputEvent(root, None, input_type, false, None);
        }
    }
    pub fn CorrectedSelectionAfterCommand(
        &self,
        selection: &ImeTypingSelection,
    ) -> ImeTypingSelection {
        // editing_commands_utilities.cc:781-793. An invalid original endpoint
        // produces a null selection; it must never be published as a reused ID.
        let empty = || {
            ImeTypingSelection(DOMSelection {
                anchor: EditingPosition::default(),
                focus: EditingPosition::default(),
                affinity: EditingTextAffinity::Downstream,
            })
        };
        let valid = {
            let owner = self.commands.selection.document.borrow();
            let document = owner.GetDocument();
            [selection.0.anchor, selection.0.focus]
                .iter()
                .all(|position| {
                    position.node_id.is_none_or(|node| {
                        document.FindNodeById(node).is_some_and(|node| {
                            document.IsConnectedToDocument(node)
                                && (position.anchor
                                    != layout::values::EditingPositionAnchorType::OffsetInAnchor
                                    || position.offset <= document.LastOffsetForEditing(node))
                        })
                    })
                })
        };
        if !valid {
            return empty();
        }
        if foundation::RuntimeEnabledFeatures::RemoveVisibleSelectionInDOMSelectionEnabled() {
            let Some(frame) = self.commands.selection.frame.as_ref() else {
                return empty();
            };
            frame.PrepareEditing();
            frame
                .CreateVisibleSelection(Some(selection.0))
                .map(ImeTypingSelection)
                .unwrap_or_else(empty)
        } else {
            selection.clone()
        }
    }
    pub fn ChangeSelectionAfterCommand(
        &self,
        selection: &ImeTypingSelection,
        options: SetSelectionOptions,
    ) {
        if let Some(frame) = &self.commands.selection.frame {
            frame.ChangeSelectionAfterCommand(selection.0, options);
        }
    }
    pub fn ClearLastEditCommand(&self) {
        self.commands
            .selection
            .editor
            .ime_typing
            .editor
            .SetLastEditCommand(None);
    }
    pub fn RegisterUndoStep(&self, step: Rc<UndoStep<ImeTypingSelection>>) {
        self.commands
            .selection
            .editor
            .ime_typing
            .editor
            .GetUndoStack()
            .RegisterUndoStep(&|selection| self.commands.MarkUndoRoot(selection), step);
    }
    pub fn RegisterRedoStep(&self, step: Rc<UndoStep<ImeTypingSelection>>) {
        self.commands
            .selection
            .editor
            .ime_typing
            .editor
            .GetUndoStack()
            .RegisterRedoStep(step);
    }
    pub fn RespondToChangedContentsForFrameSelection(&self) {
        if let Some(frame) = &self.commands.selection.frame {
            self.commands
                .selection
                .editor
                .ime_typing
                .editor
                .RespondToChangedContents(frame, frame.Current().as_ref());
        }
    }
}
