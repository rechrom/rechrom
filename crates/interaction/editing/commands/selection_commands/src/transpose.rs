//! editor_command.cc:964-1037. Selection and text can change in a
//! beforeinput listener. Only the document identity survives that call.
use super::{EditorCommandError, SelectionCommandContext, EQ, ER, Q, R};
use interaction_editing_core::core::editing::{
    commands::local_editor_commands::editor_target_ranges::StaticRangeForInputEvent,
    ime::local_input_method_controller::{CanExecuteEditingCommand, ReplaceEditorSelectionText},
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
        let ER::Range(range) = self.Geometry(EQ::Transpose(selection))? else {
            return Err(EditorCommandError::RequiredPort("transpose range"));
        };
        let Some(range) = range else { return Ok(None) };
        let Some(R::Text(text)) = frame.CompositionText(Q::Text {
            range,
            original: false,
        }) else {
            return Err(EditorCommandError::RequiredPort("transpose PlainText"));
        };
        Ok(match text.as_slice() {
            [a, b] => Some((range, [*b, *a])),
            _ => None,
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
        if !CanExecuteEditingCommand(self.dispatch) {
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
