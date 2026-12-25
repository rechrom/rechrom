// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// ui/events/gesture_detection/gesture_provider.cc:403-487,766-840.
// Per-widget replacement for directional snapping and radial slop. The
// gesture detector still owns the touch sequence, tap, pinch and ACK path.
// Native policy from the iOS 18.6 (22G86) observations in §§3–6, 8.3, 9.5.
use super::gesture_configuration::GestureProviderConfig;
use super::velocity_tracker::{sample_time, PanVelocity, VelocityTracker};
use crate::host::{HostPan, TouchDelivery};
use crate::public::common::input::web_gesture_event::FlingStart;
use crate::public::common::input::web_input_event::Type;
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::ui::events::gestures::fling_curve::ScrollViewFlingCurve;
use std::collections::VecDeque;
use std::time::Duration;

#[derive(Default)]
pub(super) struct ScrollViewPan {
    translation: [f64; 2],
    travel: [f64; 2],
    use_touch_travel: Option<[bool; 2]>,
    started: [bool; 2],
    // Only the cumulative pan samples share a coordinate system. Historical
    // and multi-contact positions stay in VelocityTracker, keyed by touch ID.
    samples: VecDeque<(f64, [f64; 2])>,
    last_delivery: Option<std::time::Instant>,
}

impl ScrollViewPan {
    // Raw samples always stay keyed by contact. Native translations are
    // comparable only within one pan origin, never across a hand-off.
    pub(super) fn track(&mut self, e: &WebTouchEvent, raw: &mut VelocityTracker, multiple: bool) {
        if e.GetType() == Type::kTouchStart {
            if e.IsTouchSequenceStart() {
                if let Some(pan) = e.pan.filter(|_| e.touches_length == 1) {
                    self.record(pan);
                }
            } else {
                self.hand_off();
            }
        }
        if !multiple && e.pan.is_some_and(|p| p.rebased) {
            raw.Clear();
        }
        raw.AddMovement(e, true);
    }

    fn record(&mut self, pan: HostPan) -> bool {
        if !pan.sample_time.is_finite() || !pan.translation.iter().all(|v| v.is_finite()) {
            return false;
        }
        if let Some(&(time, _)) = self.samples.back() {
            if pan.sample_time < time {
                return false;
            }
            if pan.sample_time == time {
                self.samples.pop_back();
            }
        }
        if self.samples.len() == 4 {
            self.samples.pop_front();
        }
        self.samples.push_back((pan.sample_time, pan.translation));
        true
    }

    // On a pointer change the detector resets last_focus to the new centroid.
    // Continue accumulating its increments without charging slop again.
    fn hand_off(&mut self) {
        self.samples.clear();
        self.last_delivery = None;
        self.use_touch_travel = None;
    }

    pub(super) fn update(
        &mut self,
        e: &WebTouchEvent,
        multiple: bool,
        focus_delta: (f32, f32),
        slop: f32,
    ) -> (f32, f32) {
        let slop = f64::from(slop);
        let movement = [f64::from(focus_delta.0), f64::from(focus_delta.1)];
        let mut translation = self.translation;
        for i in 0..2 {
            self.travel[i] += movement[i];
            translation[i] += movement[i];
        }
        if let Some(host) = e.pan.filter(|p| p.recognized) {
            if host.rebased {
                self.samples.clear();
                self.use_touch_travel = None;
            }
            // A surviving finger can build a fresh velocity window.
            // Its new pan origin must never move the existing drag.
            if e.touches_length == 1 && !self.record(host) {
                return (0., 0.);
            }
            if !multiple {
                translation = host.translation;
                // Recover travel at recognition, even if Began and Changed
                // arrived together. If neither axis had crossed slop, the
                // translation already starts at down. A rebase discards
                // earlier motion on the still-pending axis only.
                self.use_touch_travel.get_or_insert_with(|| {
                    let crossed = [
                        (self.travel[0] - translation[0]).abs() >= slop,
                        (self.travel[1] - translation[1]).abs() >= slop,
                    ];
                    if host.rebased {
                        crossed
                    } else {
                        [crossed[0] || crossed[1]; 2]
                    }
                });
            }
        } else if !multiple && (e.pan.is_some() || !self.samples.is_empty()) {
            return (0., 0.);
        }
        // Only delivered actions advance the release clock. A stationary
        // action still counts, regardless of the position source.
        if let Some(delivery) = e.delivery {
            self.last_delivery = Some(delivery.time);
        }
        let use_touch = self.use_touch_travel.unwrap_or_default();
        let mut delta = [0.; 2];
        for i in 0..2 {
            let t = translation[i];
            let distance = if use_touch[i] { self.travel[i] } else { t };
            if self.started[i] {
                delta[i] = if use_touch[i] {
                    movement[i]
                } else {
                    t - self.translation[i]
                };
            } else if t == 0. {
                continue;
            } else if (distance - t).abs() >= slop && distance * t < 0. {
                // Reversal just after recognition, back inside the slop.
                self.started[i] = true;
                delta[i] = t;
            } else if distance.abs() >= slop {
                self.started[i] = true;
                delta[i] = t.abs().min(distance.abs() - slop).copysign(t);
            }
        }
        self.translation = translation;
        (delta[0] as f32, delta[1] as f32)
    }

    // UIScrollView _endPanNormal: (iOS 18.6, UIKitCore 0x1358ad0, 0x1358d1c).
    // Test the current pan against the threshold before applying the second
    // blend. Only the compositor knows whether a slow release is stretched.
    pub(super) fn release(
        &self,
        e: &WebTouchEvent,
        raw: &VelocityTracker,
        multiple: bool,
        scrolling: bool,
        config: &GestureProviderConfig,
    ) -> Option<FlingStart> {
        let velocity = if scrolling {
            self.velocity(e, raw, multiple)
        } else if let Some(host) = e.pan {
            // A short flick may first be recognized at lift.
            let v = host.release_velocity.filter(|_| host.recognized)?;
            PanVelocity {
                current: v,
                release: v,
            }
        } else if e.delivery.is_some() && self.samples.is_empty() {
            raw.lift_velocity(e, self.travel, config.touch_slop)?
        } else {
            return None;
        };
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
        let fast = current[0].hypot(current[1]) as f32 >= config.minimum_fling_velocity;
        let first_step = e.delivery.and_then(|end| self.first_step(end));
        if !fast && (!scrolling || first_step.is_none()) {
            return None;
        }
        Some(FlingStart {
            pan_velocity: Some(release),
            current_pan_velocity: Some(current),
            velocity_x: vx,
            velocity_y: vy,
            first_step,
            requires_stretch: !fast,
            ..Default::default()
        })
    }

    fn velocity(&self, e: &WebTouchEvent, raw: &VelocityTracker, multiple: bool) -> PanVelocity {
        let mut v = if self.samples.is_empty() || (multiple && self.samples.len() < 4) {
            raw.PanVelocity(e.touches[0].pointer_properties.id, sample_time(e))
        } else {
            let release = e.pan.map_or_else(|| sample_time(e), |p| p.sample_time);
            PanVelocity::estimate(self.samples.iter().rev().copied(), release)
        };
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
