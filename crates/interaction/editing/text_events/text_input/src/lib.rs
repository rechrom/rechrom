//! The default editing action for a DOM TextEvent. EventHandler owns
//! dispatch and sets DefaultHandled on the original event (event_handler.cc:2504-2535).

#![allow(non_snake_case)]

mod handler;

pub use interaction_editing_core::core::editing::editing_event_dispatch::TextInputError;
use interaction_editing_core::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
};
use interaction_event_dispatch::core::dom::events::event::EventRef;
pub use text_entry::{ITextEntryEngine, TextEntryContext, TextEntryEngine};
pub use text_newline::{ITextNewlineEngine, TextNewlineContext, TextNewlineEngine};
pub use text_paste::{ITextPasteEngine, TextPasteContext, TextPasteData, TextPasteEngine};

/// The event and its frame are borrowed for one default action. No event
/// borrow is held across script or a nested editing command.
pub struct TextInputContext<'a> {
    pub event: &'a EventRef,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> TextInputContext<'a> {
    pub fn new(dispatch: &'a dyn EditingEventDispatch, event: &'a EventRef) -> Self {
        Self { dispatch, event }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }
}

// Kept: embedders may replace text insertion while retaining keyboard
// commands, widget IME and caret handling.
pub trait ITextInputEngine: 'static {
    fn HandleTextEvent(&self, ctx: &TextInputContext<'_>) -> Result<bool, TextInputError>;
}

pub struct TextInputEngine {
    entry: Box<dyn ITextEntryEngine>,
    newline: Box<dyn ITextNewlineEngine>,
    paste: Box<dyn ITextPasteEngine>,
}

impl TextInputEngine {
    pub fn new(
        entry: Box<dyn ITextEntryEngine>,
        newline: Box<dyn ITextNewlineEngine>,
        paste: Box<dyn ITextPasteEngine>,
    ) -> Self {
        Self {
            entry,
            newline,
            paste,
        }
    }
}

impl Default for TextInputEngine {
    fn default() -> Self {
        Self::new(
            Box::new(TextEntryEngine),
            Box::new(TextNewlineEngine),
            Box::new(TextPasteEngine),
        )
    }
}
