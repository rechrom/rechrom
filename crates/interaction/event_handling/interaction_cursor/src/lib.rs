//! Blink cursor selection for one resolved hit in its target frame.
//! The widget owns delivery and the frame keeps its input state.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod event_handler_cursor;
pub mod event_handler_cursor_owners;

pub use event_handler_cursor::{
    Cursor, CursorEngine, CursorInput, CursorSelection, CursorType, ICursorEngine,
};
pub use interaction_input::platform::widget::input::widget_update::{
    WidgetUpdateRegistration as CursorUpdateRegistration,
    WidgetUpdateRegistry as CursorUpdateRegistry,
};

/// A scheduled refresh queries from the local root. Mouse input already
/// has a hit and calls SelectCursor directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorRefresh {
    Lifecycle { force: bool },
    Timer,
}
