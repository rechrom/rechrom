// Copyright 2014 The Chromium Authors. BSD-style license.
// Chromium: ui/events/gesture_detection/filtered_gesture_provider.h:25-126;
// filtered_gesture_provider.cc:43-82,132-151.
use super::gesture_provider::GestureProvider;
pub use super::gesture_provider::GestureProviderConfig;
pub use super::touch_action_filter::TouchAction;
use super::touch_action_filter::TouchActionFilter;
use super::touch_disposition_gesture_filter::{GesturePacket, TouchDispositionGestureFilter};
use crate::base::time::time::TimeTicks;
use crate::host::input_event::TouchArbitrationChange;
#[cfg(test)]
use crate::public::common::input::web_gesture_event::GestureDevice;
use crate::public::common::input::web_gesture_event::WebGestureEvent;
use crate::public::common::input::web_input_event::Type;
use crate::public::common::input::web_touch_event::WebTouchEvent;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default)]
pub struct TouchHandlingResult {
    pub succeeded: bool,
    pub moved_beyond_slop_region: bool,
}
/// Single per-widget recognizer and source disposition owner. Call admission
/// once per original touch before coalescing, ACK each original ID, and route
/// returned gestures only after releasing the provider borrow/queue lock.
#[derive(Clone, Default)]
pub struct GestureTouchActionFilterHandle(Arc<Mutex<TouchActionFilter>>);
impl GestureTouchActionFilterHandle {
    pub fn SetTouchAction(&self, action: TouchAction) {
        self.0.lock().unwrap().SetTouchAction(action);
    }
    pub(crate) fn Reset(&self) {
        *self.0.lock().unwrap() = TouchActionFilter::default();
    }
    pub fn FilterGeneratedGesture(&self, event: &mut WebGestureEvent) -> bool {
        self.0.lock().unwrap().Filter(event)
    }
}
pub struct FilteredGestureProvider {
    provider: GestureProvider,
    filter: TouchDispositionGestureFilter,
    action: GestureTouchActionFilterHandle,
    moved_beyond_slop_region: bool,
}
impl Default for FilteredGestureProvider {
    fn default() -> Self {
        Self::new(GestureProviderConfig::default())
    }
}
impl FilteredGestureProvider {
    pub fn new(config: GestureProviderConfig) -> Self {
        Self {
            provider: GestureProvider::new(config),
            filter: TouchDispositionGestureFilter::default(),
            action: GestureTouchActionFilterHandle::default(),
            moved_beyond_slop_region: false,
        }
    }
    /// Apply widget preferences before the first touch, retaining the filter
    /// shared with the compositor for the widget's lifetime.
    pub fn BindWidget(&mut self, scroll: crate::host::input_preferences::ScrollPreferences) {
        self.provider = GestureProvider::new(GestureProviderConfig::ForWidget(scroll));
    }
    /// Called with the target chain's canonical, intersected touch-action before
    /// acknowledging that touch; pending gesture packets remain source ordered.
    pub fn SetTouchAction(&mut self, action: TouchAction) {
        self.action.SetTouchAction(action);
    }
    pub fn SetDisplaySize(&mut self, width: i32, height: i32) {
        self.provider.config.display_size = (width, height);
        self.provider.snap_scroll.SetDisplaySize(width, height);
    }
    pub fn TouchActionFilterHandle(&self) -> GestureTouchActionFilterHandle {
        self.action.clone()
    }
    // ui/events/velocity_tracker/velocity_tracker.cc:359-373. Historical
    // positions feed velocity only. GesturePacket and its ACK belong to the
    // current event, and predicted positions must never enter the tracker.
    pub fn AddHistoricalMovement(&mut self, e: &WebTouchEvent) {
        // A coalesced point is not a separate pan action. Keep it in the
        // original input packet even when this gesture uses delivery cadence.
        if self.provider.scroll_view.is_some() && self.provider.config.velocity_from_deliveries {
            return;
        }
        if self.provider.down.is_some() && e.GetType() == Type::kTouchMove {
            self.provider
                .velocity
                .AddMovement(e, self.provider.scroll_view.is_some());
        }
    }
    // A decision has no sample, DOM disposition or gesture packet of its own.
    // A late pending hint must never interrupt a pan that already started.
    pub fn TouchArbitrationChanged(&mut self, change: TouchArbitrationChange) {
        if change.start_id == 0
            || self.provider.PrimaryTouchId() != change.start_id
            || self.provider.scrolling
        {
            return;
        }
        if let Some(pan) = &mut self.provider.scroll_view {
            pan.set_arbitration(change);
        }
    }

    pub fn OnTouchEvent(&mut self, e: &WebTouchEvent) -> TouchHandlingResult {
        let Some(gestures) = self.provider.OnTouchEvent(e) else {
            return TouchHandlingResult::default();
        };
        if e.IsTouchSequenceStart() {
            self.moved_beyond_slop_region = false;
        }
        self.moved_beyond_slop_region |= self
            .provider
            .scroll_view
            .as_ref()
            .is_some_and(|pan| pan.recognized())
            || gestures
                .iter()
                .any(|g| g.GetType() == Type::kGestureScrollBegin);
        let packet = GesturePacket::FromTouch(
            e,
            self.provider.PrimaryTouchId(),
            gestures,
            self.provider.scroll_view.is_some(),
        );
        self.filter.OnGesturePacket(packet);
        TouchHandlingResult {
            succeeded: true,
            moved_beyond_slop_region: self.moved_beyond_slop_region,
        }
    }
    pub fn TakePendingFlingCancel(&mut self) -> Option<WebGestureEvent> {
        let cancel = self.filter.TakePendingFlingCancel()?;
        // This explicit take runs on down only while the compositor
        // is still decelerating. A queued DOM cancel alone is not a catch.
        if let Some(pan) = &mut self.provider.scroll_view {
            pan.request_begin();
        }
        Some(cancel)
    }
    pub fn OnTouchEventAck(
        &mut self,
        id: u32,
        consumed: bool,
        blocking: bool,
    ) -> Vec<WebGestureEvent> {
        self.OnTouchEventAckWithLatency(id, consumed, blocking, None)
    }
    pub fn OnTouchEventAckWithLatency(
        &mut self,
        id: u32,
        consumed: bool,
        blocking: bool,
        latency: Option<crate::ui::events::event_latency_metadata::EventLatencyMetadata>,
    ) -> Vec<WebGestureEvent> {
        let events = self.filter.OnTouchEventAck(id, consumed, blocking, latency);
        self.ApplyTouchAction(events)
    }
    /// Chromium places TouchActionFilter after the browser FlingController;
    /// generated fling scroll updates reuse this same retained filter owner.
    pub fn FilterGeneratedGesture(&mut self, event: &mut WebGestureEvent) -> bool {
        self.action.FilterGeneratedGesture(event)
    }
    pub fn OnTimeout(&mut self, now: TimeTicks) -> Vec<WebGestureEvent> {
        let mut result = Vec::new();
        for event in self.provider.OnTimeout(now) {
            let packet = GesturePacket::FromTouchTimeout(event);
            result.extend(self.filter.OnGesturePacket(packet));
        }
        self.ApplyTouchAction(result)
    }
    // Source filtered_gesture_provider.cc:78-87,122-132. Reset-generated
    // gestures occur outside touch admission and use timeout packet ordering.
    pub fn ResetDetection(&mut self, now: TimeTicks) -> Vec<WebGestureEvent> {
        let mut result = Vec::new();
        for event in self.provider.ResetDetection(now) {
            result.extend(
                self.filter
                    .OnGesturePacket(GesturePacket::FromTouchTimeout(event)),
            );
        }
        self.ApplyTouchAction(result)
    }
    pub fn ResetGestureHandlingState(&mut self) {
        self.filter.ResetGestureHandlingState();
    }
    /// Document-client detach is the lifetime boundary of the detector and
    /// its outstanding disposition packets. Unlike ResetDetection (which
    /// sends CANCEL to the still-attached client), no old-client gestures may
    /// be delivered here. Keep the injected touch-action handle's identity.
    pub fn ResetForDocumentCommit(&mut self) {
        self.provider = GestureProvider::new(self.provider.config.clone());
        self.filter = TouchDispositionGestureFilter::default();
        self.action.Reset();
        self.moved_beyond_slop_region = false;
    }
    pub fn NextDeadline(&self) -> Option<TimeTicks> {
        self.provider.NextDeadline()
    }
    fn ApplyTouchAction(&mut self, events: Vec<WebGestureEvent>) -> Vec<WebGestureEvent> {
        events
            .into_iter()
            .filter_map(|mut event| {
                (!self.action.FilterGeneratedGesture(&mut event)).then_some(event)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::common::input::web_touch_point::TouchState;
    fn touch(kind: Type, id: u32, time: i64, x: f32) -> WebTouchEvent {
        let mut e = WebTouchEvent::new(kind, 0, TimeTicks::FromInternalValue(time));
        e.unique_touch_event_id = id;
        e.touches_length = 1;
        let p = &mut e.touches[0];
        p.state = match kind {
            Type::kTouchStart => TouchState::kStatePressed,
            Type::kTouchEnd => TouchState::kStateReleased,
            _ => TouchState::kStateMoved,
        };
        p.pointer_properties.id = 7;
        p.pointer_properties.SetPositionInWidgetXY(x, 20.);
        p.radius_x = 5.;
        p.radius_y = 5.;
        e
    }
    #[test]
    fn vertical_drag_and_fling_over_a_horizontal_scroller_keep_the_same_axis() {
        let mut provider = FilteredGestureProvider::default();
        let mut events = Vec::new();
        for n in 0..=8 {
            let kind = match n {
                0 => Type::kTouchStart,
                8 => Type::kTouchEnd,
                _ => Type::kTouchMove,
            };
            let step = n.min(7) as f32;
            let mut event = touch(kind, n + 1, 1_000_000 + i64::from(n) * 12_000, 205. - step);
            event.touches[0]
                .pointer_properties
                .SetPositionInWidgetXY(205. - step, 585. - step * 34.);
            assert!(provider.OnTouchEvent(&event).succeeded);
            events.extend(provider.OnTouchEventAck(n + 1, false, true));
        }
        let begin = events
            .iter()
            .find(|g| g.GetType() == Type::kGestureScrollBegin)
            .unwrap();
        assert_eq!(begin.data.scroll_begin.delta_x_hint, 0.);
        assert!(begin.data.scroll_begin.delta_y_hint < 0.);
        let updates: Vec<_> = events
            .iter()
            .filter(|g| g.GetType() == Type::kGestureScrollUpdate)
            .collect();
        assert_eq!(updates.len(), 7);
        for update in updates {
            let data = &update.data.scroll_update;
            assert_eq!(data.delta_x, 0.);
            assert!(data.delta_x_unconstrained < 0.);
            assert_eq!(data.delta_y, data.delta_y_unconstrained);
        }
        let fling = events.last().unwrap();
        assert_eq!(fling.GetType(), Type::kGestureFlingStart);
        assert_eq!(fling.data.fling_start.velocity_x, 0.);
        assert!(fling.data.fling_start.velocity_y < -2000.);
    }

    #[test]
    fn widget_uses_shared_touch_slop_and_caps_fling_velocity() {
        let mut provider = FilteredGestureProvider::new(GestureProviderConfig::ForWidget(
            Default::default(),
        ));
        // Cross 10 DIP on the first move. Sustain 30,000 DIP/s over all
        // three intervals used to estimate release velocity.
        let mut events = Vec::new();
        for (kind, id, time, x) in [
            (Type::kTouchStart, 1, 1_000_000, 10.),
            (Type::kTouchMove, 2, 1_006_000, 22.),
            (Type::kTouchMove, 3, 1_016_000, 322.),
            (Type::kTouchMove, 4, 1_026_000, 622.),
            (Type::kTouchMove, 5, 1_036_000, 922.),
            (Type::kTouchEnd, 6, 1_039_000, 922.),
        ] {
            assert!(provider.OnTouchEvent(&touch(kind, id, time, x)).succeeded);
            events.extend(provider.OnTouchEventAck(id, false, true));
        }
        let begin = events
            .iter()
            .find(|g| g.GetType() == Type::kGestureScrollBegin)
            .unwrap();
        assert_eq!(begin.unique_touch_event_id, 2);
        let fling = events.last().unwrap();
        assert_eq!(fling.GetType(), Type::kGestureFlingStart);
        assert_eq!(fling.data.fling_start.velocity_x, 17_000.);
    }

    #[test]
    fn fling_weights_the_last_three_intervals_and_ignores_a_paused_release() {
        let release = |delay: i64| {
            let mut provider = FilteredGestureProvider::default();
            // Ignore the first interval. The last three have velocities of
            // 2000, 1000 and 100 DIP/s, sampled at unequal intervals.
            for (kind, id, time, x) in [
                (Type::kTouchStart, 1, 1_000_000, 0.),
                (Type::kTouchMove, 2, 1_010_000, 40.),
                (Type::kTouchMove, 3, 1_020_000, 60.),
                (Type::kTouchMove, 4, 1_040_000, 80.),
                (Type::kTouchMove, 5, 1_050_000, 81.),
            ] {
                provider.OnTouchEvent(&touch(kind, id, time, x));
                provider.OnTouchEventAck(id, false, true);
            }
            provider.OnTouchEvent(&touch(Type::kTouchEnd, 6, 1_050_000 + delay, 81.));
            provider.OnTouchEventAck(6, false, true).pop().unwrap()
        };
        let fling = release(5_000);
        assert_eq!(fling.GetType(), Type::kGestureFlingStart);
        assert_eq!(fling.data.fling_start.velocity_x, 1555.);
        assert_eq!(release(50_000).GetType(), Type::kGestureScrollEnd);
    }

    #[test]
    fn brake_waits_for_the_previous_release_but_not_the_new_touch_ack() {
        let mut provider = FilteredGestureProvider::default();
        for (kind, id, time, x) in [
            (Type::kTouchStart, 1, 1_000_000, 0.),
            (Type::kTouchMove, 2, 1_010_000, 40.),
            (Type::kTouchMove, 3, 1_020_000, 60.),
        ] {
            provider.OnTouchEvent(&touch(kind, id, time, x));
            provider.OnTouchEventAck(id, false, true);
        }
        provider.OnTouchEvent(&touch(Type::kTouchEnd, 4, 1_025_000, 60.));
        provider.OnTouchEvent(&touch(Type::kTouchStart, 5, 1_045_000, 20.));
        assert!(provider.TakePendingFlingCancel().is_none());
        let events = provider.OnTouchEventAck(4, false, true);
        assert_eq!(
            events
                .iter()
                .map(|e| (e.GetType(), e.unique_touch_event_id))
                .collect::<Vec<_>>(),
            [
                (Type::kGestureFlingStart, 4),
                (Type::kGestureFlingCancel, 5)
            ]
        );
        assert!(provider.OnTouchEventAck(5, true, true).is_empty());
    }

    #[test]
    fn admission_ack_and_timeout_keep_source_order_and_identity() {
        let mut p = FilteredGestureProvider::default();
        let down = touch(Type::kTouchStart, 11, 1_000_000, 10.);
        let moved = touch(Type::kTouchMove, 12, 1_020_000, 40.);
        assert!(p.OnTouchEvent(&down).succeeded);
        assert!(p.OnTouchEvent(&moved).moved_beyond_slop_region);
        assert!(p.OnTouchEventAck(12, false, true).is_empty());
        let events = p.OnTouchEventAck(11, false, true);
        assert_eq!(
            events.iter().map(|e| e.GetType()).collect::<Vec<_>>(),
            vec![
                Type::kGestureTapDown,
                Type::kGestureTapCancel,
                Type::kGestureScrollBegin,
                Type::kGestureScrollUpdate
            ]
        );
        let update = events.last().unwrap();
        assert_eq!(
            (
                update.primary_unique_touch_event_id,
                update.unique_touch_event_id
            ),
            (11, 12)
        );
        assert_eq!(update.TimeStamp(), moved.TimeStamp());
        assert_eq!(update.data.scroll_update.delta_x, 15.);
        assert!(p.NextDeadline().is_none());

        let mut p = FilteredGestureProvider::default();
        p.OnTouchEvent(&down);
        assert!(
            p.OnTimeout(TimeTicks::FromInternalValue(1_650_000))
                .is_empty()
        );
        let events = p.OnTouchEventAck(11, false, true);
        assert_eq!(
            events.iter().map(|e| e.GetType()).collect::<Vec<_>>(),
            vec![
                Type::kGestureTapDown,
                Type::kGestureShowPress,
                Type::kGestureShortPress,
                Type::kGestureLongPress
            ]
        );
        assert!(events.iter().all(|e| e.unique_touch_event_id == 11));

        // Navigation must cancel an armed press without replacing the action
        // owner already injected into the independent impl fling sequence.
        let mut p = FilteredGestureProvider::default();
        p.OnTouchEvent(&down);
        p.OnTouchEventAck(11, false, false);
        p.SetTouchAction(TouchAction::kNone);
        let action = p.TouchActionFilterHandle();
        p.ResetDetection(TimeTicks::FromInternalValue(1_050_000));
        assert!(p.NextDeadline().is_none());
        assert!(
            p.OnTimeout(TimeTicks::FromInternalValue(2_000_000))
                .is_empty()
        );
        let mut begin = WebGestureEvent::new(
            Type::kGestureScrollBegin,
            0,
            down.TimeStamp(),
            GestureDevice::kTouchscreen,
        );
        begin.data.scroll_begin.pointer_count = 1;
        begin.data.scroll_begin.delta_y_hint = 1.;
        assert!(action.FilterGeneratedGesture(&mut begin));
    }
    #[test]
    fn consumed_start_and_touch_action_suppress_only_the_source_gestures() {
        let down = touch(Type::kTouchStart, 11, 1_000_000, 10.);
        let moved = touch(Type::kTouchMove, 12, 1_020_000, 40.);
        let up = touch(Type::kTouchEnd, 13, 1_030_000, 40.);
        let mut p = FilteredGestureProvider::default();
        for e in [&down, &moved, &up] {
            assert!(p.OnTouchEvent(e).succeeded);
        }
        assert!(p.OnTouchEventAck(11, true, true).is_empty());
        assert!(p.OnTouchEventAck(12, false, true).is_empty());
        assert!(p.OnTouchEventAck(13, false, true).is_empty());
        let mut p = FilteredGestureProvider::default();
        p.SetTouchAction(TouchAction::kPanY);
        p.OnTouchEvent(&down);
        p.OnTouchEventAck(11, false, true);
        p.OnTouchEvent(&moved);
        let events = p.OnTouchEventAck(12, false, true);
        assert_eq!(
            events.iter().map(|e| e.GetType()).collect::<Vec<_>>(),
            vec![Type::kGestureTapCancel]
        );
    }
    #[test]
    fn document_detach_drops_pending_ack_and_timeout_but_retains_action_owner() {
        let mut provider = FilteredGestureProvider::default();
        let action = provider.TouchActionFilterHandle();
        provider.SetTouchAction(TouchAction::kNone);
        assert!(
            provider
                .OnTouchEvent(&touch(Type::kTouchStart, 11, 1_000_000, 10.))
                .succeeded
        );
        assert!(
            provider
                .OnTimeout(TimeTicks::FromInternalValue(1_600_000))
                .is_empty()
        );
        provider.ResetForDocumentCommit();
        assert!(Arc::ptr_eq(
            &action.0,
            &provider.TouchActionFilterHandle().0
        ));
        assert!(provider.NextDeadline().is_none());
        assert!(provider.OnTouchEventAck(11, false, true).is_empty());
        assert!(
            provider
                .OnTimeout(TimeTicks::FromInternalValue(2_000_000))
                .is_empty()
        );
        provider.OnTouchEvent(&touch(Type::kTouchStart, 22, 2_000_000, 20.));
        let events = provider.OnTouchEventAck(22, false, true);
        assert_eq!(events.len(), 1);
        assert_eq!(
            (events[0].GetType(), events[0].unique_touch_event_id),
            (Type::kGestureTapDown, 22)
        );
        let mut begin = WebGestureEvent::new(
            Type::kGestureScrollBegin,
            0,
            TimeTicks::FromInternalValue(2_020_000),
            GestureDevice::kTouchscreen,
        );
        begin.data.scroll_begin.pointer_count = 1;
        begin.data.scroll_begin.delta_x_hint = 1.;
        assert!(!action.FilterGeneratedGesture(&mut begin));
    }
}
