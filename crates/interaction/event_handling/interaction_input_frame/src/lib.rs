//! Retained LocalFrame input state and the synchronous Blink frame operations.
//! A device borrows these owners for a turn. No widget or default device
//! implementation is constructed here.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod core;
pub mod event_handling_unit;
pub mod node_removal;

use core::input::event_handler::{EventHandler, EventHandlerTurn};

/// A borrowed frame and its current script/listener scope. No retained
/// reference to the dispatch registry crosses a call or document commit.
pub struct InputFrame<'call, 'scope> {
    pub handler: &'call EventHandler,
    pub turn: &'call dyn EventHandlerTurn<'scope>,
}
