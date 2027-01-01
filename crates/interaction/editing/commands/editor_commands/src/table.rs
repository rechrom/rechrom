//! EditorCommand's internal dispatch table (editor_command.cc:1462-1985).
//! Only the default editor owns these choices. Children receive the original
//! command ID, including aliases whose query and execution rules differ.
use super::{ClipboardCommand, EditingCommandType as C};
use interaction_editing_core::core::editing::commands::command::{
    FrameHostCommand, NUMBER_OF_COMMAND_TYPES,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Clipboard(ClipboardCommand),
    DefaultParagraphSeparator,
    Delete,
    Format,
    Fragment,
    History,
    Host(FrameHostCommand),
    List,
    Move,
    OverWrite,
    Selection,
    Style,
    Typing,
    Yank,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Support {
    Binding,
    Dom,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Enable {
    Always,
    Clipboard,
    Delete,
    EditableCaret,
    EditableText,
    EditableTextOrCaretBrowsing,
    History,
    RemoveFormat,
    RichRange,
    RichText,
    SelectAll,
    Unselect,
    VisibleSelection,
    VisibleSelectionAndMark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    None,
    List,
    Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Value {
    DefaultParagraphSeparator,
    Empty,
    FormatBlock,
    StateOrNull,
    Style,
}

pub(super) struct Descriptor {
    pub action: Action,
    pub support: Support,
    pub enable: Enable,
    pub state: State,
    pub value: Value,
}

pub(super) fn Lookup(command: C) -> Option<&'static Descriptor> {
    let index = (command as usize).checked_sub(1)?;
    let entry = &COMMANDS[index].1;
    if !style::editing_style::ENABLED
        && (entry.action == Action::Style
            || matches!(command, C::CreateLink | C::Unlink | C::RemoveFormat))
    {
        return None;
    }
    Some(entry)
}

const fn entry(
    command: C,
    action: Action,
    support: Support,
    enable: Enable,
    state: State,
    value: Value,
) -> (C, Descriptor) {
    (
        command,
        Descriptor {
            action,
            support,
            enable,
            state,
            value,
        },
    )
}

// Preserve Blink histogram order, independent of alphabetical name lookup.
// Clipboard admission and the disabled-command exception use the same access
// policy (editor_command.cc:2096-2103). The parent resolves it per call.
#[rustfmt::skip]
const COMMANDS: [(C, Descriptor); NUMBER_OF_COMMAND_TYPES - 1] = [
    entry(C::AlignJustified, Action::Style, Support::Binding, Enable::RichText, State::None, Value::Style),
    entry(C::AlignLeft, Action::Style, Support::Binding, Enable::RichText, State::None, Value::Style),
    entry(C::AlignRight, Action::Style, Support::Binding, Enable::RichText, State::None, Value::Style),
    entry(C::BackColor, Action::Style, Support::Dom, Enable::RichText, State::None, Value::Style),
    entry(C::BackwardDelete, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::Bold, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::Copy, Action::Clipboard(ClipboardCommand::Copy), Support::Dom, Enable::Clipboard, State::None, Value::StateOrNull),
    entry(C::CreateLink, Action::Format, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::Cut, Action::Clipboard(ClipboardCommand::Cut), Support::Dom, Enable::Clipboard, State::None, Value::StateOrNull),
    entry(C::DefaultParagraphSeparator, Action::DefaultParagraphSeparator, Support::Dom, Enable::Always, State::None, Value::DefaultParagraphSeparator),
    entry(C::Delete, Action::Delete, Support::Dom, Enable::Delete, State::None, Value::StateOrNull),
    entry(C::DeleteBackward, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteBackwardByDecomposingPreviousCharacter, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteForward, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteToBeginningOfLine, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteToBeginningOfParagraph, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteToEndOfLine, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteToEndOfParagraph, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteToMark, Action::Selection, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteWordBackward, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::DeleteWordForward, Action::Delete, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::FindString, Action::Host(FrameHostCommand::FindString), Support::Dom, Enable::Always, State::None, Value::StateOrNull),
    entry(C::FontName, Action::Style, Support::Dom, Enable::RichText, State::None, Value::Style),
    entry(C::FontSize, Action::Style, Support::Dom, Enable::RichText, State::None, Value::Style),
    entry(C::FontSizeDelta, Action::Style, Support::Dom, Enable::RichText, State::None, Value::Style),
    entry(C::ForeColor, Action::Style, Support::Dom, Enable::RichText, State::None, Value::Style),
    entry(C::FormatBlock, Action::Format, Support::Dom, Enable::RichText, State::None, Value::FormatBlock),
    entry(C::ForwardDelete, Action::Delete, Support::Dom, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::HiliteColor, Action::Style, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::IgnoreSpelling, Action::Host(FrameHostCommand::IgnoreSpelling), Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::Indent, Action::List, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::InsertBacktab, Action::Typing, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertHTML, Action::Fragment, Support::Dom, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertHorizontalRule, Action::Fragment, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::InsertImage, Action::Fragment, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::InsertLineBreak, Action::Typing, Support::Dom, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertNewline, Action::Typing, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertNewlineInQuotedContent, Action::Typing, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::InsertOrderedList, Action::List, Support::Dom, Enable::RichText, State::List, Value::StateOrNull),
    entry(C::InsertParagraph, Action::Typing, Support::Dom, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertTab, Action::Typing, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertText, Action::Typing, Support::Dom, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::InsertUnorderedList, Action::List, Support::Dom, Enable::RichText, State::List, Value::StateOrNull),
    entry(C::Italic, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::JustifyCenter, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::Style),
    entry(C::JustifyFull, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::Style),
    entry(C::JustifyLeft, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::Style),
    entry(C::JustifyNone, Action::Style, Support::Dom, Enable::RichText, State::None, Value::Style),
    entry(C::JustifyRight, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::Style),
    entry(C::MakeTextWritingDirectionLeftToRight, Action::Style, Support::Binding, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::MakeTextWritingDirectionNatural, Action::Style, Support::Binding, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::MakeTextWritingDirectionRightToLeft, Action::Style, Support::Binding, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::MoveBackward, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveBackwardAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveDown, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveDownAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveForward, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveForwardAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveLeft, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveLeftAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MovePageDown, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MovePageDownAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MovePageUp, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MovePageUpAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveParagraphBackward, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveParagraphBackwardAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveParagraphForward, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveParagraphForwardAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveRight, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveRightAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfDocument, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfDocumentAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfLine, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfLineAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfParagraph, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfParagraphAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfSentence, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToBeginningOfSentenceAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfDocument, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfDocumentAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfLine, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfLineAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfParagraph, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfParagraphAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfSentence, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToEndOfSentenceAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveToLeftEndOfLine, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToLeftEndOfLineAndModifySelection, Action::Move, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::MoveToRightEndOfLine, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveToRightEndOfLineAndModifySelection, Action::Move, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::MoveUp, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveUpAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveWordBackward, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveWordBackwardAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveWordForward, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveWordForwardAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveWordLeft, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveWordLeftAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::MoveWordRight, Action::Move, Support::Binding, Enable::EditableTextOrCaretBrowsing, State::None, Value::StateOrNull),
    entry(C::MoveWordRightAndModifySelection, Action::Move, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::Outdent, Action::List, Support::Dom, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::OverWrite, Action::OverWrite, Support::Binding, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::Paste, Action::Clipboard(ClipboardCommand::Paste), Support::Paste, Enable::Clipboard, State::None, Value::StateOrNull),
    entry(C::PasteAndMatchStyle, Action::Clipboard(ClipboardCommand::PasteAndMatchStyle), Support::Dom, Enable::Clipboard, State::None, Value::StateOrNull),
    entry(C::PasteGlobalSelection, Action::Clipboard(ClipboardCommand::PasteGlobalSelection), Support::Binding, Enable::Clipboard, State::None, Value::StateOrNull),
    entry(C::Print, Action::Host(FrameHostCommand::Print), Support::Dom, Enable::Always, State::None, Value::StateOrNull),
    entry(C::Redo, Action::History, Support::Dom, Enable::History, State::None, Value::StateOrNull),
    entry(C::RemoveFormat, Action::Format, Support::Dom, Enable::RemoveFormat, State::None, Value::StateOrNull),
    entry(C::ScrollPageBackward, Action::Host(FrameHostCommand::ScrollPageBackward), Support::Binding, Enable::Always, State::None, Value::StateOrNull),
    entry(C::ScrollPageForward, Action::Host(FrameHostCommand::ScrollPageForward), Support::Binding, Enable::Always, State::None, Value::StateOrNull),
    entry(C::ScrollLineUp, Action::Host(FrameHostCommand::ScrollLineUp), Support::Binding, Enable::Always, State::None, Value::StateOrNull),
    entry(C::ScrollLineDown, Action::Host(FrameHostCommand::ScrollLineDown), Support::Binding, Enable::Always, State::None, Value::StateOrNull),
    entry(C::ScrollToBeginningOfDocument, Action::Host(FrameHostCommand::ScrollToBeginningOfDocument), Support::Binding, Enable::Always, State::None, Value::StateOrNull),
    entry(C::ScrollToEndOfDocument, Action::Host(FrameHostCommand::ScrollToEndOfDocument), Support::Binding, Enable::Always, State::None, Value::StateOrNull),
    entry(C::SelectAll, Action::Selection, Support::Dom, Enable::SelectAll, State::None, Value::StateOrNull),
    entry(C::SelectLine, Action::Selection, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::SelectParagraph, Action::Selection, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::SelectSentence, Action::Selection, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::SelectToMark, Action::Selection, Support::Binding, Enable::VisibleSelectionAndMark, State::None, Value::StateOrNull),
    entry(C::SelectWord, Action::Selection, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::SetMark, Action::Selection, Support::Binding, Enable::VisibleSelection, State::None, Value::StateOrNull),
    entry(C::Strikethrough, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::StyleWithCss, Action::Style, Support::Dom, Enable::Always, State::Style, Value::Empty),
    entry(C::Subscript, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::Superscript, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::SwapWithMark, Action::Selection, Support::Binding, Enable::VisibleSelectionAndMark, State::None, Value::StateOrNull),
    entry(C::ToggleBold, Action::Style, Support::Binding, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::ToggleItalic, Action::Style, Support::Binding, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::ToggleUnderline, Action::Style, Support::Binding, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::Transpose, Action::Selection, Support::Dom, Enable::EditableCaret, State::None, Value::StateOrNull),
    entry(C::Underline, Action::Style, Support::Dom, Enable::RichText, State::Style, Value::StateOrNull),
    entry(C::Undo, Action::History, Support::Dom, Enable::History, State::None, Value::StateOrNull),
    entry(C::Unlink, Action::Format, Support::Dom, Enable::RichRange, State::None, Value::StateOrNull),
    entry(C::Unscript, Action::Style, Support::Binding, Enable::RichText, State::None, Value::StateOrNull),
    entry(C::Unselect, Action::Selection, Support::Dom, Enable::Unselect, State::None, Value::StateOrNull),
    entry(C::UseCss, Action::Style, Support::Dom, Enable::Always, State::None, Value::StateOrNull),
    entry(C::Yank, Action::Yank, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::YankAndSelect, Action::Yank, Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
    entry(C::AlignCenter, Action::Style, Support::Binding, Enable::RichText, State::None, Value::Style),
    entry(C::PasteFromImageUrl, Action::Host(FrameHostCommand::PasteFromImageUrl), Support::Binding, Enable::EditableText, State::None, Value::StateOrNull),
];

const _: () = {
    let mut i = 0;
    while i < COMMANDS.len() {
        assert!(COMMANDS[i].0 as usize == i + 1);
        i += 1;
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_and_queries_reach_the_child_that_executes_the_command() {
        assert!(Lookup(C::Invalid).is_none());
        for (id, d) in &COMMANDS {
            assert_eq!(
                matches!(d.action, Action::Clipboard(_)),
                d.enable == Enable::Clipboard,
                "{id:?}"
            );
            assert_eq!(
                d.action == Action::History,
                d.enable == Enable::History,
                "{id:?}"
            );
            if d.state == State::Style || d.value == Value::Style {
                assert_eq!(d.action, Action::Style, "{id:?}");
            }
            if d.state == State::List {
                assert_eq!(d.action, Action::List, "{id:?}");
            }
            if d.value == Value::FormatBlock {
                assert_eq!(d.action, Action::Format, "{id:?}");
            }
        }
    }
}
