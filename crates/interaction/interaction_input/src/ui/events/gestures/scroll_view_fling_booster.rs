// Chromium ui/events/blink/fling_booster.cc:14-216 owns continuity across
// FlingCancel -> pan -> FlingStart. For scroll-view touch input use the
// displacement policy from the supplied UIKitCore 18.6 (22G86) observations:
// 0x1369434 (inheritance), 0x1356924 (pan reset), 0x1359050 (qualification),
// 0x1356aa0 and 0x1356c58 (gain). All distances here precede widget scaling.
use crate::{
    base::time::time::TimeTicks,
    public::common::input::web_gesture_event::{FlingStart, InertialPhaseState, WebGestureEvent},
};

const CONTINUATION_US: i64 = 1_000_000;
// A pause breaks a sequence of fast flicks.
const PAN_IDLE_US: i64 = 80_000;
const FAST: f64 = 600.;
const SLOW: f64 = 130.;

struct InterruptedPan {
    primary: u32,
    last_sample: TimeTicks,
    // None marks a reversal. A disabled axis cannot break the run.
    travel: [Option<f64>; 2],
}

impl InterruptedPan {
    fn interval(&self, event: &WebGestureEvent) -> Option<i64> {
        let us = event
            .TimeStamp()
            .ToInternalValue()
            .saturating_sub(self.last_sample.ToInternalValue());
        (self.primary == event.primary_unique_touch_event_id && (0..PAN_IDLE_US).contains(&us))
            .then_some(us)
    }
}

#[derive(Default)]
pub(crate) struct ScrollViewFlingBooster {
    // One run and one displacement gain for the whole scroll view.
    count: u32,
    direction: [f64; 2],
    extra_gain: f64,
    // Only the contact which actually stopped a live curve can inherit.
    pan: Option<InterruptedPan>,
}

impl ScrollViewFlingBooster {
    pub(crate) fn interrupt(&mut self, down: &WebGestureEvent, release: TimeTicks) {
        let gap = down
            .TimeStamp()
            .ToInternalValue()
            .saturating_sub(release.ToInternalValue());
        if self.count == 0
            || down.data.fling_cancel.prevent_boosting
            || !(0..=CONTINUATION_US).contains(&gap)
        {
            *self = Self::default();
            return;
        }
        self.pan = Some(InterruptedPan {
            primary: down.primary_unique_touch_event_id,
            last_sample: down.TimeStamp(),
            travel: [Some(0.); 2],
        });
    }

    pub(crate) fn update(&mut self, event: &WebGestureEvent) {
        let update = &event.data.scroll_update;
        if update.inertial_phase == InertialPhaseState::kMomentum {
            return;
        }
        let Some(pan) = &mut self.pan else { return };
        let Some(us) = pan.interval(event) else {
            *self = Self::default();
            return;
        };
        let delta = [update.delta_x, update.delta_y].map(f64::from);
        // Slop was deducted from the first delta. Once moving, a slow
        // component of a fast diagonal does not by itself break the run.
        if pan.travel != [Some(0.); 2] && delta[0].hypot(delta[1]) * 1_000_000. < SLOW * us as f64 {
            *self = Self::default();
            return;
        }
        for i in 0..2 {
            pan.travel[i] = pan.travel[i]
                .filter(|_| delta[i] * self.direction[i] >= 0.)
                .map(|distance| distance + delta[i]);
        }
        pan.last_sample = event.TimeStamp();
    }

    pub(crate) fn release_on_target(
        &mut self,
        event: &WebGestureEvent,
        fling: FlingStart,
        applied: Option<[Option<f64>; 2]>,
    ) {
        let release = fling.routed_pan_velocity();
        let current = fling.routed_current_velocity();
        let speed = current[0].hypot(current[1]);
        let pan = self.pan.take().filter(|p| {
            p.interval(event).is_some()
                && speed >= SLOW
                && (0..2).all(|i| {
                    applied.is_some_and(|travel| travel[i].is_none())
                        || (p.travel[i].is_some()
                            && self.direction[i] * current[i] >= 0.
                            && release[i] * current[i] >= 0.)
                })
        });
        if let Some(pan) = pan {
            // _updatePanGesture (23D8133 +0x16f2658): measure net
            // content movement in points. Deferred targets have only
            // the routed deltas until their hit test completes.
            if self.count >= 3 {
                let [x, y] = applied.unwrap_or(pan.travel).map(Option::unwrap_or_default);
                let weight = 1. + f64::from(self.count - 3) / 2.;
                self.extra_gain =
                    (self.extra_gain + weight * (x.hypot(y) / 240.).min(0.9)).min(15.);
            }
        } else {
            *self = Self::default();
        }
        // A slower fourth flick still uses the gain earned on contact.
        // Only a fast release can pass that gain on to the next contact.
        self.count = if speed >= FAST {
            self.count.saturating_add(1)
        } else {
            0
        };
        self.direction = release;
    }

    pub(crate) fn reset_target(&mut self) {
        if self.pan.is_some() {
            *self = Self::default();
        } else {
            // A main-thread hit test may resolve after release. This fling
            // is the first on its new target; its velocity is unchanged.
            self.count = self.count.min(1);
            self.extra_gain = 0.;
        }
    }

    pub(crate) fn gain(&self) -> [f64; 2] {
        [1. + self.extra_gain; 2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public::common::input::{web_gesture_event::GestureDevice, web_input_event::Type};

    #[test]
    fn fast_diagonal_burst_and_slow_fourth_use_vector_speed_and_content_distance() {
        let time = TimeTicks::FromInternalValue;
        let mut booster = ScrollViewFlingBooster::default();
        let mut now = 1_000_000;
        let mut flick = |dy: f32, current: [f64; 2]| {
            let event =
                |kind, us| WebGestureEvent::new(kind, 0, time(us), GestureDevice::kTouchscreen);
            let down = event(Type::kGestureFlingCancel, now + 55_000);
            booster.interrupt(&down, time(now));
            let mut drag = event(Type::kGestureScrollUpdate, now + 85_000);
            drag.data.scroll_update.delta_x = 35.;
            drag.data.scroll_update.delta_y = -dy;
            booster.update(&drag);
            now += 100_000;
            let mut up = event(Type::kGestureFlingStart, now);
            up.data.fling_start.velocity_x = current[0] as f32;
            up.data.fling_start.velocity_y = current[1] as f32;
            up.data.fling_start.current_pan_velocity = Some(current);
            booster.release_on_target(&up, up.data.fling_start, Some([Some(0.), Some(dy.into())]));
            booster.gain()
        };
        for (dy, expected) in [
            (267., 1.),
            (199., 1.),
            (234., 1.),
            (301., 1.9),
            (170.33333, 2.9645834),
            (207.33333, 4.692361),
        ] {
            let gain = flick(dy, [800., -6100.]);
            assert!((gain[1] - expected).abs() < 1e-5);
            assert_eq!(gain[0], gain[1]);
        }
        // Turn, then three qualifying diagonal releases. Neither axis
        // alone reaches 600 pt/s. The fourth uses gain but ends the run.
        for _ in 0..3 {
            assert_eq!(flick(-180., [400., 500.]), [1.; 2]);
        }
        assert_eq!(flick(-180., [0., 400.])[1], 1.75);
        assert_eq!(flick(-180., [0., 900.]), [1.; 2]);
    }

    #[test]
    fn interrupted_burst_cannot_recover_gain_after_reversal_slowdown_or_pause() {
        let time = TimeTicks::FromInternalValue;
        let event = |kind, us| WebGestureEvent::new(kind, 0, time(us), GestureDevice::kTouchscreen);
        let burst = |gap: i64| {
            let mut booster = ScrollViewFlingBooster {
                count: 3,
                direction: [600.; 2],
                ..Default::default()
            };
            booster.interrupt(
                &event(Type::kGestureFlingCancel, 1_100_000),
                time(1_100_000 - gap),
            );
            booster
        };
        let drag = |booster: &mut ScrollViewFlingBooster, us, dx| {
            let mut update = event(Type::kGestureScrollUpdate, us);
            update.data.scroll_update.delta_x = dx;
            update.data.scroll_update.delta_y = 100.;
            booster.update(&update);
        };
        let mut release = event(Type::kGestureFlingStart, 1_150_000);
        release.data.fling_start.velocity_x = 600.;
        release.data.fling_start.velocity_y = 600.;
        for (dx, expected) in [(-5., 1.), (1., 1.9)] {
            let mut booster = burst(990_000);
            drag(&mut booster, 1_110_000, 100.);
            drag(&mut booster, 1_120_000, dx);
            drag(&mut booster, 1_130_000, 100.);
            booster.release_on_target(&release, release.data.fling_start, None);
            assert_eq!(booster.gain(), [expected; 2]);
        }

        let mut stopped = burst(15_000);
        drag(&mut stopped, 1_110_000, 100.);
        stopped.update(&event(Type::kGestureScrollUpdate, 1_120_000));
        stopped.release_on_target(&release, release.data.fling_start, None);
        assert_eq!(stopped.gain(), [1.; 2]);

        let mut slow = burst(15_000);
        drag(&mut slow, 1_110_000, 180.);
        let mut mixed = release.clone();
        mixed.data.fling_start.current_pan_velocity = Some([180., 1200.]);
        mixed.data.fling_start.velocity_y = 500.;
        slow.release_on_target(&mixed, mixed.data.fling_start, None);
        // The vector qualifies even though x by itself is slow.
        assert_eq!(slow.gain(), [1. + 180_f64.hypot(100.) / 240.; 2]);

        let mut expired = burst(1_000_001);
        drag(&mut expired, 1_110_000, 100.);
        expired.release_on_target(&release, release.data.fling_start, None);
        assert_eq!(expired.gain(), [1.; 2]);

        let mut paused = burst(90_000);
        drag(&mut paused, 1_110_000, 100.);
        drag(&mut paused, 1_200_000, 100.);
        release.SetTimeStamp(time(1_210_000));
        paused.release_on_target(&release, release.data.fling_start, None);
        assert_eq!(paused.gain(), [1.; 2]);
    }
}
