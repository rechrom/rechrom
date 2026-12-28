// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Source: components/input/gesture_event_queue.{h,cc}.
// The embedding supplies monotonic deadlines and transports the returned
// dispatches/ACKs. Callback values move with deferred events; no second raw
// input queue or gesture recognizer is owned here.
use super::fling_controller::{Config as FlingConfig, FlingController, FlingControllerOutput};
use crate::{
    base::time::time::TimeTicks,
    host::input_preferences::ScrollPreferences,
    public::{
        common::input::{web_gesture_event::WebGestureEvent, web_input_event::Type},
        mojom::input::input_event_result::{InputEventResultSource, InputEventResultState},
    },
};
use std::collections::VecDeque;

#[derive(Clone, Copy, Default)]
pub struct Config {
    pub fling_config: FlingConfig,
    /// Zero disables debounce, as in GestureEventQueue::Config.
    pub debounce_interval_us: i64,
}

pub struct GestureEventWithCallback<Callback> {
    pub event: WebGestureEvent,
    pub dispatch_callback: Callback,
}
pub struct ForwardedGesture<Callback> {
    /// Platform-neutral identity retained across renderer/main-thread deferral.
    pub dispatch_id: u64,
    pub event: WebGestureEvent,
    pub dispatch_callback: Callback,
}
#[derive(Clone, Debug)]
pub struct GestureEventAck {
    pub dispatch_id: u64,
    pub event: WebGestureEvent,
    pub source: InputEventResultSource,
    pub result: InputEventResultState,
}
struct OutstandingGesture {
    dispatch_id: u64,
    event: WebGestureEvent,
    ack: Option<(InputEventResultSource, InputEventResultState)>,
}
/// Typed client calls preserve their source order on debounce expiration.
pub enum DebounceEffect<Callback> {
    Fling(FlingControllerOutput),
    Forward(ForwardedGesture<Callback>),
    NotDispatched(GestureEventWithCallback<Callback>),
}

pub struct GestureEventQueue<Callback = ()> {
    fling_controller: FlingController,
    fling_config: FlingConfig,
    debounce_interval_us: i64,
    scrolling_in_progress: bool,
    scroll_end_filtered_by_debouncing_deferral_queue: bool,
    debounce_deadline: Option<TimeTicks>,
    debouncing_deferral_queue: VecDeque<GestureEventWithCallback<Callback>>,
    deferred_gesture_queue: VecDeque<GestureEventWithCallback<Callback>>,
    sent_events_awaiting_ack: VecDeque<OutstandingGesture>,
    next_dispatch_id: u64,
    // Dispatch ids are monotonic across cancellations and document changes.
    dispatch_id_before_fling: u64,
}
impl<Callback> Default for GestureEventQueue<Callback> {
    fn default() -> Self {
        Self::new(Config::default())
    }
}
impl<Callback> GestureEventQueue<Callback> {
    pub fn ForWidget(scroll: ScrollPreferences) -> Self {
        Self::new(Config {
            fling_config: FlingConfig {
                deceleration_rate: scroll.fling_deceleration_rate,
                use_scroll_view_gestures: scroll.use_scroll_view_gestures,
                // components/input/input_router_config_helper.cc:32-42.
                touchscreen_tap_suppression: scroll.fling_tap_suppression.map_or_else(
                    Default::default,
                    |timeout| super::tap_suppression_controller::Config {
                        enabled: true,
                        max_cancel_to_down_microseconds: timeout.as_micros() as i64,
                    },
                ),
                ..Default::default()
            },
            ..Default::default()
        })
    }
    pub fn new(config: Config) -> Self {
        Self {
            fling_controller: FlingController::new(config.fling_config),
            fling_config: config.fling_config,
            debounce_interval_us: config.debounce_interval_us,
            scrolling_in_progress: false,
            scroll_end_filtered_by_debouncing_deferral_queue: false,
            debounce_deadline: None,
            debouncing_deferral_queue: VecDeque::new(),
            deferred_gesture_queue: VecDeque::new(),
            sent_events_awaiting_ack: VecDeque::new(),
            next_dispatch_id: 0,
            dispatch_id_before_fling: 0,
        }
    }
    /// Render-widget document replacement retires every old target. Drop the
    /// curve directly: StopFling generates a synthetic WheelEnd, which must
    /// never be dispatched into the replacement document. Keep dispatch ids
    /// monotonic so a late renderer response cannot acknowledge a new event.
    pub fn DocumentDetached(&mut self) -> Vec<GestureEventAck> {
        self.fling_controller = FlingController::new(self.fling_config);
        self.debounce_deadline = None;
        self.scrolling_in_progress = false;
        self.scroll_end_filtered_by_debouncing_deferral_queue = false;
        self.debouncing_deferral_queue.clear();
        self.deferred_gesture_queue.clear();
        self.sent_events_awaiting_ack
            .drain(..)
            .map(|event| {
                let (source, result) = event.ack.unwrap_or((
                    InputEventResultSource::kBrowser,
                    InputEventResultState::kNoConsumerExists,
                ));
                GestureEventAck {
                    dispatch_id: event.dispatch_id,
                    event: event.event,
                    source,
                    result,
                }
            })
            .collect()
    }
    pub fn empty(&self) -> bool {
        self.sent_events_awaiting_ack.is_empty() && self.debouncing_deferral_queue.is_empty()
    }
    pub fn outstanding_count(&self) -> usize {
        self.sent_events_awaiting_ack.len()
    }
    pub fn NextDebounceDeadline(&self) -> Option<TimeTicks> {
        self.debounce_deadline
    }
    pub fn fling_in_progress(&self) -> bool {
        self.fling_controller.fling_in_progress()
    }
    pub fn CurrentFlingVelocity(&self) -> gfx::Vector2dF {
        self.fling_controller.CurrentFlingVelocity()
    }
    pub fn OnWheelEventAck(&mut self, result: InputEventResultState) {
        self.fling_controller.OnWheelEventAck(result);
    }
    pub fn ShouldSuppressMouseDown(&mut self, now: TimeTicks) -> bool {
        self.fling_controller.ShouldSuppressMouseDown(now)
    }
    pub fn ShouldSuppressMouseUp(&self) -> bool {
        self.fling_controller.ShouldSuppressMouseUp()
    }
    pub fn StopFling(&mut self, now: TimeTicks) -> FlingControllerOutput {
        self.fling_controller.StopFling(now)
    }
    /// The curve may have handed off to elasticity before this down. Use
    /// the same tap suppression without synthesizing a second ScrollEnd.
    pub fn TouchReturnInterrupted(&mut self, sample: TimeTicks) {
        self.fling_controller.ContactStoppedMotion(sample);
    }
    pub fn TouchPanEnded(&mut self, id: u32, travel: [Option<f64>; 2], stretched: bool) {
        self.fling_controller.TouchPanEnded(id, travel, stretched);
    }
    /// The compositor latched a different scroll node for this contact.
    pub fn ResetTouchFlingGain(&mut self) {
        self.fling_controller.ResetTouchFlingGain();
    }
    /// Observe the display during drag and advance any active fling in one
    /// operation. The display stamp belongs only to this update.
    pub fn ProgressFlingOnFrame(
        &mut self,
        now: TimeTicks,
        frame: &foundation::begin_frame::BeginFrameArgs,
        animation_tick: bool,
    ) -> FlingControllerOutput {
        self.fling_controller.progress(now, None, Some((frame, animation_tick)))
    }
    pub fn ProgressFling(
        &mut self,
        now: TimeTicks,
        first_frame: Option<TimeTicks>,
    ) -> FlingControllerOutput {
        self.fling_controller.ProgressFling(now, first_frame)
    }
    pub fn PassToFlingController(
        &mut self,
        event: &WebGestureEvent,
        now: TimeTicks,
        viewport_empty: bool,
    ) -> FlingControllerOutput {
        if event.GetType() == Type::kGestureFlingStart {
            self.dispatch_id_before_fling = self.next_dispatch_id;
        }
        self.fling_controller
            .ObserveAndMaybeConsumeGestureEvent(event, now, viewport_empty)
    }
    // InputHandlerProxy.cc:497-548 can hold the original dispatch until
    // main-thread hit testing completes. Its elastic handoff must end only
    // the fling that generated the update, even when multiple gestures drain
    // together. Compare on the input owner before generating ScrollEnd.
    pub fn OnTouchFlingTransferred(
        &mut self,
        dispatch_id: u64,
        now: TimeTicks,
    ) -> Option<FlingControllerOutput> {
        if !self.fling_in_progress()
            || dispatch_id <= self.dispatch_id_before_fling
            || dispatch_id > self.next_dispatch_id
        {
            return None;
        }
        Some(self.StopFling(now))
    }
    pub fn QueueDeferredEvents(&mut self, event: WebGestureEvent, dispatch_callback: Callback) {
        self.deferred_gesture_queue
            .push_back(GestureEventWithCallback {
                event,
                dispatch_callback,
            });
    }
    pub fn TakeDeferredEvents(&mut self) -> VecDeque<GestureEventWithCallback<Callback>> {
        std::mem::take(&mut self.deferred_gesture_queue)
    }
    pub fn DebounceOrForwardEvent(
        &mut self,
        event: WebGestureEvent,
        dispatch_callback: Callback,
        now: TimeTicks,
    ) -> Option<ForwardedGesture<Callback>> {
        assert!(
            !matches!(
                event.GetType(),
                Type::kGestureFlingStart | Type::kGestureFlingCancel
            ),
            "fling events must first pass the fling controller"
        );
        if self.ShouldForwardForBounceReduction(&event, now) {
            Some(self.ForwardGestureEvent(event, dispatch_callback))
        } else {
            self.debouncing_deferral_queue
                .push_back(GestureEventWithCallback {
                    event,
                    dispatch_callback,
                });
            None
        }
    }
    fn ShouldForwardForBounceReduction(&mut self, event: &WebGestureEvent, now: TimeTicks) -> bool {
        if self.debounce_interval_us <= 0 {
            return true;
        }
        if event.GetType() == Type::kGestureScrollEnd {
            self.scroll_end_filtered_by_debouncing_deferral_queue = false;
        }
        if self.fling_controller.fling_in_progress() {
            return true;
        }
        match event.GetType() {
            Type::kGestureScrollUpdate => {
                self.debounce_deadline = Some(TimeTicks::FromInternalValue(
                    now.ToInternalValue()
                        .saturating_add(self.debounce_interval_us),
                ));
                self.scrolling_in_progress = true;
                // Chromium clears these once-callback owners on a scroll bounce;
                // they are destroyed, rather than dispatched or renderer-ACK'd.
                self.debouncing_deferral_queue.clear();
                true
            }
            Type::kGesturePinchBegin | Type::kGesturePinchUpdate | Type::kGesturePinchEnd => true,
            Type::kGestureScrollBegin => !self.scroll_end_filtered_by_debouncing_deferral_queue,
            Type::kGestureScrollEnd => {
                if event.data.scroll_end.generated_by_fling_controller {
                    self.scrolling_in_progress = false;
                    true
                } else if self.scrolling_in_progress {
                    self.scroll_end_filtered_by_debouncing_deferral_queue = true;
                    false
                } else {
                    true
                }
            }
            _ => !self.scrolling_in_progress,
        }
    }
    pub fn ForwardGestureEvent(
        &mut self,
        event: WebGestureEvent,
        dispatch_callback: Callback,
    ) -> ForwardedGesture<Callback> {
        assert!(!matches!(
            event.GetType(),
            Type::kGestureFlingStart | Type::kGestureFlingCancel
        ));
        self.next_dispatch_id = self
            .next_dispatch_id
            .checked_add(1)
            .expect("gesture dispatch identity exhausted");
        let dispatch_id = self.next_dispatch_id;
        self.sent_events_awaiting_ack.push_back(OutstandingGesture {
            dispatch_id,
            event: event.clone(),
            ack: None,
        });
        ForwardedGesture {
            dispatch_id,
            event,
            dispatch_callback,
        }
    }
    /// Chromium matches the first unacknowledged event of this type. The
    /// transport also supports an exact id so same-type delayed responses cannot
    /// accidentally complete another original event.
    pub fn ProcessGestureAckByType(
        &mut self,
        source: InputEventResultSource,
        result: InputEventResultState,
        event_type: Type,
    ) -> Vec<GestureEventAck> {
        let id = self
            .sent_events_awaiting_ack
            .iter()
            .find(|event| event.ack.is_none() && event.event.GetType() == event_type)
            .map(|event| event.dispatch_id);
        id.map_or_else(Vec::new, |id| self.ProcessGestureAck(id, source, result))
    }
    pub fn ProcessGestureAck(
        &mut self,
        dispatch_id: u64,
        source: InputEventResultSource,
        result: InputEventResultState,
    ) -> Vec<GestureEventAck> {
        if result == InputEventResultState::kUnknown {
            return Vec::new();
        }
        if let Some(event) = self
            .sent_events_awaiting_ack
            .iter_mut()
            .find(|event| event.dispatch_id == dispatch_id && event.ack.is_none())
        {
            event.ack = Some((source, result));
        }
        let mut completed = Vec::new();
        // Drain before returning client calls. No callback can reenter this
        // owner while its outstanding FIFO is being mutated.
        while self
            .sent_events_awaiting_ack
            .front()
            .is_some_and(|event| event.ack.is_some())
        {
            let event = self.sent_events_awaiting_ack.pop_front().unwrap();
            let (source, result) = event.ack.unwrap();
            completed.push(GestureEventAck {
                dispatch_id: event.dispatch_id,
                event: event.event,
                source,
                result,
            });
        }
        completed
    }
    pub fn ExpireDebounce(
        &mut self,
        now: TimeTicks,
        viewport_empty: bool,
    ) -> Vec<DebounceEffect<Callback>> {
        if !self
            .debounce_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            return Vec::new();
        }
        self.debounce_deadline = None;
        self.scrolling_in_progress = false;
        let mut output = Vec::new();
        for deferred in std::mem::take(&mut self.debouncing_deferral_queue) {
            let fling = self.PassToFlingController(&deferred.event, now, viewport_empty);
            let consumed = fling.consumed;
            output.push(DebounceEffect::Fling(fling));
            if consumed {
                output.push(DebounceEffect::NotDispatched(deferred));
            } else {
                if deferred.event.GetType() == Type::kGestureScrollEnd {
                    self.scroll_end_filtered_by_debouncing_deferral_queue = false;
                }
                output.push(DebounceEffect::Forward(
                    self.ForwardGestureEvent(deferred.event, deferred.dispatch_callback),
                ));
            }
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::common::input::web_gesture_event::{GestureDevice, PanVelocity};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    fn gesture(kind: Type) -> WebGestureEvent {
        WebGestureEvent::new(
            kind,
            0,
            TimeTicks::FromInternalValue(1),
            GestureDevice::kTouchscreen,
        )
    }
    #[test]
    fn catching_a_return_blocks_the_tap_without_restarting_the_curve() {
        let mut queue = GestureEventQueue::<()>::ForWidget(ScrollPreferences {
            fling_tap_suppression: Some(std::time::Duration::from_millis(400)),
            ..Default::default()
        });
        let time = TimeTicks::FromInternalValue;
        queue.TouchReturnInterrupted(time(10_000));
        for kind in [Type::kGestureTapDown, Type::kGestureTap] {
            let mut event = gesture(kind);
            event.SetTimeStamp(time(10_000));
            assert!(queue.PassToFlingController(&event, time(600_000), false).consumed);
        }
        assert!(!queue.fling_in_progress());
    }

    #[test]
    fn brake_suppresses_only_the_stopping_tap_even_with_a_slow_touch_ack() {
        let mut queue = GestureEventQueue::<()>::ForWidget(ScrollPreferences {
            fling_tap_suppression: Some(std::time::Duration::from_millis(400)),
            ..Default::default()
        });
        let time = TimeTicks::FromInternalValue;
        let mut start = gesture(Type::kGestureFlingStart);
        start.data.fling_start.velocity_y = -2500.;
        queue.PassToFlingController(&start, time(1), false);
        queue.ProgressFling(time(16_667), None);
        let mut send = |kind, sample, now| {
            let mut event = gesture(kind);
            event.SetTimeStamp(time(sample));
            queue.PassToFlingController(&event, time(now), false)
        };
        assert!(send(Type::kGestureFlingCancel, 20_000, 21_000).stopped_flinging);
        assert!(send(Type::kGestureTapDown, 20_000, 550_000).consumed);
        assert!(send(Type::kGestureTap, 60_000, 551_000).consumed);
        assert!(!send(Type::kGestureTapDown, 160_000, 552_000).consumed);
        assert!(!send(Type::kGestureTap, 200_000, 553_000).consumed);
        assert!(
            queue
                .ProgressFling(time(560_000), None)
                .generated
                .is_empty()
        );
    }

    fn scroll_view_queue() -> GestureEventQueue {
        GestureEventQueue::ForWidget(ScrollPreferences::default())
    }

    fn touch_gesture(kind: Type, us: i64) -> WebGestureEvent {
        let mut event = gesture(kind);
        event.SetTimeStamp(TimeTicks::FromInternalValue(us));
        event
    }

    fn fling_update(
        queue: &mut GestureEventQueue,
        us: i64,
    ) -> crate::public::common::input::web_gesture_event::ScrollUpdate {
        generated_update(queue.ProgressFling(TimeTicks::FromInternalValue(us), None))
    }

    fn pulse(
        queue: &mut GestureEventQueue,
        us: i64,
        frame_time: std::time::Instant,
        interval: std::time::Duration,
    ) -> super::FlingControllerOutput {
        queue.ProgressFlingOnFrame(
            TimeTicks::FromInternalValue(us),
            &foundation::begin_frame::BeginFrameArgs {
                frame_time,
                interval,
                deadline: frame_time + interval,
                source_id: 1,
                sequence_number: us as u64,
            },
            true,
        )
    }

    fn generated_update(
        frame: super::FlingControllerOutput,
    ) -> crate::public::common::input::web_gesture_event::ScrollUpdate {
        use super::super::fling_controller::GeneratedFlingEvent;
        let [GeneratedFlingEvent::Gesture(event)] = &frame.generated[..] else {
            panic!("expected one fling update: {:?}", frame.generated);
        };
        assert_eq!(event.GetType(), Type::kGestureScrollUpdate);
        assert_eq!(
            event.data.scroll_update.fling_step.unwrap().frame_time,
            event.TimeStamp()
        );
        event.data.scroll_update
    }

    #[test]
    fn release_uses_model_time_and_checks_stretch_only_on_first_displacement() {
        use std::time::Duration;
        let time = TimeTicks::FromInternalValue;
        for first in [Duration::ZERO, Duration::from_secs_f64(1. / 120.)] {
            let mut queue = scroll_view_queue();
            let mut start = touch_gesture(Type::kGestureFlingStart, 1_000);
            start.data.fling_start.velocity_y = 69.8;
            start.data.fling_start.minimum_velocity = 250.;
            start.data.fling_start.first_step = Some(first);
            // The hardware timestamp is older than release. An immediate
            // displacement consumes the stretch check here, otherwise the
            // first advancing callback consumes it.
            let lift = queue.PassToFlingController(&start, time(100_000), false);
            assert!(lift.needs_animation_frame);
            let (first_frame, dt, update) = if first.is_zero() {
                assert!(lift.generated.is_empty());
                (101_000, Duration::from_millis(1), fling_update(&mut queue, 101_000))
            } else {
                (100_000, first, generated_update(lift))
            };
            let step = update.fling_step.unwrap();
            assert_eq!(step.duration, dt);
            assert_eq!(step.release_velocity_ratio, Some([0., f64::from(69.8_f32) / 250.]));
            assert!((update.delta_y as f64 - 69.8 * dt.as_secs_f64()).abs() < 0.01);
            for stale in [first_frame, first_frame - 1] {
                assert!(queue.ProgressFling(time(stale), None).generated.is_empty());
            }
            let next = fling_update(&mut queue, first_frame + 33_007);
            let step = next.fling_step.unwrap();
            assert_eq!(step.duration, Duration::from_micros(33_007));
            assert!(step.release_velocity_ratio.is_none());
        }
    }

    #[test]
    fn measured_lift_and_display_callbacks_are_separate_steps() {
        use std::time::{Duration, Instant};
        let us = Duration::from_micros;
        let stamp = Instant::now();
        let period = us(8_333);
        // UIKitCore 23D8133, 2000 pt/s with a callback 7 ms after lift.
        for (first, total) in [(Duration::ZERO, 13.88799069), (period, 30.16867942)] {
            let mut queue = scroll_view_queue();
            let mut start = touch_gesture(Type::kGestureFlingStart, 9_000);
            start.data.fling_start.velocity_y = 2000.;
            start.data.fling_start.first_step = Some(first);
            start.data.fling_start.lift_time = Some(stamp);
            let lift = queue.PassToFlingController(&start, TimeTicks::FromInternalValue(10_000), false);
            assert!(lift.needs_animation_frame);
            let initial = if first.is_zero() {
                assert!(lift.generated.is_empty());
                0.
            } else {
                let update = generated_update(lift);
                let step = update.fling_step.unwrap();
                assert_eq!(step.duration, first);
                assert_eq!(step.frame_time, TimeTicks::FromInternalValue(10_000));
                f64::from(update.delta_y)
            };
            // No callback in the release update. The next one is already
            // 7 ms after lift and must not be spent just starting the clock.
            let next = generated_update(pulse(&mut queue, 17_000, stamp + us(7_000), period));
            assert_eq!(next.fling_step.unwrap().duration, us(7_000));
            assert!((initial + f64::from(next.delta_y) - total).abs() < 0.00001);
        }
    }

    #[test]
    fn display_updates_reset_the_clock_even_when_too_short_to_move() {
        use std::time::{Duration, Instant};
        let us = Duration::from_micros;
        let stamp = Instant::now();
        // UIKitCore 23D8133 _smoothScrollSyncWithUpdateTime:, 2000 pt/s,
        // 0.998 per ms. The first callback may even precede lift in model time.
        for (gap, expected) in [(-500, 17.49227848), (0, 16.51044515), (500, 15.52761181)] {
            let mut queue = scroll_view_queue();
            let mut start = touch_gesture(Type::kGestureFlingStart, 9_000);
            start.data.fling_start.velocity_y = 2000.;
            start.data.fling_start.first_step = Some(Duration::ZERO);
            start.data.fling_start.lift_time = Some(stamp);
            queue.PassToFlingController(&start, TimeTicks::FromInternalValue(10_000), false);
            let anchor = stamp - us(500) + us((500 + gap) as u64);
            let first = pulse(&mut queue, 10_000 + gap, anchor, us(8_333));
            assert!(first.generated.is_empty());
            let step = generated_update(pulse(&mut queue, 18_333, stamp + us(8_333), us(8_333)));
            assert!((f64::from(step.delta_y) - expected).abs() < 0.00001);
            let short = pulse(&mut queue, 18_833, stamp + us(8_833), us(8_333));
            assert!(short.generated.is_empty());
            let next = generated_update(pulse(&mut queue, 26_666, stamp + us(16_666), us(8_333)));
            assert_eq!(next.fling_step.unwrap().duration, us(7_833));
        }
    }

    #[test]
    fn render_only_lift_anchors_the_next_animation_at_delivery() {
        use std::time::{Duration, Instant};
        let us = Duration::from_micros;
        let stamp = Instant::now();
        let mut queue = scroll_view_queue();
        let mut start = touch_gesture(Type::kGestureFlingStart, 1_000);
        start.data.fling_start.velocity_y = 2555.495;
        start.data.fling_start.first_step = Some(Duration::ZERO);
        start.data.fling_start.lift_time = Some(stamp + us(1_094));
        queue.PassToFlingController(&start, TimeTicks::FromInternalValue(2_200), false);
        for offset in [0, 8_333] {
            let frame = foundation::begin_frame::BeginFrameArgs {
                frame_time: stamp + us(offset),
                interval: us(16_667),
                deadline: stamp + us(offset + 16_667),
                source_id: 1,
                sequence_number: offset + 1,
            };
            let update = queue.ProgressFlingOnFrame(
                TimeTicks::FromInternalValue(1_000 + offset as i64), &frame, false,
            );
            assert!(update.generated.is_empty() && update.needs_animation_frame);
        }
        let update = generated_update(pulse(&mut queue, 17_667, stamp + us(16_667), us(16_667)));
        assert_eq!(update.fling_step.unwrap().duration, us(15_573));
        assert_eq!((update.delta_y * 3.).round(), 117.);
    }

    #[test]
    fn lift_without_an_explicit_step_uses_elapsed_time_since_admission() {
        let time = TimeTicks::FromInternalValue;
        let stamp = std::time::Instant::now();
        let interval = std::time::Duration::from_micros(16_667);
        for displayed in [true, false] {
            let mut queue = scroll_view_queue();
            let update = touch_gesture(Type::kGestureScrollUpdate, 10_000);
            queue.PassToFlingController(&update, time(10_500), false);
            if displayed {
                pulse(&mut queue, 10_000, stamp, interval);
            }
            let mut start = touch_gesture(Type::kGestureFlingStart, 10_032);
            start.data.fling_start.velocity_y = -800.;
            queue.PassToFlingController(&start, time(27_367), false);
            let early = pulse(&mut queue, 26_667, stamp + interval, interval);
            assert!(early.generated.is_empty() && early.needs_animation_frame);
            let update = generated_update(pulse(&mut queue, 43_334, stamp + interval * 2, interval));
            assert_eq!(update.fling_step.unwrap().duration.as_micros(), 15_967);
        }
    }

    #[test]
    fn display_intervals_preserve_the_wide_release_rounding_boundary() {
        use std::time::{Duration, Instant};
        // Scroll Probe wide, second release. At 3x, frame 70 lands just
        // below 2799.5 px. Keep both the velocity and model time precise.
        let mut queue = scroll_view_queue();
        let mut start = touch_gesture(Type::kGestureFlingStart, 1);
        let speed = 752.528794;
        start.data.fling_start.velocity_y = speed as f32;
        start.data.fling_start.pan_velocity = Some(PanVelocity {
            current: [0., speed],
            ..Default::default()
        });
        let stamp = Instant::now();
        start.data.fling_start.first_step = Some(Duration::ZERO);
        start.data.fling_start.lift_time = Some(stamp + Duration::from_micros(700));
        let time = TimeTicks::FromInternalValue;
        queue.PassToFlingController(&start, time(50_700), false);
        let period = Duration::from_secs_f64(1. / 60.);
        assert!(pulse(&mut queue, 50_000, stamp, period)
            .generated
            .is_empty());
        let mut y = 594. * 3.;
        let mut previous = Duration::ZERO;
        for n in 1..=70 {
            let elapsed = Duration::from_secs_f64(f64::from(n) / 60.);
            let now = 50_000 + elapsed.as_micros() as i64;
            let update = generated_update(pulse(&mut queue, now, stamp + elapsed, period));
            assert_eq!(update.fling_step.unwrap().duration, elapsed - previous);
            y += f64::from(update.delta_y * 3.);
            previous = elapsed;
        }
        assert_eq!(y.round(), 2799.);

        // A refresh-rate change and a missed pulse use the actual gap.
        let gap = Duration::from_nanos(25_000_123);
        let now = 50_000 + (previous + gap).as_micros() as i64;
        let update = generated_update(pulse(&mut queue, now, stamp + previous + gap, period / 2));
        assert_eq!(update.fling_step.unwrap().duration, gap);
    }

    #[test]
    fn lift_filters_only_disabled_axes_on_the_matching_touch() {
        for (id, travel, expected) in [
            (7, [None, Some(0.)], [0., 400.]),
            (7, [Some(0.), None], [300., 0.]),
            (7, [Some(0.), Some(0.)], [300., 400.]),
            (6, [None, Some(0.)], [300., 400.]),
        ] {
            let mut queue = scroll_view_queue();
            let mut start = touch_gesture(Type::kGestureFlingStart, 10_000);
            start.unique_touch_event_id = 7;
            start.data.fling_start.velocity_x = 300.;
            start.data.fling_start.velocity_y = 400.;
            start.data.fling_start.pan_velocity = Some(PanVelocity {
                current: [300., 400.],
                ..Default::default()
            });
            queue.TouchPanEnded(id, travel, false);
            queue.PassToFlingController(&start, start.TimeStamp(), false);
            let v = queue.CurrentFlingVelocity();
            assert_eq!([v.x(), v.y()], expected);
        }
    }

    #[test]
    fn repeated_touch_flicks_scale_displacement_by_content_distance() {
        use std::time::Duration;
        let mut queue = scroll_view_queue();
        let mut initial_delta = [0.; 2];
        let mut initial_velocity = 0.;
        for index in 0..14 {
            let down = 1 + 100_000 * index;
            if index != 0 {
                let cancel = touch_gesture(Type::kGestureFlingCancel, down);
                let stop = queue.PassToFlingController(&cancel, cancel.TimeStamp(), false);
                assert!(stop.stopped_flinging && stop.generated.len() == 1);
                assert!(
                    queue
                        .PassToFlingController(&cancel, cancel.TimeStamp(), false)
                        .generated
                        .is_empty()
                );
            }
            let mut pan = touch_gesture(Type::kGestureScrollUpdate, down + 10_000);
            pan.data.scroll_update.host_pan = true;
            pan.data.scroll_update.delta_x = 60.;
            pan.data.scroll_update.delta_y = if index == 4 { -200. } else { -216. };
            queue.PassToFlingController(&pan, pan.TimeStamp(), false);
            let mut start = touch_gesture(Type::kGestureFlingStart, down + 20_000);
            start.data.fling_start.velocity_x = 1000.;
            start.data.fling_start.velocity_y = -2000.;
            let distance = if index == 4 { 200. } else { 216. };
            queue.TouchPanEnded(start.unique_touch_event_id, [Some(0.), Some(distance)], false);
            start.data.fling_start.first_step = Some(Duration::from_millis(10));
            let lift = queue.PassToFlingController(&start, start.TimeStamp(), false);
            let update = generated_update(lift);
            assert_eq!(update.fling_step.unwrap().duration, Duration::from_millis(10));
            let [x, y] = update.fling_step.unwrap().gain;
            if index == 0 {
                initial_delta = [update.delta_x, update.delta_y];
                initial_velocity = queue.CurrentFlingVelocity().y();
            }
            if index < 6 {
                assert_eq!(x, y);
                assert!((y - [1., 1., 1., 1.9, 3.15, 4.95][index as usize]).abs() < 1e-12);
            } else if index == 13 {
                assert_eq!(y, 16.);
            }
            assert_eq!(queue.CurrentFlingVelocity().y(), initial_velocity);
            assert!((f64::from(update.delta_x / initial_delta[0]) - x).abs() < 0.00001);
            assert!((f64::from(update.delta_y / initial_delta[1]) - y).abs() < 0.00001);
        }
        queue.ResetTouchFlingGain();
        assert_eq!(
            fling_update(&mut queue, 1_340_001).fling_step.unwrap().gain,
            [1.; 2]
        );
    }

    #[test]
    fn stretched_release_runs_unboosted_and_does_not_seed_the_next_burst() {
        let mut queue = scroll_view_queue();
        for (index, expected) in [1., 1., 1., 1., 1., 1., 1., 1.5].into_iter().enumerate() {
            let down = 1 + 100_000 * index as i64;
            let cancel = touch_gesture(Type::kGestureFlingCancel, down);
            queue.PassToFlingController(&cancel, cancel.TimeStamp(), false);
            let mut start = touch_gesture(Type::kGestureFlingStart, down + 30_000);
            start.data.fling_start.velocity_y = 1800.;
            start.data.fling_start.first_step = Some(std::time::Duration::from_millis(8));
            queue.TouchPanEnded(start.unique_touch_event_id, [None, Some(120.)], index == 3);
            let lift = queue.PassToFlingController(&start, start.TimeStamp(), false);
            let update = generated_update(lift);
            assert_eq!(update.fling_step.unwrap().gain[1], expected, "flick {index}");
        }
    }

    #[test]
    fn deferred_elastic_handoff_cannot_end_a_later_fling() {
        use super::super::fling_controller::GeneratedFlingEvent;
        let mut queue = GestureEventQueue::<()>::default();
        let time = TimeTicks::FromInternalValue;
        let fling = |queue: &mut GestureEventQueue<()>, us| {
            let mut start = WebGestureEvent::new(
                Type::kGestureFlingStart,
                0,
                time(us),
                GestureDevice::kTouchscreen,
            );
            start.data.fling_start.velocity_y = -2000.;
            queue.PassToFlingController(&start, time(us), false);
            let mut frame = queue.ProgressFling(time(us + 16_000), None);
            let GeneratedFlingEvent::Gesture(update) = frame.generated.remove(0) else {
                panic!("expected a touch fling update")
            };
            queue.ForwardGestureEvent(update, ()).dispatch_id
        };
        let old = fling(&mut queue, 1);
        let cancel = WebGestureEvent::new(
            Type::kGestureFlingCancel,
            0,
            time(30_000),
            GestureDevice::kTouchscreen,
        );
        queue.PassToFlingController(&cancel, time(30_000), false);
        let current = fling(&mut queue, 100_000);
        assert!(queue.OnTouchFlingTransferred(old, time(117_000)).is_none());
        assert!(
            !queue
                .ProgressFling(time(132_000), None)
                .generated
                .is_empty()
        );
        let end = queue
            .OnTouchFlingTransferred(current, time(133_000))
            .unwrap();
        assert!(end.stopped_flinging);
        assert!(!queue.fling_in_progress());
        assert!(
            queue
                .OnTouchFlingTransferred(current, time(134_000))
                .is_none()
        );
    }

    #[test]
    fn fling_projection_is_independent_of_frame_rate_and_dropped_frames() {
        use super::super::fling_controller::GeneratedFlingEvent;
        let time = |us: i64| TimeTicks::FromInternalValue(1 + us);
        for hz in [60, 90, 120] {
            // The platform curve projects from the absolute start time.
            // ScrollView integrates each interval, including dropped frames.
            let mut queue: GestureEventQueue = GestureEventQueue::ForWidget(ScrollPreferences {
                use_scroll_view_gestures: false,
                ..Default::default()
            });
            let mut start = gesture(Type::kGestureFlingStart);
            start.data.fling_start.velocity_x = 2000.;
            start.data.fling_start.velocity_y = -1000.;
            assert!(
                queue
                    .PassToFlingController(&start, time(0), false)
                    .needs_animation_frame
            );
            let mut offset = gfx::Vector2dF::default();
            let mut previous = time(0);
            let mut ended = false;
            for frame in 1..=hz * 6 {
                if frame == 5 || frame == 6 {
                    continue;
                }
                let now = time(frame * 1_000_000 / hz);
                let output = queue.ProgressFling(now, None);
                for event in output.generated {
                    assert!(!ended);
                    let GeneratedFlingEvent::Gesture(g) = event else {
                        panic!("expected gesture")
                    };
                    match g.GetType() {
                        Type::kGestureScrollUpdate => {
                            let step = g.data.scroll_update.fling_step.unwrap();
                            assert_eq!(step.frame_time, now);
                            assert_eq!(step.deceleration_rate, 0.998);
                            assert_eq!(
                                step.duration.as_micros() as i64,
                                now.ToInternalValue() - previous.ToInternalValue()
                            );
                            previous = now;
                            offset += gfx::Vector2dF::new(
                                g.data.scroll_update.delta_x,
                                g.data.scroll_update.delta_y,
                            );
                        }
                        Type::kGestureScrollEnd => ended = true,
                        _ => panic!("unexpected fling event"),
                    }
                }
                if frame == hz {
                    assert!(
                        (queue.CurrentFlingVelocity().x() - 2000. * 0.998_f32.powi(1000)).abs()
                            < 0.01
                    );
                    assert!((offset.x() - 998. * (1. - 0.998_f64.powi(1000) as f32)).abs() < 0.01);
                }
                if ended {
                    assert!(!output.needs_animation_frame);
                    break;
                }
            }
            assert!(ended && !queue.fling_in_progress());
            assert!((offset.x() - 998.).abs() <= 0.101, "{hz} Hz: {offset:?}");
            assert!((offset.y() + 499.).abs() <= 0.101);
        }
    }

    #[test]
    fn fling_cancellation_and_document_replacement_keep_the_widget_rate() {
        use crate::host::input_preferences::FlingDecelerationRate;
        // Compare both curves at 10 ms, including after DocumentDetached.
        let x = 10. * 0.99_f64.ln();
        for (use_scroll_view_gestures, expected) in [
            (false, 904.382),
            (true, (1000. * (1. + x + x * x / 2.)) as f32),
        ] {
            let mut queue: GestureEventQueue = GestureEventQueue::ForWidget(ScrollPreferences {
                use_scroll_view_gestures,
                fling_deceleration_rate: FlingDecelerationRate::new(0.99).unwrap(),
                ..Default::default()
            });
            let mut start = gesture(Type::kGestureFlingStart);
            start.data.fling_start.velocity_x = 1000.;
            for _ in 0..2 {
                queue.PassToFlingController(&start, start.TimeStamp(), false);
                let tick = TimeTicks::FromInternalValue(10_001);
                queue.ProgressFling(tick, None);
                assert!((queue.CurrentFlingVelocity().x() - expected).abs() < 0.001);
                let cancel = gesture(Type::kGestureFlingCancel);
                assert!(
                    queue
                        .PassToFlingController(&cancel, tick, false)
                        .stopped_flinging
                );
                assert!(
                    queue
                        .ProgressFling(TimeTicks::FromInternalValue(30_001), None)
                        .generated
                        .is_empty()
                );
                queue.DocumentDetached();
            }
        }
    }

    #[test]
    fn renderer_acks_preserve_dispatch_order_and_exact_same_type_identity() {
        let mut queue = GestureEventQueue::default();
        let begin = queue.ForwardGestureEvent(gesture(Type::kGestureScrollBegin), ());
        let first = queue.ForwardGestureEvent(gesture(Type::kGestureScrollUpdate), ());
        let second = queue.ForwardGestureEvent(gesture(Type::kGestureScrollUpdate), ());
        assert!(
            queue
                .ProcessGestureAck(
                    second.dispatch_id,
                    InputEventResultSource::kCompositorThread,
                    InputEventResultState::kConsumed
                )
                .is_empty()
        );
        assert!(
            queue
                .ProcessGestureAck(
                    first.dispatch_id,
                    InputEventResultSource::kMainThread,
                    InputEventResultState::kNotConsumed
                )
                .is_empty()
        );
        let completed = queue.ProcessGestureAck(
            begin.dispatch_id,
            InputEventResultSource::kCompositorThread,
            InputEventResultState::kConsumed,
        );
        assert_eq!(
            completed
                .iter()
                .map(|event| event.dispatch_id)
                .collect::<Vec<_>>(),
            vec![begin.dispatch_id, first.dispatch_id, second.dispatch_id]
        );
        assert_eq!(completed[1].source, InputEventResultSource::kMainThread);
        assert_eq!(completed[1].result, InputEventResultState::kNotConsumed);
        assert!(queue.empty());
        assert!(
            queue
                .ProcessGestureAck(
                    first.dispatch_id,
                    InputEventResultSource::kMainThread,
                    InputEventResultState::kConsumed
                )
                .is_empty()
        );
    }
    struct Callback(Arc<AtomicUsize>);
    impl Drop for Callback {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    #[test]
    fn scroll_bounces_drop_deferred_callbacks_and_timer_releases_in_order() {
        let mut queue = GestureEventQueue::new(Config {
            debounce_interval_us: 100,
            ..Config::default()
        });
        let dropped = Arc::new(AtomicUsize::new(0));
        let callback = || Callback(dropped.clone());
        drop(queue.DebounceOrForwardEvent(
            gesture(Type::kGestureScrollUpdate),
            callback(),
            TimeTicks::FromInternalValue(1),
        ));
        assert!(
            queue
                .DebounceOrForwardEvent(
                    gesture(Type::kGestureScrollEnd),
                    callback(),
                    TimeTicks::FromInternalValue(2)
                )
                .is_none()
        );
        assert!(
            queue
                .DebounceOrForwardEvent(
                    gesture(Type::kGestureScrollBegin),
                    callback(),
                    TimeTicks::FromInternalValue(3)
                )
                .is_none()
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        drop(queue.DebounceOrForwardEvent(
            gesture(Type::kGestureScrollUpdate),
            callback(),
            TimeTicks::FromInternalValue(4),
        ));
        assert_eq!(dropped.load(Ordering::SeqCst), 4);
        assert!(
            queue
                .DebounceOrForwardEvent(
                    gesture(Type::kGestureScrollEnd),
                    callback(),
                    TimeTicks::FromInternalValue(5)
                )
                .is_none()
        );
        assert!(
            queue
                .DebounceOrForwardEvent(
                    gesture(Type::kGestureScrollBegin),
                    callback(),
                    TimeTicks::FromInternalValue(6)
                )
                .is_none()
        );
        assert!(
            queue
                .ExpireDebounce(TimeTicks::FromInternalValue(103), false)
                .is_empty()
        );
        let effects = queue.ExpireDebounce(TimeTicks::FromInternalValue(104), false);
        let types = effects
            .iter()
            .filter_map(|effect| match effect {
                DebounceEffect::Forward(event) => Some(event.event.GetType()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            types,
            vec![Type::kGestureScrollEnd, Type::kGestureScrollBegin]
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 4);
        drop(effects);
        assert_eq!(dropped.load(Ordering::SeqCst), 6);
        assert!(queue.NextDebounceDeadline().is_none());
    }
}
