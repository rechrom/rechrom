//! The bodies of EventHandler's manager operations (core/input/
//! event_handler_managers.rs `*Dispatch`) and of the frame services they
//! bind: pointer and gesture input, the gesture/mouse defaults, mouse
//! selection and drag, and EventHandler's frame leaves. They still run on the
//! frame's facade dispatcher (`EventDispatcher`), whose items they name
//! through this module; each moves into its core/input member once the
//! dispatcher services it uses are below the facade.

pub(crate) use crate::event_dispatch_unit::dispatcher::*;

pub mod event_handler_frame_services;
pub mod event_handler_pointer;
pub mod gesture_input;
pub mod gesture_mouse_defaults;
pub mod gesture_selection;
pub mod mouse_drag;
pub mod mouse_frame_services;
pub mod mouse_selection;
pub mod mouse_selection_services;
pub mod pointer_input;
