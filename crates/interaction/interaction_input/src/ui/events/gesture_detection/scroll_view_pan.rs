// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// ui/events/gesture_detection/gesture_provider.cc:403-487,766-840.
// Per-widget replacement for directional snapping and radial slop. The
// gesture detector still owns the touch sequence, tap, pinch and ACK path.
// Native policy from the iOS 18.6 (22G86) observations in §§3–6, 8.3, 9.5.
use super::gesture_configuration::GestureProviderConfig;
use super::velocity_tracker::{sample_time, PanVelocity, VelocityTracker};
use crate::host::input_event::TouchArbitration;
use crate::host::TouchDelivery;
use crate::public::common::input::web_gesture_event::{FlingStart, PanMotion};
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::ui::events::gestures::fling_curve::ScrollViewFlingCurve;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ScrollViewPan {
    travel: [f64; 2],
    started: [bool; 2],
    // Permission and the request for Began are independent. Crossing
    // slop and interrupting active deceleration both request Began.
    pending: bool,
    begin_requested: bool,
    pending_velocity: [f64; 2],
    motion: PanMotion,
    has_previous_action: bool,
    last_delivery: Option<Instant>,
}

impl ScrollViewPan {
    // The detector resets the focus when another contact joins. Keep
    // crossed axes active, but start a new sequence of velocity actions.
    pub(super) fn hand_off(&mut self) {
        self.last_delivery = None;
        self.has_previous_action = false;
    }

    pub(super) fn recognized(&self) -> bool {
        self.started.contains(&true)
    }

    pub(super) fn pending(&self) -> bool {
        self.pending
    }

    pub(super) fn request_begin(&mut self) {
        self.begin_requested = true;
    }

    pub(super) fn set_arbitration(&mut self, event: TouchArbitration) {
        match event {
            TouchArbitration::Pending => self.pending = true,
            // New requests no longer wait. An earlier request stays
            // blocked until the host actually applies the grant.
            TouchArbitration::GrantQueued if !self.begin_requested => self.pending = false,
            TouchArbitration::Granted if self.pending => {
                self.pending = false;
                // Catching inertia requests Began on down. The grant
                // resets the origin even if neither axis has crossed slop.
                if self.begin_requested {
                    // A recognized axis still contributes its velocity.
                    self.motion.observe(self.pending_velocity);
                    self.rebase();
                }
            }
            _ => {}
        }
    }

    fn rebase(&mut self) {
        // Only a blocked pan changes origin. Keep crossed axes active so
        // the next move (even a reversal) pays no second slop charge.
        self.travel = [0.; 2];
        self.hand_off();
    }

    pub(super) fn update(
        &mut self,
        e: &WebTouchEvent,
        focus_delta: (f32, f32),
        slop: f32,
        raw: &VelocityTracker,
    ) -> (f32, f32) {
        let slop = f64::from(slop);
        let movement = [f64::from(focus_delta.0), f64::from(focus_delta.1)];
        let was_recognized = self.recognized();
        let mut delta = [0.; 2];
        for i in 0..2 {
            self.travel[i] += movement[i];
            if self.started[i] {
                delta[i] = movement[i];
            } else if self.travel[i].abs() >= slop {
                self.started[i] = true;
                delta[i] = (self.travel[i].abs() - slop).copysign(self.travel[i]);
            }
        }
        if !self.recognized() {
            return (0., 0.);
        }
        self.request_begin();
        let current = self.velocity(e, raw).current;
        if self.pending() {
            self.pending_velocity = current;
            return (0., 0.);
        }
        self.motion.observe(current);
        // Pre-slop samples still contribute to velocity. Only a delivered
        // pan action can start the interval used by the release step.
        self.has_previous_action = was_recognized;
        self.last_delivery = e.delivery.map(|delivery| delivery.time);
        (delta[0] as f32, delta[1] as f32)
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
        let mut velocity = if self.recognized() {
            self.velocity(e, raw)
        } else if e.delivery.is_some() {
            raw.lift_velocity(e, self.travel, config.touch_slop)?
        } else {
            return None;
        };
        // The pan tracker can use pre-slop samples to estimate current
        // velocity. The scroll view can only blend two recognized actions.
        if config.velocity_from_deliveries && !self.has_previous_action {
            velocity.release = velocity.current;
        }
        let maximum = f64::from(config.maximum_fling_velocity);
        if !velocity.release.iter().all(|v| v.is_finite()) {
            return None;
        }
        let release = velocity.release.map(|v| v.clamp(-maximum, maximum));
        let [vx, vy] = release.map(|v| v as f32);
        if vx.abs().max(vy.abs()) <= ScrollViewFlingCurve::STOP_SPEED as f32 {
            return None;
        }
        let current = std::array::from_fn(|i| {
            if release[i] == 0. {
                0.
            } else {
                velocity.current[i].clamp(-maximum, maximum)
            }
        });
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
            pan_velocity: Some(release),
            current_pan_velocity: Some(current),
            velocity_x: vx,
            velocity_y: vy,
            first_step,
            lift_time: e.delivery.map(|d| d.time),
            minimum_velocity: config.minimum_fling_velocity,
            ..Default::default()
        })
    }

    fn velocity(&self, e: &WebTouchEvent, raw: &VelocityTracker) -> PanVelocity {
        let mut v = raw.PanVelocity(e.touches[0].pointer_properties.id, sample_time(e));
        for i in 0..2 {
            if !self.started[i] {
                v.current[i] = 0.;
                v.release[i] = 0.;
            }
        }
        v
    }

    // UIScrollView _endPanNormal: (UIKitCore 0x1358834, 0x1358f50). Only
    // delivery times tell whether the release crossed a display update.
    fn first_step(&self, end: TouchDelivery) -> Option<Duration> {
        let fps = end.refresh_rate;
        if !(fps.is_finite() && fps > 0.) {
            return None;
        }
        if let Some(previous) = self.last_delivery {
            let periods = end.time.saturating_duration_since(previous).as_secs_f64() * fps;
            if periods > 0.8 && periods < 2.4 {
                return Duration::try_from_secs_f64(1. / fps).ok();
            }
        }
        Some(Duration::ZERO)
    }
}
