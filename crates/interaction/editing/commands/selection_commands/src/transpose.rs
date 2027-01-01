//! editor_command.cc:964-1037. Selection and text can change in a
//! beforeinput listener. Only the document identity survives that call.
use super::{EditingPositionContext, EditorCommandError, SelectionCommandContext};
use interaction_editing_core::core::editing::{
    commands::local_editor_commands::{
        editor_command_queries::CommandQuery, editor_target_ranges::StaticRangeForInputEvent,
    },
    editing_position_context::RangePositions,
    frame_editing::ReplaceEditorSelectionText,
    iterators::{text_iterator::TextIterator, text_iterator_behavior::TextIteratorBehavior},
    position::PositionWithAffinity,
    visible_navigation,
    visible_position::VisiblePosition,
    visible_selection::VisibleSelection,
    visible_units::EditingBoundaryCrossingRule as Rule,
    visible_units_commands,
};
use interaction_event_dispatch::core::{
    dom::events::{
        event::{EventInterface, EventRef},
        event_dispatch_result::DispatchEventResult,
    },
    events::input_event::{EventIsComposing, InputEvent, InputType},
};
use layout::values::{DOMSelection, EditingPosition, EditingTextAffinity};

impl SelectionCommandContext<'_> {
    fn TransposedText(
        &self,
    ) -> Result<Option<(dom::DOMStaticRange, [u16; 2])>, EditorCommandError> {
        let frame = self.FrameSelection();
        frame.PrepareEditing();
        let Some(selection) = frame.Current() else {
            return Ok(None);
        };
        self.Geometry(|ctx| {
            let range = ComputeRangeForTranspose(ctx, ctx.VisibleDOMSelection(selection))?;
            let (start, end) = RangePositions(range);
            let mut behavior = TextIteratorBehavior::default();
            behavior.SetEmitsOriginalText(false);
            // The source requires exactly two UTF-16 units, even across text runs.
            let mut text = TextIterator::new(ctx, &start, &end, behavior);
            let mut units = [0; 2];
            let mut count = 0;
            while !text.AtEnd() {
                for i in 0..text.length() {
                    *units.get_mut(count)? = text.CharacterAt(i);
                    count += 1;
                }
                text.Advance();
            }
            (count == 2).then_some((range, [units[1], units[0]]))
        })
    }

    fn BeforeTranspose(
        &self,
        range: dom::DOMStaticRange,
        text: &[u16; 2],
    ) -> Result<bool, EditorCommandError> {
        let dispatch = self.dispatch;
        let Some(target) = dispatch
            .KeyboardTargets()
            .EventTargetNodeForDocument(dispatch.KeyboardState().borrow().focused_element)
        else {
            return Ok(true);
        };
        let range = StaticRangeForInputEvent(self.Document().clone(), range)
            .map_err(|_| EditorCommandError::RequiredPort("transpose StaticRange"))?;
        let mut event = InputEvent::CreateBeforeInputUTF16(
            InputType::kInsertTranspose,
            std::rc::Rc::from(text.as_slice()),
            EventIsComposing::kNotComposing,
            Some(&[range]),
            dispatch.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        Ok(dispatch.DispatchEvent(&target, EventRef::new(event))
            == DispatchEventResult::kNotCanceled)
    }

    pub(super) fn Transpose(&self) -> Result<bool, EditorCommandError> {
        if !CommandQuery(self.dispatch).CanExecuteEditingCommand() {
            return Ok(false);
        }
        let frame = self.FrameSelection();
        let identity = self
            .Document()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        let attached = || {
            frame.IsAvailable()
                && self
                    .Document()
                    .borrow()
                    .GetDocument()
                    .RootHandle()
                    .Identity()
                    == identity
        };
        let Some((range, text)) = self.TransposedText()? else {
            return Ok(false);
        };
        if !self.BeforeTranspose(range, &text)? || !attached() {
            return Ok(false);
        }
        let Some((range, text)) = self.TransposedText()? else {
            return Ok(false);
        };
        let selection = DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: EditingTextAffinity::Downstream,
        };
        if frame.CreateVisibleSelection(Some(selection)) != self.CurrentVisibleSelection() {
            frame.SetSelectionAndEndTyping(Some(selection));
        }
        if attached() {
            ReplaceEditorSelectionText(self.dispatch, &text, InputType::kInsertTranspose)
                .map_err(EditorCommandError::RequiredPort)?;
        }
        Ok(true)
    }
}

fn ComputeRangeForTranspose(
    ctx: &EditingPositionContext<'_>,
    selection: VisibleSelection<u64>,
) -> Option<dom::DOMStaticRange> {
    if selection.anchor.IsNull() || selection.anchor != selection.focus {
        return None;
    }
    let caret = VisiblePosition::Create(
        ctx,
        PositionWithAffinity {
            position: selection.anchor,
            affinity: selection.affinity,
        },
    );
    let next = if visible_units_commands::IsEndOfParagraph(ctx, &caret) {
        caret
    } else {
        visible_navigation::NextPositionOf(ctx, caret.ToPositionWithAffinity(), Rule::CannotCross)
    };
    let previous =
        visible_navigation::PreviousPositionOf(ctx, next.DeepEquivalent(), Rule::CannotCross);
    if next.DeepEquivalent() == previous.DeepEquivalent() {
        return None;
    }
    let before =
        visible_navigation::PreviousPositionOf(ctx, previous.DeepEquivalent(), Rule::CannotCross);
    if next.IsNull()
        || visible_units_commands::StartOfParagraph(ctx, &next).DeepEquivalent()
            != visible_units_commands::StartOfParagraph(ctx, &before).DeepEquivalent()
    {
        return None;
    }
    ctx.StaticRange(before.DeepEquivalent(), next.DeepEquivalent())
}
