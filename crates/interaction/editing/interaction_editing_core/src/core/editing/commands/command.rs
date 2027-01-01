//! Command identities used by Document, key bindings and the installed editor.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! editing_command_type.h:14-162 and editor_command_names.h:13-153.
//! Numeric IDs are histogram values. Names are sorted independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorCommandSource {
    kMenuOrKeyBinding,
    kDom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditingTriState {
    kFalse,
    kTrue,
    kMixed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum EditingCommandType {
    Invalid = 0,
    AlignJustified = 1,
    AlignLeft = 2,
    AlignRight = 3,
    BackColor = 4,
    BackwardDelete = 5,
    Bold = 6,
    Copy = 7,
    CreateLink = 8,
    Cut = 9,
    DefaultParagraphSeparator = 10,
    Delete = 11,
    DeleteBackward = 12,
    DeleteBackwardByDecomposingPreviousCharacter = 13,
    DeleteForward = 14,
    DeleteToBeginningOfLine = 15,
    DeleteToBeginningOfParagraph = 16,
    DeleteToEndOfLine = 17,
    DeleteToEndOfParagraph = 18,
    DeleteToMark = 19,
    DeleteWordBackward = 20,
    DeleteWordForward = 21,
    FindString = 22,
    FontName = 23,
    FontSize = 24,
    FontSizeDelta = 25,
    ForeColor = 26,
    FormatBlock = 27,
    ForwardDelete = 28,
    HiliteColor = 29,
    IgnoreSpelling = 30,
    Indent = 31,
    InsertBacktab = 32,
    InsertHTML = 33,
    InsertHorizontalRule = 34,
    InsertImage = 35,
    InsertLineBreak = 36,
    InsertNewline = 37,
    InsertNewlineInQuotedContent = 38,
    InsertOrderedList = 39,
    InsertParagraph = 40,
    InsertTab = 41,
    InsertText = 42,
    InsertUnorderedList = 43,
    Italic = 44,
    JustifyCenter = 45,
    JustifyFull = 46,
    JustifyLeft = 47,
    JustifyNone = 48,
    JustifyRight = 49,
    MakeTextWritingDirectionLeftToRight = 50,
    MakeTextWritingDirectionNatural = 51,
    MakeTextWritingDirectionRightToLeft = 52,
    MoveBackward = 53,
    MoveBackwardAndModifySelection = 54,
    MoveDown = 55,
    MoveDownAndModifySelection = 56,
    MoveForward = 57,
    MoveForwardAndModifySelection = 58,
    MoveLeft = 59,
    MoveLeftAndModifySelection = 60,
    MovePageDown = 61,
    MovePageDownAndModifySelection = 62,
    MovePageUp = 63,
    MovePageUpAndModifySelection = 64,
    MoveParagraphBackward = 65,
    MoveParagraphBackwardAndModifySelection = 66,
    MoveParagraphForward = 67,
    MoveParagraphForwardAndModifySelection = 68,
    MoveRight = 69,
    MoveRightAndModifySelection = 70,
    MoveToBeginningOfDocument = 71,
    MoveToBeginningOfDocumentAndModifySelection = 72,
    MoveToBeginningOfLine = 73,
    MoveToBeginningOfLineAndModifySelection = 74,
    MoveToBeginningOfParagraph = 75,
    MoveToBeginningOfParagraphAndModifySelection = 76,
    MoveToBeginningOfSentence = 77,
    MoveToBeginningOfSentenceAndModifySelection = 78,
    MoveToEndOfDocument = 79,
    MoveToEndOfDocumentAndModifySelection = 80,
    MoveToEndOfLine = 81,
    MoveToEndOfLineAndModifySelection = 82,
    MoveToEndOfParagraph = 83,
    MoveToEndOfParagraphAndModifySelection = 84,
    MoveToEndOfSentence = 85,
    MoveToEndOfSentenceAndModifySelection = 86,
    MoveToLeftEndOfLine = 87,
    MoveToLeftEndOfLineAndModifySelection = 88,
    MoveToRightEndOfLine = 89,
    MoveToRightEndOfLineAndModifySelection = 90,
    MoveUp = 91,
    MoveUpAndModifySelection = 92,
    MoveWordBackward = 93,
    MoveWordBackwardAndModifySelection = 94,
    MoveWordForward = 95,
    MoveWordForwardAndModifySelection = 96,
    MoveWordLeft = 97,
    MoveWordLeftAndModifySelection = 98,
    MoveWordRight = 99,
    MoveWordRightAndModifySelection = 100,
    Outdent = 101,
    OverWrite = 102,
    Paste = 103,
    PasteAndMatchStyle = 104,
    PasteGlobalSelection = 105,
    Print = 106,
    Redo = 107,
    RemoveFormat = 108,
    ScrollPageBackward = 109,
    ScrollPageForward = 110,
    ScrollLineUp = 111,
    ScrollLineDown = 112,
    ScrollToBeginningOfDocument = 113,
    ScrollToEndOfDocument = 114,
    SelectAll = 115,
    SelectLine = 116,
    SelectParagraph = 117,
    SelectSentence = 118,
    SelectToMark = 119,
    SelectWord = 120,
    SetMark = 121,
    Strikethrough = 122,
    StyleWithCss = 123,
    Subscript = 124,
    Superscript = 125,
    SwapWithMark = 126,
    ToggleBold = 127,
    ToggleItalic = 128,
    ToggleUnderline = 129,
    Transpose = 130,
    Underline = 131,
    Undo = 132,
    Unlink = 133,
    Unscript = 134,
    Unselect = 135,
    UseCss = 136,
    Yank = 137,
    YankAndSelect = 138,
    AlignCenter = 139,
    PasteFromImageUrl = 140,
}
pub const NUMBER_OF_COMMAND_TYPES: usize = 141;

/// Only operations that need the frame's host services cross this boundary
/// (editor_command.cc:1462-1985 and event_handler.cc, BubblingScroll).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameHostCommand {
    FindString,
    IgnoreSpelling,
    Print,
    ScrollPageBackward,
    ScrollPageForward,
    ScrollLineUp,
    ScrollLineDown,
    ScrollToBeginningOfDocument,
    ScrollToEndOfDocument,
    PasteFromImageUrl,
}

const COMMAND_NAMES: [(&str, EditingCommandType); 140] = [
    ("AlignCenter", EditingCommandType::AlignCenter),
    ("AlignJustified", EditingCommandType::AlignJustified),
    ("AlignLeft", EditingCommandType::AlignLeft),
    ("AlignRight", EditingCommandType::AlignRight),
    ("BackColor", EditingCommandType::BackColor),
    ("BackwardDelete", EditingCommandType::BackwardDelete),
    ("Bold", EditingCommandType::Bold),
    ("Copy", EditingCommandType::Copy),
    ("CreateLink", EditingCommandType::CreateLink),
    ("Cut", EditingCommandType::Cut),
    (
        "DefaultParagraphSeparator",
        EditingCommandType::DefaultParagraphSeparator,
    ),
    ("Delete", EditingCommandType::Delete),
    ("DeleteBackward", EditingCommandType::DeleteBackward),
    (
        "DeleteBackwardByDecomposingPreviousCharacter",
        EditingCommandType::DeleteBackwardByDecomposingPreviousCharacter,
    ),
    ("DeleteForward", EditingCommandType::DeleteForward),
    (
        "DeleteToBeginningOfLine",
        EditingCommandType::DeleteToBeginningOfLine,
    ),
    (
        "DeleteToBeginningOfParagraph",
        EditingCommandType::DeleteToBeginningOfParagraph,
    ),
    ("DeleteToEndOfLine", EditingCommandType::DeleteToEndOfLine),
    (
        "DeleteToEndOfParagraph",
        EditingCommandType::DeleteToEndOfParagraph,
    ),
    ("DeleteToMark", EditingCommandType::DeleteToMark),
    ("DeleteWordBackward", EditingCommandType::DeleteWordBackward),
    ("DeleteWordForward", EditingCommandType::DeleteWordForward),
    ("FindString", EditingCommandType::FindString),
    ("FontName", EditingCommandType::FontName),
    ("FontSize", EditingCommandType::FontSize),
    ("FontSizeDelta", EditingCommandType::FontSizeDelta),
    ("ForeColor", EditingCommandType::ForeColor),
    ("FormatBlock", EditingCommandType::FormatBlock),
    ("ForwardDelete", EditingCommandType::ForwardDelete),
    ("HiliteColor", EditingCommandType::HiliteColor),
    ("IgnoreSpelling", EditingCommandType::IgnoreSpelling),
    ("Indent", EditingCommandType::Indent),
    ("InsertBacktab", EditingCommandType::InsertBacktab),
    (
        "InsertHorizontalRule",
        EditingCommandType::InsertHorizontalRule,
    ),
    ("InsertHTML", EditingCommandType::InsertHTML),
    ("InsertImage", EditingCommandType::InsertImage),
    ("InsertLineBreak", EditingCommandType::InsertLineBreak),
    ("InsertNewline", EditingCommandType::InsertNewline),
    (
        "InsertNewlineInQuotedContent",
        EditingCommandType::InsertNewlineInQuotedContent,
    ),
    ("InsertOrderedList", EditingCommandType::InsertOrderedList),
    ("InsertParagraph", EditingCommandType::InsertParagraph),
    ("InsertTab", EditingCommandType::InsertTab),
    ("InsertText", EditingCommandType::InsertText),
    (
        "InsertUnorderedList",
        EditingCommandType::InsertUnorderedList,
    ),
    ("Italic", EditingCommandType::Italic),
    ("JustifyCenter", EditingCommandType::JustifyCenter),
    ("JustifyFull", EditingCommandType::JustifyFull),
    ("JustifyLeft", EditingCommandType::JustifyLeft),
    ("JustifyNone", EditingCommandType::JustifyNone),
    ("JustifyRight", EditingCommandType::JustifyRight),
    (
        "MakeTextWritingDirectionLeftToRight",
        EditingCommandType::MakeTextWritingDirectionLeftToRight,
    ),
    (
        "MakeTextWritingDirectionNatural",
        EditingCommandType::MakeTextWritingDirectionNatural,
    ),
    (
        "MakeTextWritingDirectionRightToLeft",
        EditingCommandType::MakeTextWritingDirectionRightToLeft,
    ),
    ("MoveBackward", EditingCommandType::MoveBackward),
    (
        "MoveBackwardAndModifySelection",
        EditingCommandType::MoveBackwardAndModifySelection,
    ),
    ("MoveDown", EditingCommandType::MoveDown),
    (
        "MoveDownAndModifySelection",
        EditingCommandType::MoveDownAndModifySelection,
    ),
    ("MoveForward", EditingCommandType::MoveForward),
    (
        "MoveForwardAndModifySelection",
        EditingCommandType::MoveForwardAndModifySelection,
    ),
    ("MoveLeft", EditingCommandType::MoveLeft),
    (
        "MoveLeftAndModifySelection",
        EditingCommandType::MoveLeftAndModifySelection,
    ),
    ("MovePageDown", EditingCommandType::MovePageDown),
    (
        "MovePageDownAndModifySelection",
        EditingCommandType::MovePageDownAndModifySelection,
    ),
    ("MovePageUp", EditingCommandType::MovePageUp),
    (
        "MovePageUpAndModifySelection",
        EditingCommandType::MovePageUpAndModifySelection,
    ),
    (
        "MoveParagraphBackward",
        EditingCommandType::MoveParagraphBackward,
    ),
    (
        "MoveParagraphBackwardAndModifySelection",
        EditingCommandType::MoveParagraphBackwardAndModifySelection,
    ),
    (
        "MoveParagraphForward",
        EditingCommandType::MoveParagraphForward,
    ),
    (
        "MoveParagraphForwardAndModifySelection",
        EditingCommandType::MoveParagraphForwardAndModifySelection,
    ),
    ("MoveRight", EditingCommandType::MoveRight),
    (
        "MoveRightAndModifySelection",
        EditingCommandType::MoveRightAndModifySelection,
    ),
    (
        "MoveToBeginningOfDocument",
        EditingCommandType::MoveToBeginningOfDocument,
    ),
    (
        "MoveToBeginningOfDocumentAndModifySelection",
        EditingCommandType::MoveToBeginningOfDocumentAndModifySelection,
    ),
    (
        "MoveToBeginningOfLine",
        EditingCommandType::MoveToBeginningOfLine,
    ),
    (
        "MoveToBeginningOfLineAndModifySelection",
        EditingCommandType::MoveToBeginningOfLineAndModifySelection,
    ),
    (
        "MoveToBeginningOfParagraph",
        EditingCommandType::MoveToBeginningOfParagraph,
    ),
    (
        "MoveToBeginningOfParagraphAndModifySelection",
        EditingCommandType::MoveToBeginningOfParagraphAndModifySelection,
    ),
    (
        "MoveToBeginningOfSentence",
        EditingCommandType::MoveToBeginningOfSentence,
    ),
    (
        "MoveToBeginningOfSentenceAndModifySelection",
        EditingCommandType::MoveToBeginningOfSentenceAndModifySelection,
    ),
    (
        "MoveToEndOfDocument",
        EditingCommandType::MoveToEndOfDocument,
    ),
    (
        "MoveToEndOfDocumentAndModifySelection",
        EditingCommandType::MoveToEndOfDocumentAndModifySelection,
    ),
    ("MoveToEndOfLine", EditingCommandType::MoveToEndOfLine),
    (
        "MoveToEndOfLineAndModifySelection",
        EditingCommandType::MoveToEndOfLineAndModifySelection,
    ),
    (
        "MoveToEndOfParagraph",
        EditingCommandType::MoveToEndOfParagraph,
    ),
    (
        "MoveToEndOfParagraphAndModifySelection",
        EditingCommandType::MoveToEndOfParagraphAndModifySelection,
    ),
    (
        "MoveToEndOfSentence",
        EditingCommandType::MoveToEndOfSentence,
    ),
    (
        "MoveToEndOfSentenceAndModifySelection",
        EditingCommandType::MoveToEndOfSentenceAndModifySelection,
    ),
    (
        "MoveToLeftEndOfLine",
        EditingCommandType::MoveToLeftEndOfLine,
    ),
    (
        "MoveToLeftEndOfLineAndModifySelection",
        EditingCommandType::MoveToLeftEndOfLineAndModifySelection,
    ),
    (
        "MoveToRightEndOfLine",
        EditingCommandType::MoveToRightEndOfLine,
    ),
    (
        "MoveToRightEndOfLineAndModifySelection",
        EditingCommandType::MoveToRightEndOfLineAndModifySelection,
    ),
    ("MoveUp", EditingCommandType::MoveUp),
    (
        "MoveUpAndModifySelection",
        EditingCommandType::MoveUpAndModifySelection,
    ),
    ("MoveWordBackward", EditingCommandType::MoveWordBackward),
    (
        "MoveWordBackwardAndModifySelection",
        EditingCommandType::MoveWordBackwardAndModifySelection,
    ),
    ("MoveWordForward", EditingCommandType::MoveWordForward),
    (
        "MoveWordForwardAndModifySelection",
        EditingCommandType::MoveWordForwardAndModifySelection,
    ),
    ("MoveWordLeft", EditingCommandType::MoveWordLeft),
    (
        "MoveWordLeftAndModifySelection",
        EditingCommandType::MoveWordLeftAndModifySelection,
    ),
    ("MoveWordRight", EditingCommandType::MoveWordRight),
    (
        "MoveWordRightAndModifySelection",
        EditingCommandType::MoveWordRightAndModifySelection,
    ),
    ("Outdent", EditingCommandType::Outdent),
    ("OverWrite", EditingCommandType::OverWrite),
    ("Paste", EditingCommandType::Paste),
    ("PasteAndMatchStyle", EditingCommandType::PasteAndMatchStyle),
    ("PasteFromImageUrl", EditingCommandType::PasteFromImageUrl),
    (
        "PasteGlobalSelection",
        EditingCommandType::PasteGlobalSelection,
    ),
    ("Print", EditingCommandType::Print),
    ("Redo", EditingCommandType::Redo),
    ("RemoveFormat", EditingCommandType::RemoveFormat),
    ("ScrollLineDown", EditingCommandType::ScrollLineDown),
    ("ScrollLineUp", EditingCommandType::ScrollLineUp),
    ("ScrollPageBackward", EditingCommandType::ScrollPageBackward),
    ("ScrollPageForward", EditingCommandType::ScrollPageForward),
    (
        "ScrollToBeginningOfDocument",
        EditingCommandType::ScrollToBeginningOfDocument,
    ),
    (
        "ScrollToEndOfDocument",
        EditingCommandType::ScrollToEndOfDocument,
    ),
    ("SelectAll", EditingCommandType::SelectAll),
    ("SelectLine", EditingCommandType::SelectLine),
    ("SelectParagraph", EditingCommandType::SelectParagraph),
    ("SelectSentence", EditingCommandType::SelectSentence),
    ("SelectToMark", EditingCommandType::SelectToMark),
    ("SelectWord", EditingCommandType::SelectWord),
    ("SetMark", EditingCommandType::SetMark),
    ("Strikethrough", EditingCommandType::Strikethrough),
    ("StyleWithCss", EditingCommandType::StyleWithCss),
    ("Subscript", EditingCommandType::Subscript),
    ("Superscript", EditingCommandType::Superscript),
    ("SwapWithMark", EditingCommandType::SwapWithMark),
    ("ToggleBold", EditingCommandType::ToggleBold),
    ("ToggleItalic", EditingCommandType::ToggleItalic),
    ("ToggleUnderline", EditingCommandType::ToggleUnderline),
    ("Transpose", EditingCommandType::Transpose),
    ("Underline", EditingCommandType::Underline),
    ("Undo", EditingCommandType::Undo),
    ("Unlink", EditingCommandType::Unlink),
    ("Unscript", EditingCommandType::Unscript),
    ("Unselect", EditingCommandType::Unselect),
    ("UseCss", EditingCommandType::UseCss),
    ("Yank", EditingCommandType::Yank),
    ("YankAndSelect", EditingCommandType::YankAndSelect),
];
impl EditingCommandType {
    /// Command names are ASCII. Fold the borrowed bytes in the same order
    /// as the case-insensitive command table, without a UTF-16 scratch buffer.
    pub fn FromCommandName(name: &str) -> Self {
        match COMMAND_NAMES.binary_search_by(|(entry, _)| {
            entry
                .bytes()
                .map(|b| b.to_ascii_lowercase())
                .cmp(name.bytes().map(|b| b.to_ascii_lowercase()))
        }) {
            Ok(index) => COMMAND_NAMES[index].1,
            Err(_) => Self::Invalid,
        }
    }

    /// Raw keydown defers these commands until character input
    /// (editor_key_bindings.cc:46-126, editor_command.cc:1462-1985).
    pub fn IsTextInsertion(self) -> bool {
        matches!(
            self,
            Self::InsertTab
                | Self::InsertBacktab
                | Self::InsertLineBreak
                | Self::InsertNewline
                | Self::InsertText
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_names_resolve_each_histogram_id_once() {
        let mut seen = [false; NUMBER_OF_COMMAND_TYPES];
        for (name, command) in COMMAND_NAMES {
            assert_eq!(EditingCommandType::FromCommandName(name), command);
            assert_eq!(
                EditingCommandType::FromCommandName(&name.to_ascii_uppercase()),
                command
            );
            assert!(!seen[command as usize]);
            seen[command as usize] = true;
        }
        assert!(!seen[0] && seen[1..].iter().all(|&v| v));
        for name in ["", " InsertText", "unknown", "İnsertText"] {
            assert_eq!(
                EditingCommandType::FromCommandName(name),
                EditingCommandType::Invalid
            );
        }
    }
}
