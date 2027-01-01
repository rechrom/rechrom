// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: typing_command.cc:153-174,199-246,329-350,402-537,662-834,
// 1266-1279; typing_command.h:50-60,152-154.
use super::{
    composite_edit_command::CompositeEditCommand, edit_command::PasswordEchoBehavior,
    undo_step::UndoStep,
};
use crate::core::editing::{editing_owners::ImeTypingSelection, frame_editing::TypingHost};
use interaction_event_dispatch::core::events::input_event::InputType;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCompositionType {
    kTextCompositionNone,
    kTextCompositionUpdate,
    kTextCompositionConfirm,
    kTextCompositionCancel,
}
pub const kSelectInsertedText: u32 = 1 << 0;
pub const kKillRing: u32 = 1 << 1;
pub const kSmartDelete: u32 = 1 << 2;
// TypingCommand's frame leaves are inherent methods of the shared typing Host
// (frame_editing/typing.rs), TypingCommand's only frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandType {
    InsertText,
    InsertParagraph,
    InsertLineBreak,
    InsertQuotedParagraph,
    DeleteKey,
    ForwardDeleteKey,
}
/// Each source command has independent open/composition/type state. The facade
/// retains only the last command pointer, matching Editor::LastEditCommand;
/// synchronous reentry cannot accidentally close or reopen a different command.
pub(super) struct TypingCommandState {
    pub(super) composite: Rc<CompositeEditCommand<ImeTypingSelection>>,
    pub(super) open: Cell<bool>,
    pub(super) composition: Cell<TextCompositionType>,
    pub(super) kind: Cell<CommandType>,
    pub(super) input_type: Cell<InputType>,
    incremental_text: RefCell<Option<Rc<[u16]>>>,
    pub(super) granularity: Cell<super::super::text_granularity::TextGranularity>,
    pub(super) smart_delete: Cell<bool>,
    pub(super) opened_by_backward_delete: Cell<bool>,
}
impl TypingCommandState {
    pub(super) fn new(
        composite: Rc<CompositeEditCommand<ImeTypingSelection>>,
        kind: CommandType,
    ) -> Rc<Self> {
        composite.SetCommandKind(super::composite_edit_command::CompositeCommandKind::Typing);
        Rc::new(Self {
            composite,
            open: Cell::new(true),
            composition: Cell::new(TextCompositionType::kTextCompositionNone),
            kind: Cell::new(kind),
            input_type: Cell::new(InputType::kNone),
            incremental_text: RefCell::new(None),
            granularity: Cell::new(super::super::text_granularity::TextGranularity::kCharacter),
            smart_delete: Cell::new(false),
            opened_by_backward_delete: Cell::new(false),
        })
    }
    pub(super) fn Composing(&self) -> bool {
        self.composition.get() != TextCompositionType::kTextCompositionNone
    }
    fn InputType(&self) -> InputType {
        if self.Composing() {
            InputType::kInsertCompositionText
        } else if self.input_type.get() != InputType::kNone {
            self.input_type.get()
        } else {
            match self.kind.get() {
                CommandType::InsertText => InputType::kInsertText,
                CommandType::InsertParagraph | CommandType::InsertQuotedParagraph => {
                    InputType::kInsertParagraph
                }
                CommandType::InsertLineBreak => InputType::kInsertLineBreak,
                CommandType::DeleteKey => {
                    DeletionInputTypeFromTextGranularity(false, self.granularity.get())
                }
                CommandType::ForwardDeleteKey => {
                    DeletionInputTypeFromTextGranularity(true, self.granularity.get())
                }
            }
        }
    }
}
pub struct TypingCommand {
    last: RefCell<Option<Rc<TypingCommandState>>>,
}
impl Default for TypingCommand {
    fn default() -> Self {
        Self {
            last: RefCell::new(None),
        }
    }
}
impl TypingCommand {
    pub fn CloseTyping(&self) {
        if let Some(command) = self.last.borrow().as_ref() {
            command.open.set(false);
        }
    }
    pub fn CloseTypingForLastCommand(&self, last: &Rc<CompositeEditCommand<ImeTypingSelection>>) {
        if let Some(command) = self
            .last
            .borrow()
            .as_ref()
            .filter(|command| Rc::ptr_eq(&command.composite, last))
        {
            command.open.set(false);
        }
    }
    pub fn EndingSelectionForLastCommand(
        &self,
        last: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    ) -> Option<ImeTypingSelection> {
        self.last
            .borrow()
            .as_ref()
            .filter(|command| Rc::ptr_eq(&command.composite, last))
            .map(|command| command.composite.EndingSelection())
    }
    pub fn EndingSelection(&self) -> Option<ImeTypingSelection> {
        self.last
            .borrow()
            .as_ref()
            .map(|command| command.composite.EndingSelection())
    }
    pub fn LastUndoStep(&self) -> Option<Rc<UndoStep<ImeTypingSelection>>> {
        self.last
            .borrow()
            .as_ref()
            .map(|command| command.composite.EnsureUndoStep())
    }
}
// typing_command.cc members over the frame: TypingCommand runs on the shared
// typing Host (the only TypingCommand frame).
impl TypingCommand {
    pub(super) fn LastOpen(&self, host: &TypingHost<'_, '_>) -> Option<Rc<TypingCommandState>> {
        self.last
            .borrow()
            .clone()
            .filter(|command| command.open.get() && host.LastEditCommandIs(&command.composite))
    }
    pub(crate) fn UpdateSelectionIfDifferentFromCurrentSelection(
        &self,
        host: &TypingHost<'_, '_>,
        selection: &ImeTypingSelection,
        update_dom: bool,
    ) {
        if let Some(command) = self.LastOpen(host) {
            if &command.composite.EndingSelection() != selection {
                command.composite.SetStartingSelection(selection.clone());
                command.composite.SetEndingSelection(selection.clone());
                if update_dom {
                    command.composite.SetStartingDomSelection(selection.clone());
                    command.composite.SetEndingDomSelection(selection.clone());
                }
            }
        }
    }
    pub(super) fn TypingAddedToOpenCommand(
        &self,
        host: &TypingHost<'_, '_>,
        command: &Rc<TypingCommandState>,
        ending: &ImeTypingSelection,
        kind: CommandType,
        data: Option<&[u16]>,
    ) {
        command.kind.set(kind);
        command.composite.SetEndingSelection(ending.clone());
        if host.EditingUseDomPositionApiEnabled() {
            command.composite.SetEndingDomSelection(ending.clone());
        }
        // Release the borrow before an input handler can reenter the command.
        let full_text = command.incremental_text.borrow().clone();
        let data = full_text.as_deref().or(data);
        host.AppliedEditing(
            ending,
            &command.composite,
            command.InputType(),
            data,
            command.Composing(),
            !matches!(
                kind,
                CommandType::InsertText | CommandType::InsertQuotedParagraph
            ),
        );
        // Source AppliedEditing installs the command after selection/focus effects.
        *self.last.borrow_mut() = Some(command.clone());
    }
    pub(crate) fn InsertText(
        &self,
        host: &TypingHost<'_, '_>,
        text: &[u16],
        selection: &ImeTypingSelection,
        select: bool,
        composition: TextCompositionType,
        incremental: bool,
        input_type: InputType,
        echo: PasswordEchoBehavior,
    ) -> bool {
        if !host.IsValid(selection) {
            return false;
        }
        let Some(engine) = host.TypingEngine() else {
            return false;
        };
        let text = if composition != TextCompositionType::kTextCompositionUpdate {
            let Some(text) = host.BeforeTextInserted(text, selection) else {
                return false;
            };
            if !host.IsValid(selection) {
                return false;
            }
            text
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        if composition == TextCompositionType::kTextCompositionConfirm
            && (!host.DispatchTextInput(&text) || !host.IsValid(selection))
        {
            return false;
        }
        if selection.IsCaret() && text.is_empty() {
            return true;
        }
        host.PrepareForInsertion();
        if !host.IsValid(selection) {
            return false;
        }
        let Some(selection_start) = host.SelectionStart(selection) else {
            return false;
        };
        let update_dom = host.EditingUseDomPositionApiEnabled();
        self.UpdateSelectionIfDifferentFromCurrentSelection(host, selection, update_dom);
        let command = self.LastOpen(host).unwrap_or_else(|| {
            let (visible, raw) = host.CompositeBirthSelection();
            let changed = &raw != selection;
            let composite = CompositeEditCommand::new(visible, raw);
            if changed {
                composite.SetStartingSelection(selection.clone());
                composite.SetEndingSelection(selection.clone());
                if update_dom {
                    composite.SetStartingDomSelection(selection.clone());
                    composite.SetEndingDomSelection(selection.clone());
                }
            }
            TypingCommandState::new(composite, CommandType::InsertText)
        });
        command.composition.set(composition);
        command.input_type.set(input_type);
        let text = NormalizeTextForInsertionBorrowed(&text);
        *command.incremental_text.borrow_mut() = incremental.then(|| Rc::from(text.as_ref()));
        let context = TypingContext {
            typing: self,
            host,
            command: &command,
        };
        let input = TypingText {
            text: &text,
            selection,
            incremental,
            echo,
        };
        let Some(ending) = engine.InsertText(&context, input) else {
            return false;
        };
        if select && !text.is_empty() {
            let selected = host.SelectInsertedRange(selection_start, &ending);
            command.composite.SetEndingSelection(selected.clone());
            if update_dom {
                command.composite.SetEndingDomSelection(selected);
            }
        }
        true
    }
    pub(crate) fn InsertLineBreak(
        &self,
        host: &TypingHost<'_, '_>,
        selection: &ImeTypingSelection,
    ) -> bool {
        self.InsertNewline(host, selection, TypingBreak::Line)
    }
    pub(crate) fn InsertParagraphSeparator(
        &self,
        host: &TypingHost<'_, '_>,
        selection: &ImeTypingSelection,
    ) -> bool {
        self.InsertNewline(host, selection, TypingBreak::Paragraph)
    }
    pub(crate) fn InsertParagraphSeparatorInQuotedContent(
        &self,
        host: &TypingHost<'_, '_>,
        selection: &ImeTypingSelection,
    ) -> bool {
        self.InsertNewline(host, selection, TypingBreak::QuotedParagraph)
    }
    fn InsertNewline(
        &self,
        host: &TypingHost<'_, '_>,
        selection: &ImeTypingSelection,
        kind: TypingBreak,
    ) -> bool {
        let Some(engine) = host.TypingEngine() else {
            return false;
        };
        if !host.IsValid(selection) {
            return false;
        }
        host.PrepareForInsertion();
        let command = self.LastOpen(host).unwrap_or_else(|| {
            let (visible, raw) = host.CompositeBirthSelection();
            TypingCommandState::new(CompositeEditCommand::new(visible, raw), kind.Command())
        });
        command.input_type.set(InputType::kNone);
        engine.InsertBreak(
            &TypingContext {
                typing: self,
                host,
                command: &command,
            },
            kind,
        )
    }
}
/// Normalize line endings for TypingCommand::InsertText.
/// Unchanged text
/// preserves its canonical owner; UTF-16 units are never decoded/re-encoded.
// Source: typing_command.cc:199-204; platform/wtf/text/line_ending.cc:174-188.
pub fn NormalizeTextForInsertionBorrowed(text: &[u16]) -> std::borrow::Cow<'_, [u16]> {
    crate::platform::wtf::text::line_ending::NormalizeLineEndingsToLf(text)
}

// Source typing_command.cc:246-320,617-650. The open typing command owns
// coalescing, scroll suppression and undo. The installed child edits its range.
use super::{
    editing_commands_utilities::DeletionInputTypeFromTextGranularity,
    paragraph_editing_context::EditResult,
    typing::{ITypingEngine, TypingBreak, TypingContext, TypingText},
    typing_deletion::{DeleteDirection, TypingDeletionContext},
};
use crate::core::editing::{frame_selection::SelectionValue, text_granularity::TextGranularity};

impl TypingCommand {
    /// Static DeleteKeyPressed/ForwardDeleteKeyPressed entry points retain the
    /// source asymmetry: backward character deletion only coalesces DeleteKey;
    /// forward character deletion can reuse any still-open TypingCommand.
    pub(crate) fn DeleteKeyPressed(
        &self,
        host: &TypingHost<'_, '_>,
        engine: &dyn ITypingEngine,
        current: &ImeTypingSelection,
        options: u32,
        granularity: TextGranularity,
        direction: DeleteDirection,
    ) -> EditResult {
        let forward = direction == DeleteDirection::Forward;
        let reusable = if granularity == TextGranularity::kCharacter {
            self.LastOpen(host)
                .filter(|command| forward || command.kind.get() == CommandType::DeleteKey)
        } else {
            None
        };
        let created_command = reusable.is_none();
        if !created_command {
            self.UpdateSelectionIfDifferentFromCurrentSelection(
                host,
                current,
                host.EditingUseDomPositionApiEnabled(),
            );
        }
        let command = reusable.unwrap_or_else(|| {
            let (visible, raw) = host.CompositeBirthSelection();
            let composite = CompositeEditCommand::new(visible, raw);
            composite.SetSelectionIsDirectional(host.IsSelectionDirectional());
            TypingCommandState::new(
                composite,
                if forward {
                    CommandType::ForwardDeleteKey
                } else {
                    CommandType::DeleteKey
                },
            )
        });
        command.input_type.set(InputType::kNone);
        if created_command {
            command.smart_delete.set(options & kSmartDelete != 0);
            command.granularity.set(granularity);
            if !forward {
                command.opened_by_backward_delete.set(true);
            }
        }
        let ending = command.composite.EndingSelection();
        if created_command && (SelectionValue::IsNone(&ending) || !host.IsValid(&ending)) {
            return Ok(());
        }
        let anchor = host.SelectionAnchorContainer(&ending);
        let _suppression = if created_command {
            Some(host.SuppressScrollAnchoring(anchor.as_ref()))
        } else {
            None
        };
        engine.Delete(&TypingDeletionContext {
            typing: self,
            host,
            command: &command,
            direction,
            granularity,
            kill_ring: options & kKillRing != 0,
        })
    }
}
