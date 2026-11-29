//! EventHandler's registry leaf for the source EventHandler binding. The
//! timers are core `EventHandlerTimer`s owned by the frame's EventHandlingUnit
//! entry; ScrollManager and the wheel manager are the frame's scroll owners.
//! Chromium: event_handler.cc:273-302,327-342,2384-2403.
use crate::core::input::event_handler::EventHandlerRegistry;

pub use crate::core::input::event_handler::{
    EventHandlerTaskRunner, EventHandlerTimerKind, EventHandlerTimerTask,
};

// The translated registry is an identity-only port; listener and path state
// remain in the existing PageDispatchState, rather than another registry.
impl EventHandlerRegistry for crate::event_dispatch_unit::dispatcher::PageDispatchState {}
