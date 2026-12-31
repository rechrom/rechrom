//! The pointer part of WidgetBaseInputHandler. A touch packet remains the
//! current input while the widget delivers one pointer per changed contact.
#![allow(non_snake_case)]

mod widget_base_input_handler;
pub use widget_base_input_handler::PointerInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::{
    platform::widget::input::frame_aligned_input_queue::BorrowedInputPacket,
    public::common::input::web_pointer_event::WebPointerEvent,
};

/// WidgetEventHandler transforms these values in place. The queue keeps the
/// original packet, its timestamps and its latency owner.
pub struct PointerPacket {
    pub event: WebPointerEvent,
    pub coalesced: Vec<WebPointerEvent>,
    pub predicted: Vec<WebPointerEvent>,
}

// Kept: the widget supplies the handler and the current frame view on
// each call (widget_base_input_handler.cc:199-233, widget_event_handler.cc:206-218).
pub trait IPointerInputClient {
    /// None ends delivery when the widget has lost its view.
    fn HandlePointerEvent(&self, packet: PointerPacket) -> Option<WebInputEventResult>;
    fn DispatchBufferedTouchEvents(&self) -> WebInputEventResult;
}

// Kept: platform/widget/input/widget_base_input_handler.cc:48-88,199-233.
// A widget can supply its own pointer or touch packet delivery.
pub trait IPointerInputEngine: 'static {
    fn HandleInput(
        &self,
        packet: BorrowedInputPacket<'_>,
        client: &dyn IPointerInputClient,
    ) -> Result<WebInputEventResult, &'static str>;
}
