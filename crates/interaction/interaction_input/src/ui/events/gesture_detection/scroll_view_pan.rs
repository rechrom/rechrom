// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// ui/events/gesture_detection/gesture_provider.cc:403-487,766-840.
// Per-widget replacement for directional snapping and radial slop. The
// gesture detector still owns the touch sequence, tap, pinch and ACK path.
// Native policy from the iOS 18.6 (22G86) observations in §§3–6, 8.3, 9.5.
use super::gesture_configuration::GestureProviderConfig;
use super::velocity_tracker::{sample_time, VelocityTracker};
use crate::host::input_event::{TouchArbitration, TouchArbitrationChange};
use crate::host::TouchDelivery;
use crate::public::common::input::web_gesture_event::{FlingStart, PanMotion, PanVelocity};
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::ui::events::gestures::fling_curve::ScrollViewFlingCurve;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ScrollViewPan {
    travel: [f64; 2],
    recognized: bool,
    // Permission and the request for Began are independent. Crossing
    // slop and interrupting active deceleration both request Began.
    pending: bool,
    begin_requested: bool,
    pending_velocity: [f64; 2],
    motion: PanMotion,
    actions: PanVelocity,
    last_action_time: Option<Instant>,
}

impl ScrollViewPan {
    // Changing the focus starts a fresh velocity pair without recharging slop.
    pub(super) fn hand_off(&mut self) {
        self.last_action_time = None;
        self.actions = PanVelocity::default();
    }

    pub(super) fn recognized(&self) -> bool {
        self.recognized
    }

    pub(super) fn pending(&self) -> bool {
        self.pending
    }

    pub(super) fn request_begin(&mut self) {
        self.begin_requested = true;
    }

    pub(super) fn set_arbitration(&mut self, change: TouchArbitrationChange) {
        match change.state {
            TouchArbitration::Pending => self.pending = true,
            // New requests no longer wait. An earlier request stays
            // blocked until the host actually applies the grant.
            TouchArbitration::GrantQueued if !self.begin_requested => self.pending = false,
            TouchArbitration::Granted if self.pending => {
                self.pending = false;
                // Catching inertia requests Began on down. The grant
                // resets the origin even if neither axis has crossed slop.
                if self.begin_requested {
                    // Even with zero travel, Began is a pan action at
                    // grant time, not at the earlier blocked move.
                    self.rebase();
                    self.observe(self.pending_velocity, Some(change.time));
                }
            }
            _ => {}
        }
    }

    fn rebase(&mut self) {
        // Only a blocked pan changes origin. Preserve recognition across a
        // reversal. Catching inertia alone has not crossed slop yet.
        self.travel = [0.; 2];
        self.hand_off();
    }

    // UIKitCore 23D8133 handlePan: 0x16f6550..0x16f658c and
    // _updatePanGesture 0x16f1f98. Began starts a fresh pair even when
    // catching a fling. Pending samples feed the recognizer, not this pair.
    fn observe(&mut self, current: [f64; 2], time: Option<Instant>) {
        self.last_action_time = time;
        self.actions.previous = std::mem::replace(&mut self.actions.current, current);
        self.motion.observe(current);
    }

    pub(super) fn update(
        &mut self,
        e: &WebTouchEvent,
        focus_delta: (f32, f32),
        slop: f32,
        raw: &VelocityTracker,
    ) -> (f32, f32) {
        let mut delta = focus_delta;
        if !self.recognized {
            self.travel[0] += f64::from(focus_delta.0);
            self.travel[1] += f64::from(focus_delta.1);
            let slop = f64::from(slop);
            if self.travel[0].abs().max(self.travel[1].abs()) < slop {
                return (0., 0.);
            }
            // UIKitCore 23D8133 _removeHysteresisFromTranslation (0xc79168)
            // clips both components once. Subsequent moves track the full
            // centroid, even on the axis that did not trigger recognition.
            let [x, y] = self.travel.map(|v| (v.abs() - slop).max(0.).copysign(v));
            delta = (x as f32, y as f32);
            self.recognized = true;
            self.request_begin();
        }
        let current = raw.PanVelocity(e.touches[0].pointer_properties.id, sample_time(e)).current;
        if self.pending() {
            self.pending_velocity = current;
            return (0., 0.);
        }
        self.observe(current, e.delivery.map(|delivery| delivery.time));
        delta
    }

    // UIScrollView _endPanNormal: (iOS 18.6, UIKitCore 0x1358ad0, 0x1358d1c).
    // Test the current pan against the threshold before applying the second
    // blend. Only the compositor knows whether a slow release is stretched.
    pub(super) fn release(
        &self,
        e: &WebTouchEvent,
        raw: &VelocityTracker,
        scrolling: bool,
        config: &GestureProviderConfig,
    ) -> Option<FlingStart> {
        if self.pending() {
            return None;
        }
        // A grant can rebase a recognized pan just before lift, with no
        // scroll delta delivered yet. Only an unrecognized pan needs UP
        // to cross slop and contribute a new velocity sample.
        let velocity = if !self.recognized() {
            e.delivery?;
            raw.lift_velocity(e, self.travel, config.touch_slop)?
        } else if config.velocity_from_deliveries {
            // UIKitCore 23D8133 touchesEnded: 0xc79cf4 and _endPanNormal:
            // 0x16f43e8. Lift reads the last pan action without aging it.
            self.actions
        } else {
            raw.PanVelocity(e.touches[0].pointer_properties.id, sample_time(e))
        };
        let current = velocity.current;
        let release = velocity.release(config.maximum_fling_velocity);
        if !release.iter().all(|v| v.is_finite()) {
            return None;
        }
        let [vx, vy] = release.map(|v| v as f32);
        if vx.abs().max(vy.abs()) <= ScrollViewFlingCurve::STOP_SPEED as f32 {
            return None;
        }
        let first_step = e.delivery.and_then(|end| self.first_step(end));
        // Only a release without a delivered drag can be ruled out here.
        // The latched scroller decides which axes count and sees the final stretch.
        if (!scrolling || first_step.is_none())
            && current[0].hypot(current[1]) < f64::from(config.minimum_fling_velocity)
        {
            return None;
        }
        Some(FlingStart {
            pan_motion: self.motion,
            pan_velocity: Some(velocity),
            maximum_velocity: config.maximum_fling_velocity,
            velocity_x: vx,
            velocity_y: vy,
            first_step,
            lift_time: e.delivery.map(|d| d.time),
            minimum_velocity: config.minimum_fling_velocity,
            ..Default::default()
        })
    }

    // UIKitCore 23D8133 _updatePanGesture 0x16f2ab4 records media time.
    // _endPanNormal: 0x16f4244..0x16f4298 compares the gap to the last
    // action with strict bounds in maximum-refresh periods.
    fn first_step(&self, end: TouchDelivery) -> Option<Duration> {
        let fps = end.refresh_rate;
        if !(fps.is_finite() && fps > 0.) {
            return None;
        }
        if let Some(previous) = self.last_action_time {
            let periods = end.time.saturating_duration_since(previous).as_secs_f64() * fps;
            if periods > 0.8 && periods < 2.4 {
                return Duration::try_from_secs_f64(1. / fps).ok();
            }
        }
        Some(Duration::ZERO)
    }
}
