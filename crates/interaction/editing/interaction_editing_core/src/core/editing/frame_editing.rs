//! Live LocalFrame operations shared by Editor, TextEvent, drag and IME.
//! Blink editor.cc:114-201,491-559 and typing_command.cc:402-537.
//! A call owns a view of the current selection and borrows its dispatcher.
//! The document, undo stack and open TypingCommand stay on the frame.
use super::{
    commands::typing_command::TextCompositionType,
    editing_event_dispatch::EditingEventDispatch,
    editing_owners::{
        InteractionDOMMutationEmitter, InteractionDocument, PageEditingOwners, ReadNode, Selection,
        SelectionState,
    },
    local_frame_selection::PageFrameSelection,
    plain_text_range::PlainTextRange,
    set_selection_options::SetSelectionOptions,
};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType},
    DOMBoundaryPoint, DOMNodeType, DOMRangeHandle, DOMStaticRange, UserInteractionState,
};
use interaction_event_dispatch::core::{
    dom::events::event_dispatch_result::DispatchEventResult as NativeResult,
    events::input_event::InputType,
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};
use std::{cell::RefCell, rc::Rc};

pub mod history;
mod typing;
pub use typing::{InsertAtSelection, InsertNewline, ReplaceFragmentWithOptions};
pub(crate) use typing::Host as TypingHost;
pub(crate) use typing::FrameEditingLifecycle;
pub use typing::FragmentPreparationContext;
pub use typing::{MovingParagraphHost, StructuralCommand};

pub struct FrameEditingSelection {
    pub(super) document: InteractionDocument,
    pub(super) selections: Rc<SelectionState>,
    interaction: Rc<RefCell<UserInteractionState>>,
    pub(super) editor: Rc<PageEditingOwners>,
    pub(super) frame: Option<Rc<PageFrameSelection>>,
}
impl FrameEditingSelection {
    /// The caller selects the document for this turn. All selection, editor
    /// state comes from the same frame (input_method_controller.cc:694-717).
    pub(crate) fn ForFrame(
        dispatcher: &dyn EditingEventDispatch,
        document: InteractionDocument,
    ) -> Self {
        Self {
            document,
            selections: dispatcher.EditingSelectionState(),
            interaction: dispatcher.KeyboardState(),
            editor: dispatcher.EditingOwners(),
            frame: Some(dispatcher.FrameSelection().clone()),
        }
    }

    pub(super) fn Root(&self) -> Option<u64> {
        if let Some(root) = self.selections.ActiveControl() {
            return (self
                .interaction
                .borrow()
                .focused_element
                .map(dom::Element::Id)
                == Some(root))
            .then_some(root);
        }
        let frame = self.frame.as_ref()?;
        let control = {
            let owner = self.document.borrow();
            crate::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(
                owner.GetDocument(),
                frame.Current(),
            )
        };
        if let Some(control) = control {
            return (self
                .interaction
                .borrow()
                .focused_element
                .map(dom::Element::Id)
                == Some(control))
            .then_some(control);
        }
        frame.VisibleSelectionRootEditableElement()
    }
    pub fn Current(&self) -> Option<Selection> {
        let root = self.Root()?;
        if crate::core::editing::editing_owners::IsTextControl(&self.document, root) {
            return self
                .selections
                .Get(self.document.borrow().GetDocument(), root);
        }
        let selection = self.selections.DOMSelection()?;
        let (offsets, forward) = self.frame.as_ref()?.SelectionView()
            .WithEditingPositions(&self.document, |ctx| {
                ctx.SelectionOffsetsWithDirection(root, selection)
            })??;
        Some(Selection {
            anchor: if forward { offsets.start } else { offsets.end } as usize,
            focus: if forward { offsets.end } else { offsets.start } as usize,
        })
    }
    pub fn SetDOMRange(
        &self,
        range: DOMStaticRange,
        forward: bool,
        show_handle: bool,
    ) -> bool {
        let Some(frame) = &self.frame else {
            return false;
        };
        let start = EditingPosition::new(range.start.node_id, range.start.offset);
        let end = EditingPosition::new(range.end.node_id, range.end.offset);
        frame.SetSelection(
            Some(DOMSelection {
                anchor: if forward { start } else { end },
                focus: if forward { end } else { start },
                affinity: EditingTextAffinity::Downstream,
            }),
            SetSelectionOptions {
                should_show_handle: show_handle,
                do_not_set_focus: true,
                ..Default::default()
            },
        );
        true
    }

    pub fn Document(&self) -> &InteractionDocument {
        &self.document
    }
    pub fn Frame(&self) -> Option<&Rc<PageFrameSelection>> {
        self.frame.as_ref()
    }
    pub fn Selections(&self) -> &SelectionState {
        &self.selections
    }
    pub fn Editor(&self) -> &PageEditingOwners {
        &self.editor
    }
    pub fn IsRange(&self) -> bool {
        self.Current()
            .is_some_and(|selection| !selection.Collapsed())
    }
    pub fn CanEdit(&self) -> bool {
        self.Root().is_some_and(|root| {
            if crate::core::editing::editing_owners::IsTextControl(&self.document, root) {
                self.editor.CaretFor(&self.document, root).is_some()
            } else {
                self.selections
                    .DOMSelection()
                    .and_then(|selection| selection.anchor.node_id)
                    .is_some_and(|node| {
                        let owner = self.document.borrow();
                        dom_values::editable::IsEditable(
                            &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                            node,
                            Default::default(),
                        )
                    })
            }
        })
    }
    pub fn RootEditableNodeId(&self) -> Option<u64> {
        self.Root()
    }

}

pub struct FrameEditingCommands<'scope> {
    pub(super) dispatcher: &'scope dyn EditingEventDispatch,
    pub(super) selection: FrameEditingSelection,
    emit: InteractionDOMMutationEmitter,
    pub(super) ending: RefCell<Option<(DOMBoundaryPoint, DOMBoundaryPoint)>>,
}
impl FrameEditingCommands<'_> {
    /// The original frame owners and the last ending selection of this edit.
    /// A child borrows the same transaction across listener dispatch.
    pub fn Selection(&self) -> &FrameEditingSelection {
        &self.selection
    }
    pub fn Dispatch(&self) -> &dyn EditingEventDispatch {
        self.dispatcher
    }
    pub fn Ending(&self) -> Option<(DOMBoundaryPoint, DOMBoundaryPoint)> {
        *self.ending.borrow()
    }

    pub fn Insert(&self, text: &[u16], select: bool, composition: TextCompositionType) {
        self.InsertWithInputType(text, select, composition, InputType::kNone);
    }
    fn InsertWithInputType(
        &self,
        text: &[u16],
        select: bool,
        composition: TextCompositionType,
        input_type: InputType,
    ) {
        let Some(root) = self.selection.Root().filter(|_| self.selection.CanEdit()) else {
            return;
        };
        // Source: typing_command.cc:446-448. A caret plus empty insertion is
        // already complete; it must not publish a second input after deletion.
        if text.is_empty() && !self.selection.IsRange() {
            return;
        }
        if !crate::core::editing::editing_owners::IsTextControl(&self.selection.document, root) {
            if input_type == InputType::kNone {
                typing::Insert(self, text, select, composition);
            } else {
                typing::InsertWithInputType(self, text, select, composition, input_type);
            }
            return;
        }
        let old = self
            .selection
            .frame
            .as_ref()
            .and_then(|frame| frame.Current());
        let ending = self.InsertControlText(root, text, select, composition, input_type);
        *self.ending.borrow_mut() = ending;
        // SelectionEditor::DidFinishTextChange (selection_editor.cc:229-247):
        // the insertion moved the control's endpoints inside its inner editor
        // text, which schedules selectionchange at the text control.
        if let Some(frame) = self.selection.frame.as_ref() {
            frame.DidPublishTextControlSelection(old);
        }
    }

    /// Editor and IME share the input event and the control's UTF-16 edit.
    /// Each caller owns publication of its resulting selection.
    pub fn InsertControlText(
        &self,
        root: u64,
        text: &[u16],
        select: bool,
        composition: TextCompositionType,
        input_type: InputType,
    ) -> Option<(DOMBoundaryPoint, DOMBoundaryPoint)> {
        let composing = composition != TextCompositionType::kTextCompositionNone;
        let dispatcher = self.dispatcher;
        let dispatch = move |target: u64, data: &[u16]| {
            dispatcher.DispatchInputEvent(
                target,
                Some(data),
                if composing {
                    InputType::kInsertCompositionText
                } else if input_type != InputType::kNone {
                    input_type
                } else {
                    InputType::kInsertText
                },
                composing,
                None,
            );
        };
        self.selection.editor.InsertImeText(
            dispatcher,
            root,
            text,
            select,
            composition,
            &self.emit,
            &dispatch,
        )
    }

    pub fn RevealSelectionAfterEditingOperation(&self) {
        use super::frame_selection::{RevealExtentOption, SelectionAlignment};
        if !self.selection.editor.ime_typing.editor.PreventRevealSelection() {
            self.dispatcher.FrameSelection().RevealSelection(
                SelectionAlignment::EdgeIfNeeded,
                RevealExtentOption::kDoNotRevealExtent,
            );
        }
    }
    pub fn CloseTyping(&self) {
        self.selection.editor.ime_typing.typing.CloseTyping();
    }
    pub fn UpdateOpenTypingCommandSelection(&self) {
        typing::UpdateSelection(self);
    }
}

/// Editor::InsertTextWithoutSendingTextEvent (editor_command.cc:1085,1114).
/// Resolve the active frame only after the caller's cancelable event.
pub fn InsertTextWithoutSendingTextEvent(
    dispatcher: &dyn EditingEventDispatch,
    text: &[u16],
    select: bool,
    input_type: InputType,
) {
    FrameCommands(dispatcher).InsertWithInputType(
        text,
        select,
        TextCompositionType::kTextCompositionNone,
        input_type,
    );
}

/// The frame keeps the same TypingCommand and undo stack for commands,
/// IME and TextEvent defaults. Command policy belongs to their callers.
pub fn InsertEditorText(dispatcher: &dyn EditingEventDispatch, text: &[u16]) {
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::InsertWithInputType(
        &EditorSelectionCommands(dispatcher),
        text,
        false,
        TextCompositionType::kTextCompositionNone,
        InputType::kInsertText,
    );
}

pub fn InsertEditorNewline(dispatcher: &dyn EditingEventDispatch, line_break: bool) -> bool {
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::InsertNewline(&EditorSelectionCommands(dispatcher), line_break)
}

pub fn InsertQuotedNewline(dispatcher: &dyn EditingEventDispatch) -> bool {
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::InsertQuotedNewline(&EditorSelectionCommands(dispatcher))
}

pub fn EditorSelectionCommands<'scope>(
    dispatcher: &'scope dyn EditingEventDispatch,
) -> FrameEditingCommands<'scope> {
    SelectionCommands(dispatcher, dispatcher.KeyboardTargets().DocumentOwner())
}

fn SelectionCommands(
    dispatcher: &dyn EditingEventDispatch,
    document: InteractionDocument,
) -> FrameEditingCommands<'_> {
    FrameEditingCommands {
        dispatcher,
        selection: FrameEditingSelection::ForFrame(dispatcher, document),
        emit: dispatcher.EditorCommandMutationEmitter(),
        ending: RefCell::new(None),
    }
}
pub fn ReplaceEditorSelectionText(
    dispatcher: &dyn EditingEventDispatch,
    text: &[u16],
    input_type: InputType,
) -> Result<(), &'static str> {
    let fragment = dispatcher.CreatePasteTextFragment(text)?;
    let commands = EditorSelectionCommands(dispatcher);
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::ReplaceFragmentWithOptions(
        &commands,
        fragment.root,
        crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions {
            prevent_nesting: true,
            match_style: true,
            ..Default::default()
        },
        input_type,
        None,
    )
    .map_err(|_| "ReplaceSelectionCommand aborted")
}
pub fn DeleteEditorSelection(
    dispatcher: &dyn EditingEventDispatch,
) -> Result<(), crate::core::editing::commands::paragraph_editing_context::EditingAborted> {
    DeleteSelectionToKillRing(dispatcher, DeleteDirection::Backward)
}

/// PerformDelete and DeleteWithDirection share selection deletion. Never
/// extend a caret here, including one collapsed during beforeinput.
pub fn DeleteSelectionToKillRing(
    dispatcher: &dyn EditingEventDispatch,
    direction: DeleteDirection,
) -> Result<(), crate::core::editing::commands::paragraph_editing_context::EditingAborted> {
    let commands = EditorSelectionCommands(dispatcher);
    let Some(frame) = commands.selection.frame.as_ref() else {
        return Ok(());
    };
    if !commands.selection.CanEdit()
        || !frame
            .CreateVisibleSelection(frame.Current())
            .is_some_and(|s| s.anchor != s.focus)
    {
        return Ok(());
    }
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::DeleteRange(
        &commands,
        matches!(direction, DeleteDirection::Forward),
        true,
    )?;
    commands
        .selection
        .editor
        .ime_typing
        .editor
        .SetStartNewKillRingSequence(false);
    Ok(())
}

/// Apply a resolved style to the current selection with the frame's normal
/// editing transaction, undo stack and typing style (style_commands.cc:56-103).
impl dyn EditingEventDispatch + '_ {
    pub fn ApplyStyleEdit(
        &self,
        edit: crate::core::editing::commands::style_edit::StyleEdit,
        input_type: InputType,
    ) -> Result<bool, &'static str> {
        typing::ExecuteStyle(&EditorSelectionCommands(self), edit, input_type)
    }
}
pub fn FrameCommands(dispatcher: &dyn EditingEventDispatch) -> FrameEditingCommands<'_> {
    SelectionCommands(dispatcher, dispatcher.Document().clone())
}
/// insert_commands.cc:65-74. ExecuteInsertFragment returns the command's
/// Apply result. An aborted edit leaves the editor available to the caller.
pub fn ApplyCommandFragment(
    dispatcher: &dyn EditingEventDispatch,
    fragment: &crate::core::editing::serializers::selection_markup::RetainedFragment,
) -> bool {
    let _events = dispatcher.EditorCommandEventQueueScope();
    ReplaceSelectionWithFragment(
        dispatcher,
        fragment,
        crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions {
            prevent_nesting: true,
            ..Default::default()
        },
        InputType::kNone,
        None,
    )
    .unwrap_or(false)
}

/// The caller owns the input type and replacement options. Resolve the live
/// selection only after the caller has dispatched any cancelable events.
/// A stale fragment skips the edit. A failed replacement aborts it.
pub fn ReplaceSelectionWithFragment(
    dispatcher: &dyn EditingEventDispatch,
    fragment: &crate::core::editing::serializers::selection_markup::RetainedFragment,
    options: crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions,
    input_type: InputType,
    transfer: Option<Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>>,
) -> super::commands::selection_replacement::ReplacementResult<bool> {
    if !fragment.IsCurrent() || !Rc::ptr_eq(&fragment.document, dispatcher.Document()) {
        return Ok(false);
    }
    typing::ReplaceFragmentWithOptions(
        &FrameCommands(dispatcher),
        fragment.root,
        options,
        input_type,
        transfer,
    )?;
    Ok(true)
}
// ClipboardCommands::ExecuteCut and DragController share the deletion
// algorithm. Each caller supplies the input type for its own default action.
impl dyn EditingEventDispatch + '_ {
    pub fn DeleteSelectionWithInputType(
        &self,
        smart: bool,
        input_type: InputType,
    ) -> Result<(), &'static str> {
        typing::DeleteSelectionWithInputType(&FrameCommands(self), smart, input_type)
    }
}
pub fn ApplyParagraphEdit(
    dispatcher: &dyn EditingEventDispatch,
    edit: &dyn crate::core::editing::commands::paragraph_editing_context::ParagraphEdit,
    input_type: InputType,
) -> Result<bool, crate::core::editing::commands::paragraph_editing_context::EditingAborted> {
    let _events = dispatcher.EditorCommandEventQueueScope();
    typing::ApplyParagraphEdit(&FrameCommands(dispatcher), edit, input_type)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteDirection {
    Backward,
    Forward,
}

/// Enter the retained TypingCommand with the current selection, after
/// beforeinput (editor_command.cc:455-472,509-528,701-715).
pub fn DeleteKeyPressed(
    dispatcher: &dyn EditingEventDispatch,
    direction: DeleteDirection,
    granularity: crate::core::editing::text_granularity::TextGranularity,
    kill_ring: bool,
) -> Result<(), crate::core::editing::commands::paragraph_editing_context::EditingAborted> {
    let commands = FrameCommands(dispatcher);
    if commands.selection.CanEdit() {
        typing::Delete(&commands, granularity, direction, kill_ring)?;
    }
    Ok(())
}
