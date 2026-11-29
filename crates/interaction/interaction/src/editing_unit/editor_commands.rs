//! Editor::Command execution (editor_command.cc) and its clipboard, query,
//! target-range, link, list and style families live in `interaction_editing`
//! (`core/editing/commands/local_editor_commands`), over the frame's
//! EventDispatcher as its `EditingEventDispatch`; this path re-exports them.
pub use interaction_editing::core::editing::commands::local_editor_commands::*;
