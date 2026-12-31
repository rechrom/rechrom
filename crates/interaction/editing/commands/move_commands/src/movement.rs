//! move_commands.cc:189-661. Keep each binding's direction and boundary
//! consumption rule together.
use interaction_editing_core::core::editing::{
    commands::{
        editor_command_input_type::SelectionModifyDirection as D,
        editor_command_table::EditingCommandType as C,
    },
    editing_behavior::EditingBehaviorType,
    selection_modifier::{SelectionModifyAlteration as A, SelectionModifyVerticalDirection as V},
    set_selection_options::{CursorAlignOnScroll, SetSelectionBy, SetSelectionOptions},
    text_granularity::TextGranularity as G,
};

pub(super) fn Movement(command: C) -> Option<(A, D, G, bool)> {
    let (alter, direction, granularity) = match command {
        C::MoveBackward => (A::Move, D::Backward, G::kCharacter),
        C::MoveBackwardAndModifySelection => (A::Extend, D::Backward, G::kCharacter),
        C::MoveForward => (A::Move, D::Forward, G::kCharacter),
        C::MoveForwardAndModifySelection => (A::Extend, D::Forward, G::kCharacter),
        C::MoveLeft => (A::Move, D::Left, G::kCharacter),
        C::MoveLeftAndModifySelection => (A::Extend, D::Left, G::kCharacter),
        C::MoveRight => (A::Move, D::Right, G::kCharacter),
        C::MoveRightAndModifySelection => (A::Extend, D::Right, G::kCharacter),
        C::MoveUp => (A::Move, D::Backward, G::kLine),
        C::MoveUpAndModifySelection => (A::Extend, D::Backward, G::kLine),
        C::MoveDown => (A::Move, D::Forward, G::kLine),
        C::MoveDownAndModifySelection => (A::Extend, D::Forward, G::kLine),
        C::MoveParagraphBackward => (A::Move, D::Backward, G::kParagraph),
        C::MoveParagraphBackwardAndModifySelection => (A::Extend, D::Backward, G::kParagraph),
        C::MoveParagraphForward => (A::Move, D::Forward, G::kParagraph),
        C::MoveParagraphForwardAndModifySelection => (A::Extend, D::Forward, G::kParagraph),
        C::MoveWordBackward => (A::Move, D::Backward, G::kWord),
        C::MoveWordBackwardAndModifySelection => (A::Extend, D::Backward, G::kWord),
        C::MoveWordForward => (A::Move, D::Forward, G::kWord),
        C::MoveWordForwardAndModifySelection => (A::Extend, D::Forward, G::kWord),
        C::MoveWordLeft => (A::Move, D::Left, G::kWord),
        C::MoveWordLeftAndModifySelection => (A::Extend, D::Left, G::kWord),
        C::MoveWordRight => (A::Move, D::Right, G::kWord),
        C::MoveWordRightAndModifySelection => (A::Extend, D::Right, G::kWord),
        C::MoveToBeginningOfDocument => (A::Move, D::Backward, G::kDocumentBoundary),
        C::MoveToBeginningOfDocumentAndModifySelection => {
            (A::Extend, D::Backward, G::kDocumentBoundary)
        }
        C::MoveToEndOfDocument => (A::Move, D::Forward, G::kDocumentBoundary),
        C::MoveToEndOfDocumentAndModifySelection => (A::Extend, D::Forward, G::kDocumentBoundary),
        C::MoveToBeginningOfLine => (A::Move, D::Backward, G::kLineBoundary),
        C::MoveToBeginningOfLineAndModifySelection => (A::Extend, D::Backward, G::kLineBoundary),
        C::MoveToEndOfLine => (A::Move, D::Forward, G::kLineBoundary),
        C::MoveToEndOfLineAndModifySelection => (A::Extend, D::Forward, G::kLineBoundary),
        C::MoveToLeftEndOfLine => (A::Move, D::Left, G::kLineBoundary),
        C::MoveToLeftEndOfLineAndModifySelection => (A::Extend, D::Left, G::kLineBoundary),
        C::MoveToRightEndOfLine => (A::Move, D::Right, G::kLineBoundary),
        C::MoveToRightEndOfLineAndModifySelection => (A::Extend, D::Right, G::kLineBoundary),
        C::MoveToBeginningOfParagraph => (A::Move, D::Backward, G::kParagraphBoundary),
        C::MoveToBeginningOfParagraphAndModifySelection => {
            (A::Extend, D::Backward, G::kParagraphBoundary)
        }
        C::MoveToEndOfParagraph => (A::Move, D::Forward, G::kParagraphBoundary),
        C::MoveToEndOfParagraphAndModifySelection => (A::Extend, D::Forward, G::kParagraphBoundary),
        C::MoveToBeginningOfSentence => (A::Move, D::Backward, G::kSentenceBoundary),
        C::MoveToBeginningOfSentenceAndModifySelection => {
            (A::Extend, D::Backward, G::kSentenceBoundary)
        }
        C::MoveToEndOfSentence => (A::Move, D::Forward, G::kSentenceBoundary),
        C::MoveToEndOfSentenceAndModifySelection => (A::Extend, D::Forward, G::kSentenceBoundary),
        _ => return None,
    };
    // These four source entry points return MoveSelection's result. The other
    // commands consume the key even when the modifier reaches a boundary.
    let returns_modified = matches!(
        command,
        C::MoveLeft | C::MoveRight | C::MoveUp | C::MoveDown
    );
    Some((alter, direction, granularity, returns_modified))
}

pub(super) fn PageMovement(command: C) -> Option<(A, V)> {
    Some(match command {
        C::MovePageDown => (A::Move, V::Down),
        C::MovePageDownAndModifySelection => (A::Extend, V::Down),
        C::MovePageUp => (A::Move, V::Up),
        C::MovePageUpAndModifySelection => (A::Extend, V::Up),
        _ => return None,
    })
}
pub(super) fn PageMovementSelectionOptions(
    alter: A,
    behavior: EditingBehaviorType,
) -> SetSelectionOptions {
    SetSelectionOptions {
        set_selection_by: SetSelectionBy::kUser,
        should_close_typing: true,
        should_clear_typing_style: true,
        cursor_align_on_scroll: if alter == A::Move {
            CursorAlignOnScroll::kAlways
        } else {
            CursorAlignOnScroll::kIfNeeded
        },
        is_directional: alter == A::Extend || behavior.ShouldConsiderSelectionAsDirectional(),
        ..Default::default()
    }
}
