//! Native compositor event queue bound to cc's InputHandlerClient boundary.
use crate::{
    begin_frame::BeginFrameArgs,
    input_handler::{QueuedScrollUpdate, ScrollEventDispatchMode},
    input_handler_types::ScrollInputType,
    scroll_state_data::ScrollStateData,
};
use compositor_tree::geometry::{PointF, SizeF};
use scroll_animation::TimeTicks;
use std::sync::Mutex;

#[derive(Debug)]
pub enum ScrollUpdateRoute {
    Dispatch(QueuedScrollUpdate),
    Enqueue,
    EnqueueAndRequestAnimation,
}

struct QueueState {
    queued: Vec<QueuedScrollUpdate>,
    // Both drains move the entire queue. This identifies a batch even when
    // resampling changes timestamps or multiple inputs share one entry.
    trace_batch: u64,
    predictor: crate::scroll_predictor::ScrollPredictor,
    mode: ScrollEventDispatchMode,
    deadline_ratio: f64,
    current_begin_frame: BeginFrameArgs,
    enqueue_scroll_events: bool,
    has_seen_first_scroll_update_after_begin: bool,
}

impl Default for QueueState {
    fn default() -> Self {
        Self {
            queued: Vec::new(),
            trace_batch: 0,
            predictor: Default::default(),
            mode: ScrollEventDispatchMode::kEnqueueScrollEvents,
            deadline_ratio: 0.333,
            current_begin_frame: BeginFrameArgs::default(),
            enqueue_scroll_events: true,
            has_seen_first_scroll_update_after_begin: true,
        }
    }
}

impl QueueState {
    fn trace_enqueue(&mut self, coalesced: bool) {
        if !browser_tracing::enabled() {
            return;
        }
        if self.trace_batch == 0 {
            self.trace_batch = browser_tracing::next_id();
        }
        browser_tracing::instant(
            "compositor.input",
            "ScrollQueued",
            &[
                ("batch", self.trace_batch as f64),
                ("index", (self.queued.len() - 1) as f64),
                ("coalesced", coalesced as u8 as f64),
            ],
        );
    }

    fn drain_updates(&mut self, frame: Option<&BeginFrameArgs>) -> Vec<QueuedScrollUpdate> {
        let queued = std::mem::take(&mut self.queued);
        let batch = std::mem::take(&mut self.trace_batch);
        if browser_tracing::enabled() && (frame.is_some() || !queued.is_empty()) {
            browser_tracing::instant(
                "compositor.input",
                if frame.is_some() { "ScrollDelivery" } else { "ScrollFlush" },
                &[
                    ("batch", batch as f64),
                    ("updates", queued.len() as f64),
                    ("source_id", frame.map_or(0, |f| f.frame_id.source_id) as f64),
                    ("id", frame.map_or(0, |f| f.frame_id.sequence_number) as f64),
                ],
            );
        }
        queued
    }
}

#[derive(Default)]
pub struct QueuedInputHandlerClient {
    state: Mutex<QueueState>,
}

impl QueuedInputHandlerClient {
    pub fn BeginGesture(&self) {
        self.BeginGestureForInput(ScrollInputType::kWheel);
    }

    pub fn BeginGestureForInput(&self, device: ScrollInputType) {
        // InputHandlerProxy.cc:470-487 only dispatches the first touchpad
        // update immediately; touchscreen updates remain BeginImplFrame aligned.
        let mut state = self.state.lock().unwrap();
        state.predictor = Default::default();
        state.has_seen_first_scroll_update_after_begin = device != ScrollInputType::kWheel;
    }

    // input_handler_proxy.cc:475-488, cc/input/input_handler.cc:1406-1411.
    // Keep delivered pan samples in order until WillBeginImplFrame. They
    // already represent the host's measurements, so do not predict them
    // again or combine samples across changes in elastic resistance.
    pub fn QueueHostPan(&self, update: QueuedScrollUpdate) -> ScrollUpdateRoute {
        let mut state = self.state.lock().unwrap();
        state.predictor = Default::default();
        let first = state.queued.is_empty();
        state.queued.push(update);
        state.trace_enqueue(false);
        if first {
            ScrollUpdateRoute::EnqueueAndRequestAnimation
        } else {
            ScrollUpdateRoute::Enqueue
        }
    }

    pub fn RouteUpdate(
        &self,
        input: ScrollStateData,
        event_timestamp: TimeTicks,
        now_ticks: impl FnOnce() -> TimeTicks,
    ) -> ScrollUpdateRoute {
        let mut state = self.state.lock().unwrap();
        // Source: blink InputHandlerProxy::RouteToTypeSpecificHandler. The
        // first touchpad GestureScrollUpdate is dispatched immediately even
        // when ordinary updates are frame-aligned. This establishes the
        // compositor-owned gesture without adding a one-frame startup delay.
        if !state.has_seen_first_scroll_update_after_begin {
            state.has_seen_first_scroll_update_after_begin = true;
            if state.queued.is_empty() {
                state.enqueue_scroll_events = true;
                return ScrollUpdateRoute::Dispatch(QueuedScrollUpdate {
                    data: input,
                    event_timestamp,
                });
            }
        }
        let dispatch_before_deadline = matches!(
            state.mode,
            ScrollEventDispatchMode::kDispatchScrollEventsImmediately
                | ScrollEventDispatchMode::kUseScrollPredictorForDeadline
                | ScrollEventDispatchMode::kDispatchScrollEventsUntilDeadline
        );
        if dispatch_before_deadline && !state.enqueue_scroll_events {
            // Source: blink InputHandlerProxy::RouteToTypeSpecificHandler and
            // ShouldNotDispatchLateInputEvent. Once one late event is selected,
            // all subsequent events return to the queue for the next frame.
            state.enqueue_scroll_events = true;
            let args = &state.current_begin_frame;
            // Blink input_handler_proxy.cc:238-270. Queueing can consume the
            // remaining budget after sampling. Read the impl clock only for
            // this decision, keeping the sample time for motion and prediction.
            let after_deadline = args.IsValid()
                && matches!(
                    state.mode,
                    ScrollEventDispatchMode::kUseScrollPredictorForDeadline
                        | ScrollEventDispatchMode::kDispatchScrollEventsUntilDeadline
                )
                && {
                    let age = now_ticks() - args.frame_time;
                    age <= args.interval && age > args.interval * state.deadline_ratio
                };
            if !after_deadline {
                // Blink input_handler_proxy.cc:418-456. The first update
                // after an empty frame can still make its deadline. Keep it
                // on the same accumulated trajectory as frame-queued input.
                let frame = args.IsValid().then_some(args.frame_time);
                state.predictor.Update(&input, event_timestamp);
                let mut update = QueuedScrollUpdate {
                    data: input,
                    event_timestamp,
                };
                state.predictor.Resample(&mut update, frame);
                return ScrollUpdateRoute::Dispatch(update);
            }
        }
        let queue_was_empty = state.queued.is_empty();
        state.predictor.Update(&input, event_timestamp);
        // Chromium's CompositorThreadEventQueue coalesces compatible gesture
        // scroll updates while they wait for DeliverInputForBeginFrame.  The
        // impl mailbox can only coalesce samples that arrived in the same
        // receiver snapshot; samples arriving while the impl sequence is idle
        // still meet here and must form the same frame batch.
        let coalesced = state.queued.last_mut().is_some_and(|previous| {
            let same_stream = previous.data.delta_granularity == input.delta_granularity
                && previous.data.is_in_inertial_phase == input.is_in_inertial_phase
                && previous.data.position_x == input.position_x
                && previous.data.position_y == input.position_y
                && previous.data.from_user_input == input.from_user_input
                && previous.data.is_direct_manipulation == input.is_direct_manipulation
                && previous.data.is_scrollbar_interaction == input.is_scrollbar_interaction
                && previous.data.current_native_scrolling_element()
                    == input.current_native_scrolling_element();
            let finite_sum = |a: f64, b: f64| a.is_finite() && b.is_finite() && (a + b).is_finite();
            if !same_stream
                || !finite_sum(previous.data.delta_x, input.delta_x)
                || !finite_sum(previous.data.delta_y, input.delta_y)
                || !finite_sum(
                    previous.data.delta_x_unconstrained,
                    input.delta_x_unconstrained,
                )
                || !finite_sum(
                    previous.data.delta_y_unconstrained,
                    input.delta_y_unconstrained,
                )
            {
                return false;
            }
            previous.data.delta_x += input.delta_x;
            previous.data.delta_y += input.delta_y;
            previous.data.delta_x_unconstrained += input.delta_x_unconstrained;
            previous.data.delta_y_unconstrained += input.delta_y_unconstrained;
            previous.event_timestamp = event_timestamp;
            true
        });
        if !coalesced {
            state.queued.push(QueuedScrollUpdate {
                data: input,
                event_timestamp,
            });
        }
        state.trace_enqueue(coalesced);
        let route = if queue_was_empty {
            ScrollUpdateRoute::EnqueueAndRequestAnimation
        } else {
            ScrollUpdateRoute::Enqueue
        };
        route
    }

    pub fn TakeQueued(&self) -> Vec<QueuedScrollUpdate> {
        let mut state = self.state.lock().unwrap();
        let mut queued = state.drain_updates(None);
        if let [update] = queued.as_mut_slice() {
            state.predictor.Resample(update, None);
        }
        state.predictor = Default::default();
        queued
    }
}

// Source: cc/input/input_handler.h:96-137 (cc::InputHandlerClient). The one
// implementation, named concretely by InputHandler.
impl QueuedInputHandlerClient {
    pub fn WillShutdown(&self) {}
    pub fn Animate(&self, _time: TimeTicks) {}
    pub fn ReconcileElasticOverscrollAndRootScroll(&self) {
        // Source: blink InputHandlerProxy::ReconcileElasticOverscrollAndRootScroll.
        // Starting draw closes the one-event late-input window for this frame;
        // subsequent scroll updates belong to the compositor queue.
        self.state.lock().unwrap().enqueue_scroll_events = true;
    }
    pub fn SetPrefersReducedMotion(&self, _reduced: bool) {}
    pub fn UpdateRootLayerStateForSynchronousInputHandler(
        &self,
        _offset: PointF,
        _max: PointF,
        _size: SizeF,
        _scale: f32,
        _min: f32,
        _max_scale: f32,
    ) {
    }
    pub fn DeliverInputForBeginFrame(&self, args: &BeginFrameArgs) -> Vec<QueuedScrollUpdate> {
        let mut state = self.state.lock().unwrap();
        state.current_begin_frame = args.clone();
        state.enqueue_scroll_events = !state.queued.is_empty();
        let mut queued = state.drain_updates(Some(args));
        match queued.as_mut_slice() {
            [] => {}
            [update] => state
                .predictor
                .Resample(update, args.IsValid().then_some(args.frame_time)),
            // Mixed streams (in particular the handoff to momentum) cannot
            // share a predicted position.
            _ => state.predictor = Default::default(),
        }
        queued
    }
    pub fn DeliverInputForHighLatencyMode(&self) {}
    pub fn DeliverInputForDeadline(&self) {}
    pub fn DidFinishImplFrame(&self) {
        let mut state = self.state.lock().unwrap();
        state.enqueue_scroll_events = true;
    }
    pub fn HasQueuedInput(&self) -> bool {
        !self.state.lock().unwrap().queued.is_empty()
    }
    pub fn SetScrollEventDispatchMode(&self, mode: ScrollEventDispatchMode, ratio: f64) {
        let mut state = self.state.lock().unwrap();
        state.mode = mode;
        state.deadline_ratio = ratio;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_scroll_resamples_original_updates_and_never_reverses_to_correct() {
        use scroll_animation::TimeDelta;
        let client = QueuedInputHandlerClient::default();
        client.BeginGestureForInput(ScrollInputType::kTouchscreen);
        let update = |time, delta, inertial| {
            let mut data = ScrollStateData::default();
            data.is_direct_manipulation = true;
            data.is_in_inertial_phase = inertial;
            data.delta_y = delta;
            client.RouteUpdate(data, TimeTicks::FromMicroseconds(time), || unreachable!());
        };
        let frame = |time| {
            let mut args = BeginFrameArgs::default();
            args.frame_time = TimeTicks::FromMicroseconds(time);
            args.interval = TimeDelta::Microseconds(8_333);
            let queued = client.DeliverInputForBeginFrame(&args);
            assert_eq!(queued.len(), 1);
            queued[0].data.delta_y
        };
        update(10_000, 10., false);
        update(18_000, 8., false);
        // +4ms is the half-interval cap, even on a missed frame.
        assert_eq!(frame(30_000), 22.);
        update(26_000, 1., false);
        assert_eq!(frame(31_000), 0.);
        update(34_000, 8., false);
        assert_eq!(frame(37_000), 3.);
        update(41_000, 5., true);
        assert_eq!(frame(45_000), 5.);
    }

    #[test]
    fn immediate_touch_after_an_empty_frame_preserves_the_predicted_position() {
        use scroll_animation::TimeDelta;
        let client = QueuedInputHandlerClient::default();
        client.BeginGestureForInput(ScrollInputType::kTouchscreen);
        client.SetScrollEventDispatchMode(
            ScrollEventDispatchMode::kDispatchScrollEventsUntilDeadline,
            0.333,
        );
        let update = |time| {
            let mut data = ScrollStateData::default();
            data.is_direct_manipulation = true;
            data.delta_y = 10.;
            let sample = TimeTicks::FromMicroseconds(time);
            client.RouteUpdate(data, sample, || sample + TimeDelta::Milliseconds(1))
        };
        let frame = |time| {
            let mut args = BeginFrameArgs::default();
            args.frame_time = TimeTicks::FromMicroseconds(time);
            args.interval = TimeDelta::Milliseconds(10);
            client.DeliverInputForBeginFrame(&args)
        };
        update(10_000);
        update(20_000);
        let first = frame(30_000)[0].data.delta_y;
        assert_eq!(first, 25.);
        assert!(frame(40_000).is_empty());
        let ScrollUpdateRoute::Dispatch(late) = update(40_000) else {
            panic!()
        };
        assert_eq!(late.event_timestamp, TimeTicks::FromMicroseconds(35_000));
        assert_eq!(first + late.data.delta_y, 27.5);
        update(50_000);
        let last = client.TakeQueued()[0].data.delta_y;
        assert_eq!(first + late.data.delta_y + last, 40.);
    }

    #[test]
    fn late_dispatch_uses_impl_time_and_preserves_wheel_sample_time() {
        use scroll_animation::TimeDelta;
        let client = QueuedInputHandlerClient::default();
        client.SetScrollEventDispatchMode(
            ScrollEventDispatchMode::kDispatchScrollEventsUntilDeadline,
            0.333,
        );
        let frame = BeginFrameArgs {
            frame_time: TimeTicks::FromMicroseconds(100_000),
            interval: TimeDelta::Milliseconds(10),
            ..Default::default()
        };
        let sample = frame.frame_time + TimeDelta::Milliseconds(1);
        // The same early sample may arrive before the cutoff, during the
        // deferred window, or when the frame is over one interval stale.
        for (age_us, defer) in [
            (3_330, false),
            (3_331, true),
            (10_000, true),
            (10_001, false),
        ] {
            assert!(client.DeliverInputForBeginFrame(&frame).is_empty());
            let route = client.RouteUpdate(ScrollStateData::default(), sample, || {
                frame.frame_time + TimeDelta::Microseconds(age_us)
            });
            let update = match route {
                ScrollUpdateRoute::EnqueueAndRequestAnimation if defer => {
                    client.TakeQueued().remove(0)
                }
                ScrollUpdateRoute::Dispatch(update) if !defer => update,
                other => panic!("unexpected route at {age_us} us: {other:?}"),
            };
            assert_eq!(update.event_timestamp, sample);
        }
    }

    #[test]
    fn starting_draw_closes_the_late_input_dispatch_window() {
        let client = QueuedInputHandlerClient::default();
        client.SetScrollEventDispatchMode(
            ScrollEventDispatchMode::kDispatchScrollEventsUntilDeadline,
            0.333,
        );

        // An empty frame opens Chromium's one-event late-input window.
        assert!(client
            .DeliverInputForBeginFrame(&BeginFrameArgs::default())
            .is_empty());

        // Beginning draw closes it even when no scroll event arrived first.
        // The next update must wait for the following BeginFrame.
        client.ReconcileElasticOverscrollAndRootScroll();
        assert!(matches!(
            client.RouteUpdate(
                ScrollStateData::default(),
                TimeTicks::default(),
                TimeTicks::default
            ),
            ScrollUpdateRoute::EnqueueAndRequestAnimation
        ));
        assert!(matches!(
            client.RouteUpdate(
                ScrollStateData::default(),
                TimeTicks::default(),
                TimeTicks::default
            ),
            ScrollUpdateRoute::Enqueue
        ));
        // Compatible updates waiting for the same frame coalesce, as in
        // Chromium's CompositorThreadEventQueue.
        assert_eq!(client.TakeQueued().len(), 1);
    }

    #[test]
    fn first_touchpad_update_after_begin_dispatches_immediately() {
        let client = QueuedInputHandlerClient::default();
        client.SetScrollEventDispatchMode(
            ScrollEventDispatchMode::kDispatchScrollEventsUntilDeadline,
            0.333,
        );
        client.BeginGesture();
        assert!(matches!(
            client.RouteUpdate(
                ScrollStateData::default(),
                TimeTicks::default(),
                TimeTicks::default
            ),
            ScrollUpdateRoute::Dispatch(_)
        ));
    }

    #[test]
    fn queued_touchpad_updates_coalesce_until_begin_frame() {
        let client = QueuedInputHandlerClient::default();
        let mut first = ScrollStateData::default();
        first.delta_y = 40.0;
        first.delta_y_unconstrained = 41.0;
        first.from_user_input = true;
        let mut second = first.clone();
        second.delta_y = 60.0;
        second.delta_y_unconstrained = 61.0;
        let first_time = TimeTicks::FromMicroseconds(10);
        let second_time = TimeTicks::FromMicroseconds(20);

        assert!(matches!(
            client.RouteUpdate(first, first_time, || unreachable!()),
            ScrollUpdateRoute::EnqueueAndRequestAnimation
        ));
        assert!(matches!(
            client.RouteUpdate(second, second_time, || unreachable!()),
            ScrollUpdateRoute::Enqueue
        ));
        let queued = client.TakeQueued();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].data.delta_y, 100.0);
        assert_eq!(queued[0].data.delta_y_unconstrained, 102.0);
        assert_eq!(queued[0].event_timestamp, second_time);

        let mut finger = ScrollStateData::default();
        finger.delta_y = 10.0;
        let mut momentum = finger.clone();
        momentum.is_in_inertial_phase = true;
        client.RouteUpdate(finger, first_time, || unreachable!());
        client.RouteUpdate(momentum, second_time, || unreachable!());
        assert_eq!(client.TakeQueued().len(), 2);
    }
}
