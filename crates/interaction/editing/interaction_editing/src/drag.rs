//! Editor::DeleteSelectionAfterDraggingWithEvents and
//! Editor::ReplaceSelectionAfterDraggingWithEvents (editor.cc:340-412).
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use drag_editing::{DragEditContext, DragFragment, DropContent, DropInsertion, IDragEditEngine};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer,
    dom::events::{
        event::{EventInterface, EventRef, EventTargetRef},
        event_dispatch_result::DispatchEventResult,
    },
    events::input_event::{EventIsComposing, InputEvent, InputType},
};
use std::rc::Rc;

/// One synchronous binding to the editor of the document under the pointer.
/// A false result stops the rest of the drop if script detaches that frame.
pub struct DragEditor<'a> {
    frame: &'a dyn EditingEventDispatch,
    engine: &'a dyn IDragEditEngine,
}

impl<'a> DragEditor<'a> {
    pub fn new(frame: &'a dyn EditingEventDispatch, engine: &'a dyn IDragEditEngine) -> Self {
        Self { frame, engine }
    }

    pub fn Frame(&self) -> &'a dyn EditingEventDispatch {
        self.frame
    }

    pub fn CreateFragment(
        &self,
        content: DropContent<'_>,
    ) -> Result<Option<DragFragment>, &'static str> {
        self.engine.CreateFragment(&DragEditContext::new(self.frame), content)
    }

    pub fn Begin(&self) {
        self.engine.Begin(&DragEditContext::new(self.frame));
    }

    fn Connected(&self, target: &EventTargetRef) -> bool {
        self.frame
            .KeyboardTargets()
            .ReadNode(target, |document, index| {
                document.IsConnectedToDocument(index)
            })
            .unwrap_or(false)
    }

    fn BeforeInput(
        &self,
        target: &EventTargetRef,
        input: InputType,
        transfer: Option<Rc<DataTransfer>>,
        apply: impl FnOnce(&DragEditContext<'_>) -> Result<(), &'static str>,
    ) -> Result<bool, &'static str> {
        if !self.Connected(target) {
            return Ok(true);
        }
        let identity = self
            .frame
            .Document()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        let ranges = self
            .frame
            .TextInputTargetRanges(target)
            .map_err(|_| "drag beforeinput target ranges")?;
        let mut event = InputEvent::CreateBeforeInputWithDataTransfer(
            input,
            transfer,
            EventIsComposing::kNotComposing,
            ranges.as_deref(),
            self.frame.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        let allowed = self.frame.DispatchEvent(target, EventRef::new(event))
            == DispatchEventResult::kNotCanceled;
        if !self.frame.FrameSelection().IsAvailable()
            || self
                .frame
                .Document()
                .borrow()
                .GetDocument()
                .RootHandle()
                .Identity()
                != identity
        {
            return Ok(false);
        }
        if allowed
            && self.Connected(target)
            && self.frame.GetActiveEditContext().is_none()
        {
            apply(&DragEditContext::new(self.frame))?;
        }
        Ok(true)
    }

    pub fn Delete(&self, smart: bool) -> Result<bool, &'static str> {
        let Some(target) = self.frame.ClipboardEventTarget(false) else {
            return Ok(true);
        };
        self.BeforeInput(&target, InputType::kDeleteByDrag, None, |ctx| {
            self.engine.Delete(ctx, smart)
        })
    }

    pub fn Replace(
        &self,
        target: &EventTargetRef,
        insertion: DropInsertion<'_>,
    ) -> Result<bool, &'static str> {
        self.BeforeInput(
            target,
            InputType::kInsertFromDrop,
            Some(insertion.transfer.clone()),
            |ctx| self.engine.Replace(ctx, insertion),
        )
    }
}
