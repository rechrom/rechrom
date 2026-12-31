//! EditorCommand for a Document or a menu/key binding. The frame keeps its
//! selection, editor and undo stack across these synchronous calls.
#![allow(non_snake_case)]

mod availability;
mod execute;
mod query;

pub use clipboard_commands::{
    ClipboardCommand, ClipboardCommandContext, ClipboardCommandEngine, IClipboardCommandEngine,
};
pub use delete_commands::{DeleteCommandContext, DeleteCommandEngine, IDeleteCommandEngine};
pub use format_commands::{FormatCommandContext, FormatCommandEngine, IFormatCommandEngine};
pub use fragment_commands::{
    FragmentCommandContext, FragmentCommandEngine, IFragmentCommandEngine,
};
pub use interaction_editing_core::core::editing::{
    commands::editor_command_table::{EditingCommandType, EditingTriState, EditorCommandSource},
    editing_event_dispatch::EditorCommandError,
};
use interaction_editing_core::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
};
use interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef;
pub use list_commands::{IListCommandEngine, ListCommandContext, ListCommandEngine};
pub use move_commands::{IMoveCommandEngine, MoveCommandContext, MoveCommandEngine};
pub use selection_commands::{
    ISelectionCommandEngine, SelectionCommandContext, SelectionCommandEngine,
};
pub use style_commands::{IStyleCommandEngine, StyleCommandContext, StyleCommandEngine};

pub struct EditorCommandEngine {
    clipboard: Box<dyn IClipboardCommandEngine>,
    style: Box<dyn IStyleCommandEngine>,
    list: Box<dyn IListCommandEngine>,
    format: Box<dyn IFormatCommandEngine>,
    fragment: Box<dyn IFragmentCommandEngine>,
    movement: Box<dyn IMoveCommandEngine>,
    selection: Box<dyn ISelectionCommandEngine>,
    deletion: Box<dyn IDeleteCommandEngine>,
}

impl EditorCommandEngine {
    pub fn new(
        clipboard: Box<dyn IClipboardCommandEngine>,
        style: Box<dyn IStyleCommandEngine>,
        list: Box<dyn IListCommandEngine>,
        format: Box<dyn IFormatCommandEngine>,
        fragment: Box<dyn IFragmentCommandEngine>,
        movement: Box<dyn IMoveCommandEngine>,
        selection: Box<dyn ISelectionCommandEngine>,
        deletion: Box<dyn IDeleteCommandEngine>,
    ) -> Self {
        Self {
            clipboard,
            style,
            list,
            format,
            fragment,
            movement,
            selection,
            deletion,
        }
    }
}

impl Default for EditorCommandEngine {
    fn default() -> Self {
        Self::new(
            Box::new(ClipboardCommandEngine),
            Box::new(StyleCommandEngine),
            Box::new(ListCommandEngine),
            Box::new(FormatCommandEngine),
            Box::new(FragmentCommandEngine),
            Box::new(MoveCommandEngine),
            Box::new(SelectionCommandEngine),
            Box::new(DeleteCommandEngine),
        )
    }
}

/// A single resolved command. Only a binding interpreted from a key has
/// a triggering event. A nested DOM command never inherits one.
pub struct EditorCommandContext<'a> {
    pub command: EditingCommandType,
    pub source: EditorCommandSource,
    pub triggering_event: Option<&'a KeyboardEventRef>,
    dispatch: &'a dyn EditingEventDispatch,
}

impl<'a> EditorCommandContext<'a> {
    pub fn new(
        dispatch: &'a dyn EditingEventDispatch,
        command: EditingCommandType,
        source: EditorCommandSource,
        triggering_event: Option<&'a KeyboardEventRef>,
    ) -> Self {
        Self {
            dispatch,
            command,
            source,
            triggering_event,
        }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.dispatch.Document()
    }
}

// Kept: embedders choose one implementation for Document queries, execution,
// widget bindings and keyboard fallback (editor_command.cc:2096-2198).
pub trait IEditorCommandEngine: 'static {
    fn IsSupported(&self, ctx: &EditorCommandContext<'_>) -> bool;
    fn IsEnabled(&self, ctx: &EditorCommandContext<'_>) -> Result<bool, EditorCommandError>;
    fn State(&self, ctx: &EditorCommandContext<'_>) -> Result<EditingTriState, EditorCommandError>;
    fn Value(&self, ctx: &EditorCommandContext<'_>) -> Result<String, EditorCommandError>;
    fn Execute(
        &self,
        ctx: &EditorCommandContext<'_>,
        value: &str,
    ) -> Result<bool, EditorCommandError>;
}
