//! Widget-side touch recognition, before Blink's main-thread event queue.
use super::frame_aligned_input_queue::TouchDisposition;
use crate::base::time::time::TimeTicks;
use crate::host::input_event::{TouchArbitrationChange, WebGestureEvent};
use crate::host::input_preferences::ScrollPreferences;
use crate::public::common::input::web_input_event::WebInputEventPayload;
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::ui::events::gesture_detection::filtered_gesture_provider::GestureTouchActionFilterHandle;

/// Original widget coordinates. Only real samples travel to the detector.
/// Predicted samples stay with the dispatch packet.
pub struct GestureTouchInput<'a> {
    pub event: &'a WebTouchEvent,
    pub widget_scale: f32,
    pub(super) coalesced: &'a [Box<dyn WebInputEventPayload>],
}

impl GestureTouchInput<'_> {
    pub fn Coalesced(&self) -> impl Iterator<Item = &WebTouchEvent> {
        self.coalesced
            .iter()
            .filter_map(|sample| sample.AsAny().downcast_ref())
    }
}

// Kept: ui/events/gesture_detection/filtered_gesture_provider.h:25-126.
// A widget can accept raw touch without synthesizing gestures. Calls are
// serialized with document commit. Return events for delivery outside the lock.
pub trait IGestureDetectionEngine: Send + 'static {
    /// Called once before admission. The compositor uses the same action filter.
    fn BindWidget(&mut self, scroll: ScrollPreferences) -> GestureTouchActionFilterHandle;
    fn SetDisplaySize(&mut self, width: i32, height: i32);
    fn TouchArbitrationChanged(&mut self, change: TouchArbitrationChange);
    /// Whether this sequence has moved beyond its slop region.
    fn OnTouchEvent(&mut self, input: GestureTouchInput<'_>) -> bool;
    fn OnTouchEventAck(&mut self, ack: TouchDisposition) -> Vec<WebGestureEvent>;
    fn TakePendingFlingCancel(&mut self) -> Option<WebGestureEvent>;
    fn NextDeadline(&self) -> Option<TimeTicks>;
    fn OnTimeout(&mut self, now: TimeTicks) -> Vec<WebGestureEvent>;
    fn ResetDetection(&mut self, now: TimeTicks) -> Vec<WebGestureEvent>;
    /// Drop old-client packets without generating cancellation for the new client.
    fn ResetForDocumentCommit(&mut self);
}
