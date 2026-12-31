//! Widget mouse dispatch. The widget lends its live EventHandler for one
//! packet, including the context menu that may follow a button event.
#![allow(non_snake_case)]

mod widget_event_handler;
pub use widget_event_handler::MouseInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

/// All three use the same root-frame transform. Only moves carry samples.
pub struct MousePacket {
    pub event: WebMouseEvent,
    pub coalesced: Vec<WebMouseEvent>,
    pub predicted: Vec<WebMouseEvent>,
}

pub struct MouseContextMenuSettings {
    pub show_on_mouse_up: bool,
    pub control_click: bool,
}

// Kept: WidgetEventHandler dispatches to the local root's EventHandler.
// web_frame_widget_impl.cc:1189-1271 reads the live root again after script.
pub trait IMouseInputClient {
    fn HandleMouseMoveEvent(
        &self,
        event: &WebMouseEvent,
        coalesced: &[WebMouseEvent],
        predicted: &[WebMouseEvent],
    );
    fn HandleMouseLeaveEvent(&self, event: &WebMouseEvent);
    fn HandleMousePressEvent(&self, event: &WebMouseEvent);
    fn HandleMouseReleaseEvent(&self, event: &WebMouseEvent) -> WebInputEventResult;
    fn SendContextMenuEvent(&self, event: &WebMouseEvent) -> WebInputEventResult;
    /// A listener may have detached the widget during press or release.
    fn ContextMenuSettings(&self) -> Option<MouseContextMenuSettings>;
    fn SendContextMenuEventToTargetFrame(&self, event: &WebMouseEvent);
}

// Kept: widget_event_handler.cc:57-86 and web_frame_widget_impl.cc:1189-1271.
// The widget selects mouse dispatch independently of touch delivery.
pub trait IMouseInputEngine: 'static {
    fn HandleInput(
        &self,
        packet: MousePacket,
        client: &dyn IMouseInputClient,
    ) -> WebInputEventResult;
}
