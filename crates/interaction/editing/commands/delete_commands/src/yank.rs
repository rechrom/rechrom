//! editor_command.cc:1065-1120. This event carries the native text, so it
//! is dispatched here instead of using the generic command event.
use super::{Command, DeleteCommandContext};
use interaction_editing_core::core::editing::{
    ime::local_input_method_controller::InsertTextWithoutSendingTextEvent,
    kill_ring::RequiredKillRingPlatform,
};
use interaction_event_dispatch::core::{
    dom::events::event_dispatch_result::DispatchEventResult, events::input_event::InputType,
};

impl DeleteCommandContext<'_> {
    pub(super) fn Yank(&self) -> Result<bool, RequiredKillRingPlatform> {
        let identity = self
            .Document()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        let ring = self
            .dispatch
            .EditingOwners()
            .ime_typing
            .editor
            .GetKillRing()?;
        let text = ring.Yank()?;
        let focused = self.dispatch.KeyboardState().borrow().focused_element;
        if let Some(target) = self
            .dispatch
            .KeyboardTargets()
            .EventTargetNodeForDocument(focused)
        {
            if self.dispatch.DispatchBeforeInputEvent(
                &target,
                InputType::kInsertFromYank,
                text.Span16().unwrap_or_default(),
                false,
            ) != DispatchEventResult::kNotCanceled
            {
                return Ok(true);
            }
        }
        let frame = self.FrameSelection();
        if !frame.IsAvailable()
            || self
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity()
                != identity
        {
            return Ok(false);
        }
        frame.PrepareEditing();
        // Only YankAndSelect re-reads the ring after script and layout.
        let select = self.command == Command::YankAndSelect;
        let text = if select { ring.Yank()? } else { text };
        InsertTextWithoutSendingTextEvent(
            self.dispatch,
            text.Span16().unwrap_or_default(),
            select,
            InputType::kInsertFromYank,
        );
        ring.SetToYankedState()?;
        Ok(true)
    }
}
