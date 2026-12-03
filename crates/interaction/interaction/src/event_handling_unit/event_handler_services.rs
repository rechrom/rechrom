//! EventHandler's registry leaf for the source EventHandler binding. The
//! timers are core `EventHandlerTimer`s owned by the frame's EventHandlingUnit
//! entry; ScrollManager and the wheel manager are the frame's scroll owners.
//! Chromium: event_handler.cc:273-302,327-342,2384-2403.
//! The EventHandler holds the frame's registry (the existing PageDispatchState)
//! by identity only; listener and path state remain in that owner.

pub use crate::core::input::event_handler::{
    EventHandlerTaskRunner, EventHandlerTimerKind, EventHandlerTimerTask,
};
