//! A widget supplies one wheel policy for all frames in a turn. Each frame
//! lends the policy its own retained target and the original widget event.
#![allow(non_snake_case)]

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
pub use interaction_scrolling::core::input::mouse_wheel_event_manager::WheelInput;

mod mouse_wheel_event_manager;
pub use mouse_wheel_event_manager::WheelInputEngine;

// Kept: mouse_wheel_event_manager.cc:41-125. Both the full widget and
// wheel-only installations select a policy for the whole target chain.
pub trait IWheelInputEngine: 'static {
    fn HandleInput(&self, input: &WheelInput<'_>) -> WebInputEventResult;
}
