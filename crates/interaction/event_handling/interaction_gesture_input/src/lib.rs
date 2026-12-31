//! Widget delivery for gestures already routed to the document. The frame
//! lends one adjusted target to both the highlight and DOM dispatch.
#![allow(non_snake_case)]

mod web_frame_widget_impl;
pub use web_frame_widget_impl::GestureInputEngine;

use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_gesture_event::WebGestureEvent;

// Kept: web_frame_widget_impl.cc:1311-1408. The widget holds the live
// GestureEventWithHitTestResults for this call and owns the visual effects.
pub trait IGestureInputTarget {
    fn Event(&self) -> &WebGestureEvent;
    fn EnableTapHighlight(&self);
    fn FadeTapHighlight(&self);
    fn Dispatch(&self) -> WebInputEventResult;
}

// Kept: web_frame_widget_impl.cc:1317-1408. Independently select the
// widget's handling of a press, a tap or a cancellation.
pub trait IGestureInputEngine: 'static {
    fn HandleInput(&self, target: &dyn IGestureInputTarget) -> WebInputEventResult;
}
