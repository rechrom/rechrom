//! EventHandler's manager members as core/input names them
//! (event_handler.h:424-461). Their bodies still run on the frame's facade
//! dispatcher; they move below the facade with the crate split (C8b (d)).
pub use super::page_event_dispatcher::event_handler_pointer::FramePointerEventManager;
pub use super::page_event_dispatcher::gesture_input::event_handler_managers::{
    FrameGestureManager, FrameGestureTargeting, FrameMouseEventManager, FrameSelectionController,
};
pub use super::page_keyboard_event_manager::FrameKeyboardEventManager;
