// Chromium components/input/fling_controller.h:29-215; .cc:19-481.
// Sequenced input owner. Client calls are returned as typed, ordered effects;
// the embedding supplies the clock/viewport and schedules animation ticks.
use super::tap_suppression_controller::{Config as TapConfig, TapSuppressionController};
use crate::{
    base::time::time::TimeTicks,
    host::input_preferences::FlingDecelerationRate,
    public::{
        common::input::{
            web_gesture_event::{
                GestureDevice, InertialPhaseState, TouchFlingStep, WebGestureEvent,
            },
            web_input_event::{DispatchType, Type},
            web_mouse_wheel_event::{Phase, ScrollGranularity, WebMouseWheelEvent},
            web_pointer_properties::PointerType,
        },
        mojom::input::input_event_result::InputEventResultState,
    },
    ui::events::{
        blink::fling_booster::FlingBooster,
        gestures::{
            fling_curve::ScrollViewFlingCurve, scroll_view_fling_booster::ScrollViewFlingBooster,
            web_gesture_curve_impl::WebGestureCurveImpl,
        },
    },
};
use foundation::begin_frame::BeginFrameArgs;
use gfx::{PointF, Vector2dF};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
pub struct Config {
    pub deceleration_rate: FlingDecelerationRate,
    pub use_scroll_view_gestures: bool,
    pub touchpad_tap_suppression: TapConfig,
    pub touchscreen_tap_suppression: TapConfig,
    pub progress_fling_on_fling_start: bool,
    pub resample_scroll_events_for_fling: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlingSequence {
    pub unique_touch_event_id: u32,
    pub primary_unique_touch_event_id: u32,
}
#[derive(Clone, Debug)]
pub enum GeneratedFlingEvent {
    Wheel(WebMouseWheelEvent),
    Gesture(WebGestureEvent),
}
#[derive(Default)]
pub struct FlingControllerOutput {
    pub consumed: bool,
    /// InputRouterImpl.cc:170-180: dispatch completion precedes this browser
    /// consumed ACK; the original source event retains sequence identity.
    pub acknowledged: Option<WebGestureEvent>,
    pub generated: Vec<GeneratedFlingEvent>,
    pub sequence: FlingSequence,
    pub needs_animation_frame: bool,
    pub stopped_flinging: bool,
}
struct ActiveFlingParameters {
    pending_delta: Vector2dF,
    velocity: Vector2dF,
    point: PointF,
    global_point: PointF,
    modifiers: i32,
    source_device: GestureDevice,
    start_time: TimeTicks,
    fling_start_event_time: TimeTicks,
    frame_scale: f32,
    frame_translate: Vector2dF,
}
impl Default for ActiveFlingParameters {
    fn default() -> Self {
        Self {
            pending_delta: Vector2dF::default(),
            velocity: Vector2dF::default(),
            point: PointF::default(),
            global_point: PointF::default(),
            modifiers: 0,
            source_device: GestureDevice::kUninitialized,
            start_time: TimeTicks::new(),
            fling_start_event_time: TimeTicks::new(),
            frame_scale: 1.,
            frame_translate: Vector2dF::default(),
        }
    }
}
enum ActiveCurve {
    Platform(WebGestureCurveImpl),
    ScrollView {
        curve: ScrollViewFlingCurve,
        clock: ScrollViewFlingClock,
        release_velocity_ratio: Option<[f64; 2]>,
    },
}

// UIKitCore 18.6 (22G86), _endPanNormal: 0x1358834, 0x1358f50.
// Only the first step may be quantized. Subsequent displacements and the
// compositor's impact split must see the very same elapsed display time.
enum ScrollViewFlingClock {
    Lift {
        first_step: Option<Duration>,
        lift_time: Option<Instant>,
    },
    Running {
        ticks: TimeTicks,
        stamp: Option<Instant>,
    },
}

impl ScrollViewFlingClock {
    fn advance(
        &mut self,
        now: TimeTicks,
        frame: Option<(&BeginFrameArgs, bool)>,
        params: &ActiveFlingParameters,
    ) -> Option<Duration> {
        let mut stamp = frame.map(|(f, _)| f.frame_time);
        let animation_tick = frame.is_none_or(|(_, tick)| tick);
        let duration = match *self {
            Self::Running { ticks, .. } if !animation_tick || now <= ticks => return None,
            Self::Running {
                ticks: previous,
                stamp: last_stamp,
            } => {
                let elapsed = match stamp.zip(last_stamp) {
                    Some((end, start)) => end.checked_duration_since(start)?,
                    None => Duration::from_micros(
                        now.ToInternalValue().abs_diff(previous.ToInternalValue()),
                    ),
                };
                // Ignore a second callback in the same update. Keep the
                // previous stamp so the next real step includes this time.
                if elapsed < Duration::from_millis(1) {
                    return None;
                }
                elapsed
            }
            Self::Lift {
                first_step,
                lift_time,
            } => {
                // The immediate lift step belongs to the gesture. Only a
                // display callback installs the model time as the next
                // integration origin (UIKitCore 23D8133 +0x16ff49c,
                // +0x16fe0c8). A render-only pulse can predate the lift.
                if !animation_tick {
                    stamp = lift_time.or(stamp);
                }
                // Without a measured first step, use actual elapsed time
                // from admission. An older callback cannot advance the curve.
                match first_step {
                    Some(step) => step,
                    None if !animation_tick || now <= params.start_time => return None,
                    None => Duration::from_micros(
                        now.ToInternalValue()
                            .abs_diff(params.start_time.ToInternalValue()),
                    ),
                }
            }
        };
        *self = Self::Running { ticks: now, stamp };
        (!duration.is_zero()).then_some(duration)
    }
}

struct EndedPan {
    id: u32,
    travel: [Option<f64>; 2],
    stretched: bool,
}

pub struct FlingController {
    config: Config,
    fling_booster: FlingBooster,
    scroll_view_booster: ScrollViewFlingBooster,
    ended_pan: Option<EndedPan>,
    touchpad_tap_suppression: TapSuppressionController,
    touchscreen_tap_suppression: TapSuppressionController,
    fling_curve: Option<ActiveCurve>,
    current_fling_parameters: ActiveFlingParameters,
    last_progress_time: TimeTicks,
    last_seen_scroll_update: TimeTicks,
    last_wheel_event_consumed: bool,
    sequence: FlingSequence,
}
impl Default for FlingController {
    fn default() -> Self {
        Self::new(Config::default())
    }
}
impl FlingController {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            fling_booster: FlingBooster::default(),
            scroll_view_booster: ScrollViewFlingBooster::default(),
            ended_pan: None,
            touchpad_tap_suppression: TapSuppressionController::new(
                config.touchpad_tap_suppression,
            ),
            touchscreen_tap_suppression: TapSuppressionController::new(
                config.touchscreen_tap_suppression,
            ),
            fling_curve: None,
            current_fling_parameters: ActiveFlingParameters::default(),
            last_progress_time: TimeTicks::new(),
            last_seen_scroll_update: TimeTicks::new(),
            last_wheel_event_consumed: false,
            sequence: FlingSequence::default(),
        }
    }
    pub fn fling_in_progress(&self) -> bool {
        self.fling_curve.is_some()
    }
    pub fn CurrentFlingVelocity(&self) -> Vector2dF {
        self.current_fling_parameters.velocity
    }
    pub(super) fn ContactStoppedMotion(&mut self, sample: TimeTicks) {
        self.touchscreen_tap_suppression
            .GestureFlingCancelStoppedFling(sample);
    }
    pub(super) fn TouchPanEnded(&mut self, id: u32, travel: [Option<f64>; 2], stretched: bool) {
        self.ended_pan = Some(EndedPan { id, travel, stretched });
    }
    pub(super) fn ResetTouchFlingGain(&mut self) {
        self.scroll_view_booster.reset_target();
    }
    fn use_scroll_view(&self, event: &WebGestureEvent) -> bool {
        self.config.use_scroll_view_gestures
            && event.SourceDevice() == GestureDevice::kTouchscreen
            && matches!(
                event.primary_pointer_type,
                PointerType::kTouch | PointerType::kUnknown
            )
    }
    pub fn OnWheelEventAck(&mut self, result: InputEventResultState) {
        self.last_wheel_event_consumed = result == InputEventResultState::kConsumed;
    }
    pub fn ShouldSuppressMouseDown(&mut self, now: TimeTicks) -> bool {
        self.touchpad_tap_suppression.ShouldSuppressMouseDown(now)
    }
    pub fn ShouldSuppressMouseUp(&self) -> bool {
        self.touchpad_tap_suppression.ShouldSuppressMouseUp()
    }

    // Source .cc:62-154. Every incoming gesture passes this owner, including
    // non-scroll taps, so cancellation suppression and boosting stay ordered.
    pub fn ObserveAndMaybeConsumeGestureEvent(
        &mut self,
        event: &WebGestureEvent,
        now: TimeTicks,
        viewport_empty: bool,
    ) -> FlingControllerOutput {
        let mut output = FlingControllerOutput::default();
        if event.GetType() == Type::kGestureFlingCancel && !self.fling_in_progress() {
            output.consumed = true;
        } else {
            let filtered = match event.GetType() {
                Type::kGestureFlingCancel => {
                    if event.SourceDevice() == GestureDevice::kTouchscreen {
                        // A new touch can brake on the input thread while its
                        // TapDown waits for a DOM ACK. Compare sample times.
                        self.ContactStoppedMotion(event.TimeStamp());
                    } else if event.SourceDevice() == GestureDevice::kTouchpad {
                        self.touchpad_tap_suppression
                            .GestureFlingCancelStoppedFling(now);
                    }
                    false
                }
                Type::kGestureTapDown
                | Type::kGestureShowPress
                | Type::kGestureTapUnconfirmed
                | Type::kGestureTapCancel
                | Type::kGestureTap
                | Type::kGestureDoubleTap
                | Type::kGestureLongPress
                | Type::kGestureLongTap
                | Type::kGestureTwoFingerTap => {
                    event.SourceDevice() == GestureDevice::kTouchscreen
                        && self
                            .touchscreen_tap_suppression
                            .FilterTouchscreenTapEvent(event.GetType(), event.TimeStamp())
                }
                _ => false,
            };
            if filtered {
                output.consumed = true;
            } else {
                match event.GetType() {
                    Type::kGestureScrollUpdate => {
                        self.last_seen_scroll_update = event.TimeStamp();
                    }
                    Type::kGestureScrollBegin | Type::kGestureScrollEnd => {
                        self.last_seen_scroll_update = TimeTicks::new()
                    }
                    _ => {}
                }
                if self.use_scroll_view(event) {
                    match event.GetType() {
                        Type::kGestureFlingCancel
                            if matches!(self.fling_curve, Some(ActiveCurve::ScrollView { .. })) =>
                        {
                            self.scroll_view_booster.interrupt(
                                event,
                                self.current_fling_parameters.fling_start_event_time,
                            );
                        }
                        Type::kGestureScrollUpdate => self.scroll_view_booster.update(event),
                        Type::kGestureScrollEnd | Type::kGesturePinchBegin => {
                            self.scroll_view_booster = ScrollViewFlingBooster::default()
                        }
                        _ => {}
                    }
                } else {
                    self.fling_booster.ObserveGestureEvent(event);
                }
                if event.GetType() == Type::kGestureFlingStart {
                    self.ProcessGestureFlingStart(event, now, viewport_empty, &mut output);
                    output.consumed = true;
                } else if event.GetType() == Type::kGestureFlingCancel {
                    self.EndCurrentFling(event.TimeStamp(), &mut output);
                    output.consumed = true;
                }
            }
        }
        if output.consumed {
            output.acknowledged = Some(event.clone());
        }
        output.sequence = self.sequence;
        output
    }
    // Source .cc:156-207,414-465. The active curve is replaced at the same
    // point as the source; GFC deliberately preserves the booster.
    fn ProcessGestureFlingStart(
        &mut self,
        event: &WebGestureEvent,
        now: TimeTicks,
        viewport_empty: bool,
        output: &mut FlingControllerOutput,
    ) {
        if event.SourceDevice() == GestureDevice::kTouchpad && self.last_wheel_event_consumed {
            return;
        }
        debug_assert!(matches!(
            event.SourceDevice(),
            GestureDevice::kTouchscreen
                | GestureDevice::kTouchpad
                | GestureDevice::kSyntheticAutoscroll
        ));
        let scroll_view = self.use_scroll_view(event);
        let mut fling = event.data.fling_start;
        let velocity = if scroll_view {
            // The pan recognizer already estimated release velocity. Only
            // displacement can inherit gain from an interrupted touch fling.
            self.fling_booster.Reset();
            let end = self.ended_pan.take().filter(|p| p.id == event.unique_touch_event_id);
            if let Some(axes) = end.as_ref().map(|p| p.travel) {
                if axes[0].is_none() {
                    fling.velocity_x = 0.;
                }
                if axes[1].is_none() {
                    fling.velocity_y = 0.;
                }
            }
            // UIKitCore 23D8133 _endPanNormal: 0x16f441c..0x16f44bc.
            // An inward fling from outside the bounds can still run, but
            // cannot inherit gain or seed the next sequence.
            if end.as_ref().is_some_and(|p| p.stretched) {
                self.scroll_view_booster = ScrollViewFlingBooster::default();
            } else {
                self.scroll_view_booster.release_on_target(event, fling, end.map(|p| p.travel));
            }
            Vector2dF::new(fling.velocity_x, fling.velocity_y)
        } else {
            self.scroll_view_booster = ScrollViewFlingBooster::default();
            self.fling_booster.GetVelocityForFlingStart(event)
        };
        self.sequence = FlingSequence {
            unique_touch_event_id: event.unique_touch_event_id,
            primary_unique_touch_event_id: event.primary_unique_touch_event_id,
        };
        self.current_fling_parameters = ActiveFlingParameters {
            pending_delta: Vector2dF::default(),
            velocity,
            point: event.PositionInWidget(),
            global_point: event.PositionInScreen(),
            modifiers: event.GetModifiers(),
            source_device: event.SourceDevice(),
            frame_scale: event.FrameScale(),
            frame_translate: event.FrameTranslate(),
            start_time: if scroll_view {
                // The hardware timestamp is for velocity. Deceleration
                // starts when the release reaches the input owner.
                now
            } else if event.SourceDevice() == GestureDevice::kSyntheticAutoscroll
                || self.last_seen_scroll_update.is_null()
            {
                event.TimeStamp()
            } else {
                self.last_seen_scroll_update
            },
            fling_start_event_time: event.TimeStamp(),
        };
        if ((velocity.x() == 0. && velocity.y() == 0.)
            && event.SourceDevice() != GestureDevice::kSyntheticAutoscroll)
            || viewport_empty
        {
            self.fling_booster.Reset();
            self.scroll_view_booster = ScrollViewFlingBooster::default();
            self.EndCurrentFling(
                if viewport_empty {
                    self.last_seen_scroll_update
                } else {
                    event.TimeStamp()
                },
                output,
            );
            return;
        }
        self.fling_curve = Some(if scroll_view {
            ActiveCurve::ScrollView {
                curve: ScrollViewFlingCurve::new(
                    fling.routed_pan_velocity(),
                    self.config.deceleration_rate,
                ),
                clock: ScrollViewFlingClock::Lift {
                    first_step: fling.first_step,
                    lift_time: fling.lift_time,
                },
                release_velocity_ratio: {
                    let minimum = f64::from(fling.minimum_velocity);
                    (minimum > 0.).then(|| fling.routed_current_velocity().map(|v| v / minimum))
                },
            }
        } else {
            ActiveCurve::Platform(WebGestureCurveImpl::CreateFromDefaultPlatformCurve(
                event.SourceDevice(),
                velocity,
                self.config.deceleration_rate,
            ))
        });
        self.last_progress_time = TimeTicks::new();
        if self.config.progress_fling_on_fling_start && !scroll_view {
            self.ProgressFlingInto(now, None, None, output);
        } else {
            output.needs_animation_frame = true;
        }
    }
    pub fn ProgressFling(
        &mut self,
        now: TimeTicks,
        first_coalesced_frame_begin_time: Option<TimeTicks>,
    ) -> FlingControllerOutput {
        self.progress(now, first_coalesced_frame_begin_time, None)
    }

    pub(super) fn progress(
        &mut self,
        now: TimeTicks,
        first: Option<TimeTicks>,
        frame: Option<(&BeginFrameArgs, bool)>,
    ) -> FlingControllerOutput {
        let mut output = FlingControllerOutput::default();
        self.ProgressFlingInto(now, first, frame, &mut output);
        output.sequence = self.sequence;
        output
    }
    // Source .cc:209-271. Signed source ticks are used without clock rebasing.
    fn ProgressFlingInto(
        &mut self,
        now: TimeTicks,
        first: Option<TimeTicks>,
        frame: Option<(&BeginFrameArgs, bool)>,
        output: &mut FlingControllerOutput,
    ) {
        let curve = match &mut self.fling_curve {
            None => return,
            Some(ActiveCurve::Platform(curve)) => curve,
            Some(ActiveCurve::ScrollView {
                curve,
                clock,
                release_velocity_ratio,
            }) => {
                output.needs_animation_frame = true;
                let Some(duration) = clock.advance(now, frame, &self.current_fling_parameters)
                else {
                    return;
                };
                let gain = self.scroll_view_booster.gain();
                let (active, delta, velocity) = curve.advance(duration, gain);
                self.current_fling_parameters.velocity = velocity;
                // Even a sub-0.1 DIP step can carry an inward boundary release.
                // Keep its exact interval for the compositor's impact split.
                if delta.x() != 0. || delta.y() != 0. {
                    let step = TouchFlingStep {
                        frame_time: now,
                        duration,
                        deceleration_rate: self.config.deceleration_rate.value(),
                        gain,
                        release_velocity_ratio: release_velocity_ratio.take(),
                    };
                    self.GenerateAndSendFlingProgressEvents(now, delta, Some(step), output);
                }
                if !active {
                    self.scroll_view_booster = ScrollViewFlingBooster::default();
                    self.EndCurrentFling(now, output);
                }
                return;
            }
        };
        if self.last_progress_time.is_null() {
            if self.current_fling_parameters.start_time.is_null() {
                self.current_fling_parameters.start_time = now;
                output.needs_animation_frame = true;
                return;
            }
            if now.ToInternalValue()
                >= self.current_fling_parameters.start_time.ToInternalValue() + 33_333
            {
                self.current_fling_parameters.start_time =
                    TimeTicks::FromInternalValue(now.ToInternalValue() - 16_666);
            }
        }
        if now < self.last_progress_time || now <= self.current_fling_parameters.start_time {
            output.needs_animation_frame = true;
            return;
        }
        let mut delta = Vector2dF::default();
        let elapsed = (now.ToInternalValue()
            - self.current_fling_parameters.start_time.ToInternalValue())
            as f64
            / 1_000_000.;
        let active = curve.Advance(
            elapsed,
            &mut self.current_fling_parameters.velocity,
            &mut delta,
        );
        // components/input/fling_controller.cc:28-34,251-270. Keep the
        // minimum dispatch delta, but accumulate the exponential tail instead
        // of discarding more distance at higher refresh rates. Flush the
        // last visible step before ScrollEnd even when a frame was skipped.
        delta += self.current_fling_parameters.pending_delta;
        if delta.x().abs() > 0.1 || delta.y().abs() > 0.1 {
            let generation = if self.last_progress_time.is_null()
                && self.config.resample_scroll_events_for_fling
            {
                self.current_fling_parameters.fling_start_event_time
            } else {
                first.unwrap_or(now)
            };
            // Preserve the integrated interval even if the event timestamp
            // was resampled or several small deltas were accumulated.
            let params = &self.current_fling_parameters;
            let step = (params.source_device == GestureDevice::kTouchscreen).then(|| {
                let start = if self.last_progress_time.is_null() {
                    params.start_time
                } else {
                    self.last_progress_time
                };
                TouchFlingStep {
                    frame_time: now,
                    duration: Duration::from_micros(
                        now.ToInternalValue().abs_diff(start.ToInternalValue()),
                    ),
                    deceleration_rate: self.config.deceleration_rate.value(),
                    gain: [1.; 2],
                    release_velocity_ratio: None,
                }
            });
            self.GenerateAndSendFlingProgressEvents(generation, delta, step, output);
            self.last_progress_time = now;
            self.current_fling_parameters.pending_delta = Vector2dF::default();
        } else {
            self.current_fling_parameters.pending_delta = delta;
        }
        if !active
            && self.current_fling_parameters.source_device != GestureDevice::kSyntheticAutoscroll
        {
            self.fling_booster.Reset();
            self.EndCurrentFling(now, output);
            return;
        }
        output.needs_animation_frame = self.fling_curve.is_some();
    }
    pub fn StopFling(&mut self, now: TimeTicks) -> FlingControllerOutput {
        self.fling_booster.Reset();
        self.scroll_view_booster = ScrollViewFlingBooster::default();
        let mut output = FlingControllerOutput::default();
        if self.fling_in_progress() {
            self.EndCurrentFling(now, &mut output);
        }
        output.sequence = self.sequence;
        output
    }
    // Source .cc:280-334. Generated values are canonical; adapters must not
    // round-trip them through a host projection and ToWebEvent.
    fn GenerateWheel(&self, now: TimeTicks, delta: Vector2dF, phase: Phase) -> GeneratedFlingEvent {
        let p = &self.current_fling_parameters;
        let mut event = WebMouseWheelEvent::new(Type::kMouseWheel, p.modifiers, now);
        event.delta_units = ScrollGranularity::kScrollByPrecisePixel;
        event.delta_x = delta.x();
        event.delta_y = delta.y();
        event.momentum_phase = phase;
        event.has_synthetic_phase = true;
        event
            .mouse_event
            .pointer_properties
            .SetPositionInWidget(p.point);
        event
            .mouse_event
            .pointer_properties
            .SetPositionInScreen(p.global_point);
        event.dispatch_type = DispatchType::kEventNonBlocking;
        event.SetFrameScale(p.frame_scale);
        event.SetFrameTranslate(p.frame_translate);
        GeneratedFlingEvent::Wheel(event)
    }
    fn GenerateGesture(
        &self,
        now: TimeTicks,
        event_type: Type,
        delta: Vector2dF,
        step: Option<TouchFlingStep>,
    ) -> GeneratedFlingEvent {
        let p = &self.current_fling_parameters;
        let mut event = WebGestureEvent::new(event_type, p.modifiers, now, p.source_device);
        event.SetPositionInWidget(p.point);
        event.SetPositionInScreen(p.global_point);
        event.primary_pointer_type = PointerType::kTouch;
        event.SetFrameScale(p.frame_scale);
        event.SetFrameTranslate(p.frame_translate);
        if event_type == Type::kGestureScrollUpdate {
            event.data.scroll_update.fling_step = step;
            event.data.scroll_update.delta_x = delta.x();
            event.data.scroll_update.delta_y = delta.y();
            event.data.scroll_update.delta_x_unconstrained = delta.x();
            event.data.scroll_update.delta_y_unconstrained = delta.y();
            event.data.scroll_update.inertial_phase = InertialPhaseState::kMomentum;
        } else {
            debug_assert_eq!(event_type, Type::kGestureScrollEnd);
            event.data.scroll_end.inertial_phase = InertialPhaseState::kMomentum;
            event.data.scroll_end.generated_by_fling_controller = true;
        }
        GeneratedFlingEvent::Gesture(event)
    }
    // Source .cc:336-413. Touchpad produces Wheel; touchscreen/autoscroll GSU.
    fn GenerateAndSendFlingProgressEvents(
        &mut self,
        now: TimeTicks,
        delta: Vector2dF,
        step: Option<TouchFlingStep>,
        output: &mut FlingControllerOutput,
    ) {
        output
            .generated
            .push(match self.current_fling_parameters.source_device {
                GestureDevice::kTouchpad => self.GenerateWheel(
                    now,
                    delta,
                    if self.last_progress_time.is_null() {
                        Phase::kPhaseBegan
                    } else {
                        Phase::kPhaseChanged
                    },
                ),
                GestureDevice::kTouchscreen | GestureDevice::kSyntheticAutoscroll => {
                    self.GenerateGesture(now, Type::kGestureScrollUpdate, delta, step)
                }
                _ => panic!("unsupported fling source device"),
            });
        self.fling_booster
            .ObserveProgressFling(self.current_fling_parameters.velocity);
    }
    fn EndCurrentFling(&mut self, now: TimeTicks, output: &mut FlingControllerOutput) {
        self.last_progress_time = TimeTicks::new();
        output
            .generated
            .push(match self.current_fling_parameters.source_device {
                GestureDevice::kTouchpad => {
                    self.GenerateWheel(now, Vector2dF::default(), Phase::kPhaseEnded)
                }
                GestureDevice::kTouchscreen | GestureDevice::kSyntheticAutoscroll => {
                    self.GenerateGesture(now, Type::kGestureScrollEnd, Vector2dF::default(), None)
                }
                _ => panic!("unsupported fling source device"),
            });
        self.current_fling_parameters = ActiveFlingParameters::default();
        output.stopped_flinging = self.fling_curve.is_some();
        self.fling_curve = None;
        output.needs_animation_frame = false;
    }
}
