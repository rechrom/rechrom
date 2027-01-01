//! Widget delivery for gestures already routed to the document. The frame
//! lends one adjusted target to both the highlight and DOM dispatch.
#![allow(non_snake_case)]

mod web_frame_widget_impl;
pub use web_frame_widget_impl::GestureInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_gesture_event::WebGestureEvent;

use interaction_input_frame::{
    core::events::web_input_event_conversion::LocalFrameRootView, InputFrame,
};

/// Gesture targeting, highlight and dispatch share a single adjusted hit.
pub struct GestureInput<'a, 'scope> {
    pub event: WebGestureEvent,
    pub frame: InputFrame<'a, 'scope>,
    pub view: &'a LocalFrameRootView,
    pub highlight: &'a dyn Fn(Option<u64>),
    pub fade: &'a dyn Fn(),
}

// Kept: WebFrameWidgetImpl::HandleGestureEvent (web_frame_widget_impl.cc:1274-1408).
// GestureInputEngine owns targeting and dispatch of document gestures.
pub trait IGestureInputEngine: 'static {
    fn HandleInput(&self, input: GestureInput<'_, '_>) -> WebInputEventResult;
}
