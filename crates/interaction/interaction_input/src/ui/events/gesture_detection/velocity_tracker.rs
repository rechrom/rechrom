// Copyright 2014 The Chromium Authors. BSD-style license.
// Chromium: ui/events/velocity_tracker/velocity_tracker.cc:267-375,488-668.
// Raw digitizer samples stay keyed by touch ID through a pointer hand-off.
use crate::public::common::input::web_input_event::Type;
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::public::common::input::web_touch_point::TouchState;
use std::collections::{HashMap, VecDeque};

// Keep the original clock for native intervals. TimeTicks is the scheduling
// clock, rounded to microseconds when the event crosses the widget boundary.
pub(super) fn sample_time(e: &WebTouchEvent) -> f64 {
    e.sample_time
        .unwrap_or_else(|| e.TimeStamp().ToInternalValue() as f64 / 1_000_000.)
}

struct Movement {
    ticks: i64,
    time: f64,
    x: f64,
    y: f64,
}

#[derive(Default)]
pub(super) struct VelocityTracker {
    samples: HashMap<i32, VecDeque<Movement>>,
    last_time: i64,
    velocity_from_deliveries: bool,
}
impl VelocityTracker {
    pub(super) fn new(velocity_from_deliveries: bool) -> Self {
        Self {
            velocity_from_deliveries,
            ..Default::default()
        }
    }

    pub fn Clear(&mut self) {
        self.samples.clear();
    }
    pub fn AddMovement(&mut self, e: &WebTouchEvent, scroll_view: bool) {
        let t = e.TimeStamp().ToInternalValue();
        match e.GetType() {
            Type::kTouchStart if e.IsTouchSequenceStart() => self.Clear(),
            Type::kTouchStart => {
                for p in &e.touches[..e.touches_length] {
                    if p.state == TouchState::kStatePressed {
                        self.samples.remove(&p.pointer_properties.id);
                    }
                }
            }
            Type::kTouchMove => {
                if !scroll_view && t < self.last_time {
                    return;
                }
                if !scroll_view && t - self.last_time >= 40_000 {
                    self.Clear();
                }
            }
            Type::kTouchEnd => {
                if !scroll_view && t - self.last_time >= 80_000 {
                    self.Clear();
                }
                return;
            }
            _ => return,
        }
        self.last_time = t;
        let time = sample_time(e);
        for p in &e.touches[..e.touches_length] {
            // A stationary contact in another finger's packet is not a new
            // digitizer sample for that ID (including during hand-off).
            if scroll_view && (!time.is_finite() || p.state == TouchState::kStateStationary) {
                continue;
            }
            let xy = p.pointer_properties.PositionInWidget();
            let samples = self.samples.entry(p.pointer_properties.id).or_default();
            if let Some(last) = samples.back() {
                if scroll_view && time < last.time {
                    continue;
                }
                let duplicate = if scroll_view {
                    time == last.time
                } else {
                    t == last.ticks
                };
                // A delivery carries its own sample interval, including a
                // long first interval after a stationary press.
                // After motion has begun, discard the pre-pause velocity
                // before accepting the next movement.
                if scroll_view
                    && time - last.time >= PAN_STOPPED
                    && (!self.velocity_from_deliveries || samples.len() > 1)
                {
                    samples.clear();
                } else if duplicate {
                    samples.pop_back();
                }
            }
            let [x, y] = e
                .sample_position
                .filter(|(id, _)| scroll_view && *id == p.pointer_properties.id)
                .map_or([f64::from(xy.x()), f64::from(xy.y())], |(_, p)| p);
            samples.push_back(Movement {
                ticks: t,
                time,
                x,
                y,
            });
            let limit = if scroll_view { 4 } else { 20 };
            while samples.len() > limit {
                samples.pop_front();
            }
        }
    }
    pub(super) fn PanVelocity(&self, id: i32, release: f64) -> PanVelocity {
        let Some(samples) = self.samples.get(&id) else {
            return PanVelocity::default();
        };
        PanVelocity::estimate(
            samples.iter().rev().map(|p| (p.time, [p.x, p.y])),
            release,
            self.velocity_from_deliveries,
        )
    }

    // A raw contact can first cross slop on UP. Include that point only
    // for this case. Once dragging, the final stationary UP must not dilute
    // the last movement's velocity.
    pub(super) fn lift_velocity(
        &self,
        e: &WebTouchEvent,
        travel: [f64; 2],
        slop: f32,
    ) -> Option<PanVelocity> {
        let pointer = &e.touches[0].pointer_properties;
        let samples = self.samples.get(&pointer.id)?;
        let last = samples.back()?;
        let xy = pointer.PositionInWidget();
        let [x, y] = e
            .sample_position
            .filter(|(id, _)| *id == pointer.id)
            .map_or([f64::from(xy.x()), f64::from(xy.y())], |(_, p)| p);
        let total = [travel[0] + x - last.x, travel[1] + y - last.y];
        if total[0].abs().max(total[1].abs()) <= f64::from(slop) {
            return None;
        }
        let time = sample_time(e);
        let previous = samples.iter().rev().map(|p| (p.time, [p.x, p.y]));
        Some(PanVelocity::estimate(
            std::iter::once((time, [x, y])).chain(previous),
            time,
            self.velocity_from_deliveries,
        ))
    }

    // GestureDetector::OnTouchEvent (gesture_detector.cc:165-463).
    // Preserve the surviving contact's history unless directions conflict.
    // A stale finger must not erase a newer finger's valid movement.
    pub(super) fn PointerUp(&mut self, e: &WebTouchEvent, scroll_view: bool, max: f32) {
        let velocity = |id| {
            if scroll_view {
                self.PanVelocity(id, sample_time(e)).current
            } else {
                let (x, y) = self.Velocity(id, max);
                [f64::from(x), f64::from(y)]
            }
        };
        let contacts = &e.touches[..e.touches_length];
        for released in contacts
            .iter()
            .filter(|p| p.state == TouchState::kStateReleased)
        {
            let a = velocity(released.pointer_properties.id);
            if contacts
                .iter()
                .filter(|p| {
                    !matches!(
                        p.state,
                        TouchState::kStateReleased | TouchState::kStateCancelled
                    )
                })
                .any(|p| {
                    let b = velocity(p.pointer_properties.id);
                    a[0] * b[0] + a[1] * b[1] < 0.
                })
            {
                if scroll_view {
                    // The next interval can still start at the last location.
                    for samples in self.samples.values_mut() {
                        samples.drain(..samples.len().saturating_sub(1));
                    }
                } else {
                    self.Clear();
                }
                break;
            }
        }
    }

    // GestureDetector::OnTouchEvent (gesture_detector.cc:425-433) asks
    // for velocity on final release. Use the iOS scroll view approximation
    // described by Flutter's IOSScrollViewFlingVelocityTracker
    // (packages/flutter/lib/src/gestures/velocity_tracker.dart:274-369).
    // Only down/move samples count. The newest interval has the least
    // weight because the finger often slows just before it lifts.
    pub fn FlingVelocity(&self, id: i32, release_us: i64, max: f32) -> (f32, f32) {
        let Some(samples) = self.samples.get(&id) else {
            return (0., 0.);
        };
        let mut samples = samples.iter().rev();
        let Some(mut end) = samples.next() else {
            return (0., 0.);
        };
        if release_us - end.ticks > 40_000 {
            return (0., 0.);
        }
        let (mut vx, mut vy) = (0.0, 0.0);
        for (start, weight) in samples.zip([0.05, 0.35, 0.60]) {
            let dt = end.ticks - start.ticks;
            if dt > 0 {
                let factor = weight * 1_000_000.0 / dt as f32;
                vx += (end.x as f32 - start.x as f32) * factor;
                vy += (end.y as f32 - start.y as f32) * factor;
            }
            end = start;
        }
        (vx.clamp(-max, max), vy.clamp(-max, max))
    }
    fn Velocity(&self, id: i32, max: f32) -> (f32, f32) {
        let Some(samples) = self.samples.get(&id) else {
            return (0., 0.);
        };
        let Some(newest) = samples.back() else {
            return (0., 0.);
        };
        let samples: Vec<_> = samples
            .iter()
            .rev()
            .take_while(|s| newest.ticks - s.ticks <= 100_000)
            .collect();
        if samples.len() < 2 {
            return (0., 0.);
        }
        let t: Vec<f32> = samples
            .iter()
            .map(|s| (s.ticks - newest.ticks) as f32 / 1_000_000.)
            .collect();
        let x: Vec<f32> = samples.iter().map(|s| s.x as f32).collect();
        let y: Vec<f32> = samples.iter().map(|s| s.y as f32).collect();
        let n = 3.min(samples.len());
        let solve = |values: &[f32]| -> Option<f32> {
            let m = t.len();
            let mut a = vec![vec![0.; m]; n];
            for h in 0..m {
                a[0][h] = 1.;
                for i in 1..n {
                    a[i][h] = a[i - 1][h] * t[h];
                }
            }
            let mut q = a.clone();
            let mut r = vec![vec![0.; n]; n];
            for j in 0..n {
                for i in 0..j {
                    let dot: f32 = (0..m).map(|h| q[i][h] * q[j][h]).sum();
                    for h in 0..m {
                        q[j][h] -= dot * q[i][h];
                    }
                }
                let norm = q[j].iter().map(|v| v * v).sum::<f32>().sqrt();
                if norm < 0.000001 {
                    return None;
                }
                for h in 0..m {
                    q[j][h] /= norm;
                }
                for i in j..n {
                    r[j][i] = (0..m).map(|h| q[j][h] * a[i][h]).sum();
                }
            }
            let mut b = vec![0.; n];
            for i in (0..n).rev() {
                b[i] = (0..m).map(|h| q[i][h] * values[h]).sum();
                for j in ((i + 1)..n).rev() {
                    b[i] -= r[i][j] * b[j];
                }
                b[i] /= r[i][i];
            }
            Some(b[1].clamp(-max, max))
        };
        (solve(&x).unwrap_or(0.), solve(&y).unwrap_or(0.))
    }
}

// iOS 18.6 (22G86), observed UIPanGestureRecognizer velocityInView:
// (UIKitCore 0x98f838), UIScrollView _updatePanGesture and _endPanNormal:
// (0x1356588, 0x1358d1c). A 54–59 ms hold still carried velocity on device.
// Keep this cutoff separate from the 40 ms Chromium tracker.
const PAN_STOPPED: f64 = 0.080;

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct PanVelocity {
    pub current: [f64; 2],
    pub release: [f64; 2],
}

impl PanVelocity {
    // The newest three intervals are c, b, a. When both filters have
    // history this gives 0.60 a + 0.35 b + 0.05 c. At startup a missing
    // interval must not be treated as a zero-speed measurement.
    fn estimate(
        mut samples: impl Iterator<Item = (f64, [f64; 2])>,
        release_time: f64,
        delivered: bool,
    ) -> Self {
        let Some(mut end) = samples.next() else {
            return Self::default();
        };
        // UP is not a movement. A held finger can still supply the last
        // pan velocity to a spring when released outside the bounds.
        let age = release_time - end.0;
        if !age.is_finite() || age < 0. || (!delivered && age >= PAN_STOPPED) {
            return Self::default();
        }
        let mut intervals = samples.map_while(|start| {
            let dt = end.0 - start.0;
            if !(dt > 0. && (delivered || dt < PAN_STOPPED)) {
                return None;
            }
            let v = if delivered && dt < 0.001 {
                [0.; 2]
            } else {
                std::array::from_fn(|i| (end.1[i] - start.1[i]) / dt)
            };
            end = start;
            v.iter().all(|v| v.is_finite()).then_some(v)
        });
        let Some(c) = intervals.next() else {
            return Self::default();
        };
        let blend = |a: [f64; 2], b: [f64; 2]| std::array::from_fn(|i| 0.8 * a[i] + 0.2 * b[i]);
        let (current, previous) = match intervals.next() {
            Some(b) => (blend(b, c), intervals.next().map_or(b, |a| blend(a, b))),
            None => (c, [0.; 2]),
        };
        // _endPanNormal: tests the previous vector for zero. An axis
        // starting late in a diagonal still participates in the blend.
        let release = if previous == [0.; 2] {
            current
        } else {
            std::array::from_fn(|i| 0.75 * previous[i] + 0.25 * current[i])
        };
        // Preserve the spring's release estimate without launching free
        // momentum from a stale fast move after a stationary hold.
        let current = if age >= PAN_STOPPED { [0.; 2] } else { current };
        Self { current, release }
    }
}
