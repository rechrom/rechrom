//! TypingCommand's live DOM/FrameSelection leaves for editing and composition.
//! Source: typing_command.cc:402-537; insert_text_command.cc:149-184,219-287;
//! insert_into_text_node_command.cc:35-55; delete_selection_command.cc.
use super::*;
use crate::core::editing::commands::{
    composite_edit_command::CompositeEditCommand,
    edit_command::PasswordEchoBehavior,
    text_insertion::ITextInsertionEngine,
    typing::{ITypingEngine, TypingText},
};
mod deletion;
mod structural;
pub(crate) use structural::FrameEditingLifecycle;
pub use structural::FragmentPreparationContext;
pub use structural::{MovingParagraphHost, StructuralCommand};
pub(super) use deletion::{Delete, DeleteRange};
pub(crate) use crate::core::editing::editing_owners::{
    ImeTypingSelection, NativeEditingStyle, NativeEditorState,
};

pub(crate) struct Host<'a, 'scope> {
    commands: &'a FrameEditingCommands<'scope>,
    root: u64,
}
impl Host<'_, '_> {
    fn Frame(&self) -> &PageFrameSelection {
        self.commands
            .selection
            .frame
            .as_deref()
            .expect("prepared IME FrameSelection")
    }
    fn Range(&self, selection: &ImeTypingSelection) -> Option<DOMStaticRange> {
        self.Frame().SelectionRange(selection.0)
    }
    pub(crate) fn TypingEngine(&self) -> Option<&dyn ITypingEngine> {
        self.commands.dispatcher.TypingEngine()
    }
}
impl Host<'_, '_> {
    pub(crate) fn LastEditCommandIs(&self, command: &Rc<CompositeEditCommand<ImeTypingSelection>>) -> bool {
        self.commands
            .selection
            .editor
            .ime_typing
            .editor
            .LastEditCommand()
            .as_ref()
            .is_some_and(|last| Rc::ptr_eq(last, command))
    }
    pub(crate) fn IsValid(&self, selection: &ImeTypingSelection) -> bool {
        let owner = self.commands.selection.document.borrow();
        let document = owner.GetDocument();
        [selection.0.anchor, selection.0.focus]
            .iter()
            .all(|position| {
                position
                    .node_id
                    .and_then(|id| document.FindNodeById(id))
                    .is_some_and(|index| document.IsConnectedToDocument(index))
            })
    }
    pub(crate) fn CompositeBirthSelection(&self) -> (ImeTypingSelection, ImeTypingSelection) {
        let selection = ImeTypingSelection(self.Frame().Current().expect("live IME selection"));
        (selection.clone(), selection)
    }
    pub(crate) fn EditingUseDomPositionApiEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled()
    }
    pub(crate) fn BeforeTextInserted<'t>(
        &self,
        text: &'t [u16],
        selection: &ImeTypingSelection,
    ) -> Option<std::borrow::Cow<'t, [u16]>> {
        // TypingCommand::InsertText dispatches BeforeTextInsertedEvent at the
        // root editable element. Its native default handler filters input and
        // textarea text before the command mutates the inner editor; this is
        // also the path used by execCommand("insertHTML") on an input.
        if !self.IsValid(selection) {
            return None;
        }
        if !crate::core::editing::editing_owners::IsTextControl(&self.commands.selection.document, self.root) {
            return Some(std::borrow::Cow::Borrowed(text));
        }
        let frame = self.commands.dispatcher;
        let control = crate::core::editing::control_insertion::ControlValue::Read(frame, self.root)?;
        control.Filter(frame, text, |kind| {
            let selected = self.commands.selection.Current()
                .and_then(|s| control.value.get(s.Start()..s.End()))
                .unwrap_or_default();
            Some(kind.Length(selected))
        })
    }
    pub(crate) fn DispatchTextInput(&self, text: &[u16]) -> bool {
        // typing_command.cc:100-113 dispatches IncrementalInsertion, whose
        // default remains with this TypingCommand instead of entering Editor.
        let focused = self.commands.selection.interaction.borrow().focused_element;
        focused
            .and_then(|focused| {
                self.commands
                    .dispatcher
                    .KeyboardTargets()
                    .LiveTarget(focused.AsNode())
            })
            .is_some_and(|target| {
                self.commands
                    .dispatcher
                    .DispatchIncrementalTextEvent(&target, text)
                    == NativeResult::kNotCanceled
            })
    }
    pub(crate) fn PrepareForInsertion(&self) {
        self.Frame().PrepareEditing();
    }
    pub(crate) fn InsertTextRun(
        &self,
        engine: &dyn ITextInsertionEngine,
        run: TypingText<'_>,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
        rebalance_all: bool,
    ) -> Option<ImeTypingSelection> {
        structural::InsertRun(self, engine, run, command, rebalance_all)
    }
    pub(crate) fn InsertParagraphSeparator(
        &self,
        selection: &ImeTypingSelection,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> Option<ImeTypingSelection> {
        structural::Paragraph(self, selection, command, false)
    }
    pub(crate) fn InsertLineBreak(
        &self,
        selection: &ImeTypingSelection,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> Option<ImeTypingSelection> {
        structural::Paragraph(self, selection, command, true)
    }
    pub(crate) fn InsertParagraphSeparatorInQuotedContent(
        &self,
        selection: &ImeTypingSelection,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> Option<ImeTypingSelection> {
        structural::QuotedParagraph(self, selection, command)
    }
    pub(crate) fn SelectionStartsInTableStructure(
        &self,
        selection: &ImeTypingSelection,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> bool {
        structural::SelectionStartsInTableStructure(self, selection, command)
    }
    pub(crate) fn SelectionStart(&self, selection: &ImeTypingSelection) -> Option<usize> {
        if crate::core::editing::editing_owners::IsTextControl(&self.commands.selection.document, self.root) {
            return self
                .commands
                .selection
                .Current()
                .map(|selection| selection.Start());
        }
        let frame = self.Frame();
        frame.SelectionView().WithEditingPositions(frame.DocumentOwner(), |ctx| {
            crate::core::editing::editing_position_context::CompositionSelectionOffsets(
                ctx, self.root, selection.0,
            ).map(|range| range.start as usize)
        })?
    }
    pub(crate) fn SelectInsertedRange(&self, start: usize, end: &ImeTypingSelection) -> ImeTypingSelection {
        use crate::core::editing::editing_position_context::{
            CompositionSelectionOffsets, RangeForOffsets,
        };
        let frame = self.Frame();
        let range = frame.SelectionView().WithEditingPositions(frame.DocumentOwner(), |ctx| {
            let offsets = CompositionSelectionOffsets(ctx, self.root, end.0)?;
            RangeForOffsets(ctx, self.root, PlainTextRange {
                start: start as i32,
                end: offsets.end,
            })
        });
        let Some(range) = range.flatten() else {
            return end.clone();
        };
        ImeTypingSelection(DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: EditingTextAffinity::Downstream,
        })
    }
    pub(crate) fn AppliedEditing(
        &self,
        selection: &ImeTypingSelection,
        command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
        input_type: InputType,
        text: Option<&[u16]>,
        composing: bool,
        _preserves_typing_style: bool,
    ) {
        // CompositeEditCommand::AppliedEditing dispatches editable-content
        // changed before the public input event. A text control serializes its
        // already-mutated resident inner editor without replacing its nodes.
        if crate::core::editing::editing_owners::IsTextControl(&self.commands.selection.document, self.root) {
            (self.commands.emit)(&DOMMutation {
                mutation_type: DOMMutationType::kSyncTextControlValueFromInnerEditor,
                target_node_id: self.root,
                ..Default::default()
            });
        }
        self.Frame().SetSelection(
            Some(selection.0),
            SetSelectionOptions {
                do_not_set_focus: true,
                ..Default::default()
            },
        );
        self.commands
            .selection
            .editor
            .ime_typing
            .editor
            .RegisterAppliedEditCommand(
                &|selection| self.commands.MarkUndoRoot(selection),
                command,
                input_type,
                foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled(),
            );
        self.commands
            .dispatcher
            .DispatchInputEvent(
                self.commands
                    .selection
                    .interaction
                    .borrow()
                    .focused_element
                    .map(dom::Element::Id)
                    .unwrap_or(self.root),
                text,
                input_type,
                composing,
                command.DataTransfer().cloned(),
            );
    }
}
pub(super) fn Insert(
    commands: &FrameEditingCommands<'_>,
    text: &[u16],
    select: bool,
    composition: TextCompositionType,
) {
    InsertWithInputType(commands, text, select, composition, InputType::kNone);
}

/// editor_command.cc's insertion commands enter the same retained typing
/// owner as IME; paragraph structure is produced by the translated leaves.
pub fn InsertNewline(
    commands: &FrameEditingCommands<'_>,
    line_break: bool,
) -> bool {
    let Some(root) = commands.selection.Root() else {
        return false;
    };
    let Some(selection) = commands.selection.frame.as_ref().and_then(|f| f.Current()) else {
        return false;
    };
    let host = Host { commands, root };
    let typing = &commands.selection.editor.ime_typing.typing;
    let inserted = if line_break {
        typing.InsertLineBreak(&host, &ImeTypingSelection(selection))
    } else {
        typing.InsertParagraphSeparator(&host, &ImeTypingSelection(selection))
    };
    if inserted
        && !commands
            .selection
            .editor
            .ime_typing
            .editor
            .PreventRevealSelection()
    {
        use crate::core::editing::frame_selection::{
            RevealExtentOption, SelectionAlignment,
        };
        host.Frame().RevealSelection(
            SelectionAlignment::EdgeIfNeeded,
            RevealExtentOption::kDoNotRevealExtent,
        );
    }
    inserted
}
pub(super) fn InsertQuotedNewline(commands: &FrameEditingCommands<'_>) -> bool {
    let Some(root) = commands.selection.Root() else {
        return false;
    };
    let Some(selection) = commands
        .selection
        .frame
        .as_ref()
        .and_then(|frame| frame.Current())
    else {
        return false;
    };
    let host = Host { commands, root };
    commands
        .selection
        .editor
        .ime_typing
        .typing
        .InsertParagraphSeparatorInQuotedContent(&host, &ImeTypingSelection(selection))
}

pub(super) fn ExecuteStyle(
    commands: &FrameEditingCommands<'_>,
    edit: crate::core::editing::commands::style_edit::StyleEdit,
    input_type: InputType,
) -> Result<bool, &'static str> {
    use crate::core::editing::commands::style_edit::StyleEditResult;
    let Some(root) = commands.selection.Root() else {
        return Ok(false);
    };
    let Some(selection) = commands
        .selection
        .frame
        .as_ref()
        .and_then(|frame| frame.Current())
    else {
        return Ok(false);
    };
    let selection = ImeTypingSelection(selection);
    let composite = CompositeEditCommand::new(selection.clone(), selection);
    let host = Host { commands, root };
    let outcome = structural::ExecuteStyle(&host, edit, &composite)
        .map_err(|_| "StyleCommands declaration or application")?;
    if outcome == StyleEditResult::Applied {
        let ending = composite.EndingSelection();
        host.AppliedEditing(&ending, &composite, input_type, None, false, false);
        commands
            .selection
            .editor
            .ime_typing
            .editor
            .ClearTypingStyle();
    }
    Ok(outcome != StyleEditResult::Rejected)
}

pub(super) fn InsertWithInputType(
    commands: &FrameEditingCommands<'_>,
    text: &[u16],
    select: bool,
    composition: TextCompositionType,
    input_type: InputType,
) {
    let Some(root) = commands.selection.Root() else {
        return;
    };
    // FrameSelection::GetSelectionInDOMTree projects an active text control's
    // cached UTF-16 offsets through its resident inner editor. Reading only
    // SelectionState::DOMSelection skipped every focused input/textarea,
    // because activating a control intentionally clears that document range.
    let Some(selection) = commands
        .selection
        .frame
        .as_ref()
        .and_then(|frame| frame.Current())
    else {
        return;
    };
    InsertAtSelection(
        commands,
        text,
        &ImeTypingSelection(selection),
        root,
        select,
        composition,
        input_type,
        PasswordEchoBehavior::kDoNotEcho,
    );
}
/// Editor and IME share the original TypingCommand owner. The Editor supplies
/// SelectionForCommand's exact endpoints and password echo policy unchanged.
pub fn InsertAtSelection(
    commands: &FrameEditingCommands<'_>,
    text: &[u16],
    selection: &ImeTypingSelection,
    root: u64,
    select: bool,
    composition: TextCompositionType,
    input_type: InputType,
    echo: PasswordEchoBehavior,
) -> bool {
    let host = Host { commands, root };
    let typing = &commands.selection.editor.ime_typing.typing;
    let inserted = typing.InsertText(
        &host,
        text,
        selection,
        select,
        composition,
        false,
        input_type,
        echo,
    );
    if inserted {
        if let Some(ending) = typing.EndingSelection() {
            // TypingCommand's selected inserted range is its final ending
            // selection, after the element-by-element insertion publications.
            if commands.selection.selections.DOMSelection() != Some(ending.0) {
                host.Frame().SetSelection(
                    Some(ending.0),
                    SetSelectionOptions {
                        do_not_set_focus: true,
                        ..Default::default()
                    },
                );
            }
            if let Some(range) = host.Range(&ending) {
                *commands.ending.borrow_mut() = Some((range.start, range.end));
            }
        }
    }
    inserted
}
pub fn ReplaceFragmentWithOptions(
    commands: &FrameEditingCommands<'_>,
    fragment: u64,
    options: crate::core::editing::commands::replace_selection_command::ReplaceSelectionOptions,
    input_type: InputType,
    transfer: Option<Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>>,
) -> crate::core::editing::commands::selection_replacement::ReplacementResult {
    let Some(root) = commands.selection.Root() else {
        return Ok(());
    };
    let Some(selection) = commands.selection.frame.as_ref().and_then(|f| f.Current()) else {
        return Ok(());
    };
    let selection = ImeTypingSelection(selection);
    let command =
        CompositeEditCommand::new_with_data_transfer(selection.clone(), selection, transfer);
    let host = Host { commands, root };
    commands.selection.editor.ime_typing.typing.CloseTyping();
    let data = structural::ApplyReplacement(&host, fragment, options, input_type, &command)?;
    let ending = command.EndingSelection();
    commands
        .selection
        .editor
        .ime_typing
        .editor
        .ClearTypingStyle();
    host.AppliedEditing(
        &ending, &command, input_type, Some(data.as_deref().unwrap_or_default()), false, false,
    );
    Ok(())
}
pub(super) fn DeleteSelectionWithInputType(
    commands: &FrameEditingCommands<'_>,
    smart: bool,
    input_type: InputType,
) -> Result<(), &'static str> {
    let Some(root) = commands.selection.Root() else {
        return Ok(());
    };
    let Some(selection) = commands
        .selection
        .frame
        .as_ref()
        .and_then(|frame| frame.Current())
    else {
        return Ok(());
    };
    let selection = ImeTypingSelection(selection);
    let command = CompositeEditCommand::new(selection.clone(), selection.clone());
    let host = Host { commands, root };
    commands.selection.editor.ime_typing.typing.CloseTyping();
    let ending = structural::Delete(&host, &selection, &command, smart)
        .ok_or("DeleteSelectionCommand deletion")?;
    host.AppliedEditing(&ending, &command, input_type, None, false, false);
    Ok(())
}
pub(super) fn ApplyParagraphEdit(
    commands: &FrameEditingCommands<'_>,
    edit: &dyn crate::core::editing::commands::paragraph_editing_context::ParagraphEdit,
    input_type: InputType,
) -> Result<
    bool,
    crate::core::editing::commands::paragraph_editing_context::EditingAborted,
> {
    use crate::core::editing::commands::paragraph_editing_context::{EditingAborted, UndoSelection};
    let Some(root) = commands.selection.Root() else {
        return Ok(false);
    };
    let Some(frame) = commands.selection.frame.as_ref() else {
        return Ok(false);
    };
    let Some(selection) = frame.Current() else {
        return Ok(false);
    };
    // composite_edit_command.cc:149-218. One top-level command owns the
    // undo step even when the child delegates to another operation.
    let starting = match edit.UndoSelection() {
        UndoSelection::Dom => selection,
        UndoSelection::Visible => {
            let Some(visible) = frame.CreateVisibleSelection(Some(selection)) else {
                return Ok(false);
            };
            visible
        }
    };
    let command =
        CompositeEditCommand::new(ImeTypingSelection(starting), ImeTypingSelection(selection));
    command.EnsureUndoStep();
    command.SetSelectionIsDirectional(frame.SelectionIsDirectional());
    let host = Host { commands, root };
    commands.selection.editor.ime_typing.typing.CloseTyping();
    structural::ApplyParagraphEdit(&host, edit, &command)?;
    if !edit.DidApply() {
        return Ok(false);
    }
    let ending = command.EndingSelection();
    if !host.IsValid(&ending) {
        return Err(EditingAborted);
    }
    let preserve = edit.PreservesTypingStyle();
    host.AppliedEditing(
        &ending, &command, input_type, edit.TextDataForInputEvent(), false, preserve,
    );
    if !preserve {
        commands.selection.editor.ime_typing.editor.ClearTypingStyle();
    }
    Ok(true)
}
pub(super) fn UpdateSelection(commands: &FrameEditingCommands<'_>) {
    let (Some(root), Some(selection)) = (
        commands.selection.Root(),
        commands.selection.selections.DOMSelection(),
    ) else {
        return;
    };
    commands
        .selection
        .editor
        .ime_typing
        .typing
        .UpdateSelectionIfDifferentFromCurrentSelection(
            &Host { commands, root },
            &ImeTypingSelection(selection),
            false,
        );
}
