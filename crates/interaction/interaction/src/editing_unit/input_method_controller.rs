//! LocalFrame::GetInputMethodController(), TypingCommand and the structural
//! editing commands live in `interaction_editing`
//! (`core/editing/ime/local_input_method_controller`), over the frame's
//! EventDispatcher as its `EditingEventDispatch`; this path re-exports them
//! for the facade's callers. The EventHandler text-input transaction, whose
//! EventHandler half is a facade `core/input` member, stays here.
pub use interaction_editing::core::editing::ime::local_input_method_controller::*;

pub mod event_handler_text_input;
