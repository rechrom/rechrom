//! Widget mouse dispatch. The widget lends its live EventHandler for one
//! packet, including the context menu that may follow a button event.
#![allow(non_snake_case)]

mod widget_event_handler;
pub use widget_event_handler::MouseInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

use interaction_input::platform::widget::input::frame_aligned_input_queue::BorrowedInputPacket;
use interaction_input_frame::{
    core::events::web_input_event_conversion::LocalFrameRootView, InputFrame,
};

/// A post-layout move is already in frame coordinates. It carries no
/// platform samples and must not undergo a second root transform.
pub enum MouseInput<'a> {
    Widget {
        event: WebMouseEvent,
        packet: BorrowedInputPacket<'a>,
        view: &'a dyn Fn() -> Option<LocalFrameRootView>,
        control_click: bool,
    },
    Hover(&'a WebMouseEvent),
}

// Kept: WidgetEventHandler (widget_event_handler.cc:57-86) delegates mouse
// packets and post-layout moves to the installed MouseInputEngine.
pub trait IMouseInputEngine: 'static {
    fn HandleInput(
        &self,
        input: MouseInput<'_>,
        frame: InputFrame<'_, '_>,
    ) -> Result<WebInputEventResult, &'static str>;
}
