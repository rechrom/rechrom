//! The pointer part of WidgetBaseInputHandler. A touch packet remains the
//! current input while the widget delivers one pointer per changed contact.
#![allow(non_snake_case)]

mod routing;
mod widget_base_input_handler;
pub use widget_base_input_handler::PointerInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::{
    platform::widget::input::frame_aligned_input_queue::BorrowedInputPacket,
    public::common::input::web_pointer_event::WebPointerEvent,
};

pub use interaction_input_frame::core::events::web_input_event_conversion::PointerPacket;

use interaction_input_frame::{
    core::events::web_input_event_conversion::LocalFrameRootView, InputFrame,
};

/// Each changed contact notifies the widget before reading its live view.
pub struct PointerInput<'a, 'scope> {
    pub frame: InputFrame<'a, 'scope>,
    pub notify: &'a dyn Fn(&WebPointerEvent),
    pub view: &'a dyn Fn() -> Option<LocalFrameRootView>,
}

// Kept: platform/widget/input/widget_base_input_handler.cc:48-88,199-233.
// A widget can supply its own pointer or touch packet delivery.
pub trait IPointerInputEngine: 'static {
    fn HandleInput(
        &self,
        packet: BorrowedInputPacket<'_>,
        input: &PointerInput<'_, '_>,
    ) -> Result<WebInputEventResult, &'static str>;
}
