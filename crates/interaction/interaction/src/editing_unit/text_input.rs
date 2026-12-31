//! EventHandler text input over the canonical Page dispatch. Source:
//! event_handler.cc:2504-2535; node.cc:3406-3437. The dispatcher outlives
//! the synchronous call. A nested event gets its own failure slot.
use crate::core::input::event_handler::{self, EventHandlerTextInput};
use crate::engine::components::TextInputContext;
pub use crate::engine::components::TextInputError;
use crate::event_dispatch_unit::dispatcher::EventDispatcher;
use interaction_event_dispatch::core::{
    dom::events::event::{EventInterface, EventRef, EventTargetRef},
    events::text_event::{TextEvent, TextEventInputType},
};
use std::cell::Cell;

pub struct PageEventHandlerTextInput<'call, 'listener, 'frame> {
    dispatcher: &'call EventDispatcher<'listener, 'frame>,
    error: Cell<Option<TextInputError>>,
}
impl<'call, 'listener, 'frame> PageEventHandlerTextInput<'call, 'listener, 'frame> {
    pub fn new(dispatcher: &'call EventDispatcher<'listener, 'frame>) -> Self {
        Self {
            dispatcher,
            error: Cell::new(None),
        }
    }
    pub fn Finish(self) -> Result<(), TextInputError> {
        self.error.into_inner().map_or(Ok(()), Err)
    }
    pub fn HandleTextInputEvent(
        self,
        text: &[u16],
        underlying: Option<EventRef>,
        kind: TextEventInputType,
    ) -> Result<bool, TextInputError> {
        let handled = event_handler::HandleTextInputEvent(text, underlying, kind, &self);
        self.Finish()?;
        Ok(handled)
    }
    pub(crate) fn DefaultTextInputEventHandler(&self, event: &EventRef) {
        event_handler::DefaultTextInputEventHandler(event, self)
    }
}

impl<'listener, 'frame> EventHandlerTextInput for PageEventHandlerTextInput<'_, 'listener, 'frame> {
    type InputType = TextEventInputType;
    fn EventTargetNodeForDocument(&self) -> Option<EventTargetRef> {
        self.dispatcher
            .KeyboardTargets()
            .EventTargetNodeForDocument(self.dispatcher.KeyboardState().borrow().focused_element)
    }
    fn CreateTextEvent(&self, text: &[u16], kind: TextEventInputType) -> EventRef {
        let mut event = TextEvent::new(
            Some(self.dispatcher.KeyboardTargets().WindowView()),
            text,
            kind,
            self.dispatcher.EventClock(),
        );
        event.BaseEventMut().SetTrusted(true);
        EventRef::new(event)
    }
    fn DispatchEvent(&self, target: &EventTargetRef, event: &EventRef) {
        if self.error.get().is_some() {
            return;
        }
        if crate::event_dispatch_unit::dom_event::HostTargetId(target).is_none() {
            self.error.set(Some(TextInputError::DetachedTarget));
            return;
        }
        self.dispatcher
            .DispatchCanonicalKeyboardEvent(target, event.clone());
    }
    fn EditorHandleTextEvent(&self, event: &EventRef) -> bool {
        if self.error.get().is_some() {
            return false;
        }
        let Some(editor) = &self.dispatcher.units.components.editing else {
            return false;
        };
        let ctx = TextInputContext::new(self.dispatcher.Editing(), event);
        editor.HandleTextEvent(&ctx).unwrap_or_else(|error| {
            self.error.set(Some(error));
            false
        })
    }
}
