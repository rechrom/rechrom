//! The facade implementations of the frame interfaces EventHandler's manager
//! members are constructed over (core/input/event_handler_managers.rs:
//! `PointerEventManagerFrame`, `KeyboardEventManagerFrame`,
//! `MouseEventManagerFrame`, `SelectionControllerFrame`,
//! `GestureManagerFrame`) and of EventHandler's frame leaves: the pointer
//! and gesture ports, the gesture/mouse defaults, mouse selection and drag.
//! They are lent for one member call over the frame's facade dispatcher
//! (`EventDispatcher`), whose items they name through this module; the
//! managers' algorithms run in core/input.

pub(crate) use crate::event_dispatch_unit::dispatcher::*;

pub mod event_handler_frame_services;
pub mod gesture_input;
pub mod gesture_mouse_defaults;
pub mod gesture_selection;
pub mod mouse_drag;
pub mod mouse_frame_services;
pub mod mouse_selection;
pub mod mouse_selection_services;
pub mod pointer_input;
