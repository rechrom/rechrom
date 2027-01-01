//! Chromium widget gesture detection. The widget owns timing and touch ACKs.
//! The filtered provider consumes DIP samples and generates source gestures.
#![allow(non_snake_case)]

use interaction_input::base::time::time::TimeTicks;
use interaction_input::host::input_event::{TouchArbitrationChange, WebGestureEvent};
use interaction_input::host::input_preferences::ScrollPreferences;
use interaction_input::platform::widget::input::{
    frame_aligned_input_queue::TouchDisposition,
    gesture_detection::{GestureTouchInput, IGestureDetectionEngine},
};
use interaction_input::public::common::input::{
    web_input_event::Type, web_touch_event::WebTouchEvent,
};
use interaction_input::ui::events::gesture_detection::filtered_gesture_provider::{
    FilteredGestureProvider, GestureTouchActionFilterHandle,
};

#[derive(Default)]
pub struct GestureDetectionEngine {
    provider: FilteredGestureProvider,
}

impl IGestureDetectionEngine for GestureDetectionEngine {
    fn BindWidget(&mut self, scroll: ScrollPreferences) -> GestureTouchActionFilterHandle {
        self.provider.BindWidget(scroll);
        self.provider.TouchActionFilterHandle()
    }

    fn SetDisplaySize(&mut self, width: i32, height: i32) {
        self.provider.SetDisplaySize(width, height);
    }

    fn TouchArbitrationChanged(&mut self, change: TouchArbitrationChange) {
        self.provider.TouchArbitrationChanged(change);
    }

    fn OnTouchEvent(&mut self, input: GestureTouchInput<'_>) -> bool {
        let raw = input.event;
        let scale = input.widget_scale;
        let in_dips = |event: &WebTouchEvent| {
            let mut dip = event.FlattenTransform();
            for point in &mut dip.touches[..dip.touches_length] {
                let mut position = *point.pointer_properties.PositionInWidget();
                position.ScaleUniform(1. / scale);
                point.pointer_properties.SetPositionInWidget(position);
                point.radius_x /= scale;
                point.radius_y /= scale;
            }
            dip
        };
        if raw.GetType() == Type::kTouchMove {
            for point in input.Coalesced() {
                if point.TimeStamp() < raw.TimeStamp()
                    || point
                        .sample_time
                        .zip(raw.sample_time)
                        .is_some_and(|(a, b)| a < b)
                {
                    self.provider.AddHistoricalMovement(&in_dips(point));
                }
            }
        }
        self.provider
            .OnTouchEvent(&in_dips(raw))
            .moved_beyond_slop_region
    }

    fn OnTouchEventAck(&mut self, ack: TouchDisposition) -> Vec<WebGestureEvent> {
        self.provider.OnTouchEventAckWithLatency(
            ack.unique_touch_event_id,
            ack.consumed,
            ack.consumed,
            ack.Latency(),
        )
    }

    fn TakePendingFlingCancel(&mut self) -> Option<WebGestureEvent> {
        self.provider.TakePendingFlingCancel()
    }

    fn NextDeadline(&self) -> Option<TimeTicks> {
        self.provider.NextDeadline()
    }

    fn OnTimeout(&mut self, now: TimeTicks) -> Vec<WebGestureEvent> {
        self.provider.OnTimeout(now)
    }

    fn ResetDetection(&mut self, now: TimeTicks) -> Vec<WebGestureEvent> {
        self.provider.ResetDetection(now)
    }

    fn ResetForDocumentCommit(&mut self) {
        self.provider.ResetForDocumentCommit()
    }
}

#[cfg(test)]
mod tests;
