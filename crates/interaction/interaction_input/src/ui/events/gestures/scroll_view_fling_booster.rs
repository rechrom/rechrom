// Chromium ui/events/blink/fling_booster.cc:14-216 owns continuity across
// FlingCancel -> pan -> FlingStart. For scroll-view touch input use the
// displacement policy from the supplied UIKitCore 18.6 (22G86) observations:
// 0x1369434 (inheritance), 0x1356924 (pan reset), 0x1359050 (qualification),
// 0x1356aa0 and 0x1356c58 (gain). All distances here precede widget scaling.
use crate::{
    base::time::time::TimeTicks,
    public::common::input::web_gesture_event::{FlingStart, InertialPhaseState, PanMotion, WebGestureEvent},
};

const CONTINUATION_US: i64 = 1_000_000;
const FAST: f64 = 600.;
const SLOW: f64 = 130.;

impl PanMotion {
    // UIKitCore 23D8133 _updatePanGesture 0x16f2334..0x16f2454.
    // These checks use the filtered velocity, including Began. Zero
    // velocity leaves the direction and the inherited gain unchanged.
    pub(crate) fn observe(&mut self, v: [f64; 2]) {
        for (i, speed) in v.into_iter().enumerate() {
            self.positive[i] |= speed > 0.;
            self.negative[i] |= speed < 0.;
            self.slow_axis[i] |= speed != 0. && speed.abs() < SLOW;
        }
        let squared = v[0] * v[0] + v[1] * v[1];
        self.slow_vector |= squared > 0. && squared < SLOW * SLOW;
    }

    fn continues(self, direction: [f64; 2], axes: [bool; 2]) -> bool {
        let slow = match axes {
            [true, true] => self.slow_vector,
            [true, false] => self.slow_axis[0],
            [false, true] => self.slow_axis[1],
            [false, false] => return false,
        };
        !slow && (0..2).all(|i| {
            if !axes[i] {
                return true;
            }
            match (self.positive[i], self.negative[i]) {
                (true, true) => false,
                (true, false) => direction[i] >= 0.,
                (false, true) => direction[i] <= 0.,
                (false, false) => true,
            }
        })
    }
}

struct InterruptedPan {
    primary: u32,
    travel: [f64; 2],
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
            travel: [0.; 2],
        });
    }

    pub(crate) fn update(&mut self, event: &WebGestureEvent) {
        let update = &event.data.scroll_update;
        if update.inertial_phase == InertialPhaseState::kMomentum {
            return;
        }
        let Some(pan) = &mut self.pan else { return };
        if pan.primary != event.primary_unique_touch_event_id {
            *self = Self::default();
            return;
        }
        // Fallback for a hit test that has not resolved at release.
        pan.travel[0] += f64::from(update.delta_x);
        pan.travel[1] += f64::from(update.delta_y);
    }

    pub(crate) fn release_on_target(
        &mut self,
        event: &WebGestureEvent,
        fling: FlingStart,
        applied: Option<[Option<f64>; 2]>,
    ) {
        // _endPanNormal: 0x16f4a60..0x16f4aa8 tests the current
        // velocity before blending and clears both count and gain.
        let current = fling.routed_current_velocity();
        if current[0].hypot(current[1]) < FAST {
            *self = Self::default();
            return;
        }
        let axes = applied.map_or([true; 2], |travel| travel.map(|d| d.is_some()));
        let mut motion = fling.pan_motion;
        motion.observe(current);
        let pan = self.pan.take().filter(|p| {
            p.primary == event.primary_unique_touch_event_id && motion.continues(self.direction, axes)
        });
        if let Some(pan) = pan {
            // _updatePanGesture 0x16f2658 measures net content travel.
            if self.count >= 3 {
                let [x, y] = applied.map_or(pan.travel, |d| d.map(Option::unwrap_or_default));
                let weight = 1. + f64::from(self.count - 3) / 2.;
                self.extra_gain =
                    (self.extra_gain + weight * (x.hypot(y) / 240.).min(0.9)).min(15.);
            }
        } else {
            *self = Self::default();
        }
        self.count = self.count.saturating_add(1);
        self.direction = current;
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
        // alone reaches 600 pt/s. A slow release clears gain immediately.
        for _ in 0..3 {
            assert_eq!(flick(-180., [400., 500.]), [1.; 2]);
        }
        assert_eq!(flick(-180., [0., 400.]), [1.; 2]);
        assert_eq!(flick(-180., [0., 900.]), [1.; 2]);
    }

    #[test]
    fn continuity_uses_filtered_velocity_on_enabled_axes_after_recognition() {
        let time = TimeTicks::FromInternalValue;
        let event = |kind, us| WebGestureEvent::new(kind, 0, time(us), GestureDevice::kTouchscreen);
        let gain = |gap: i64, velocity, horizontal: bool| {
            let mut booster = ScrollViewFlingBooster {
                count: 3,
                direction: [600.; 2],
                ..Default::default()
            };
            booster.interrupt(&event(Type::kGestureFlingCancel, 1_100_000), time(1_100_000 - gap));
            // Recognition may take longer than 80 ms. Even the first
            // recognized action with no displacement has a velocity.
            let mut drag = event(Type::kGestureScrollUpdate, 1_210_000);
            drag.data.scroll_update.delta_y = 120.;
            booster.update(&drag);
            let up = event(Type::kGestureFlingStart, 1_220_000);
            let mut fling = up.data.fling_start;
            fling.velocity_y = 900.;
            fling.pan_motion.observe(velocity);
            let axes = [horizontal.then_some(0.), Some(120.)];
            booster.release_on_target(&up, fling, Some(axes));
            booster.gain()[1]
        };
        assert_eq!(gain(1_000_000, [0., 130.], false), 1.5);
        assert_eq!(gain(1_000_001, [0., 130.], false), 1.);
        assert_eq!(gain(10_000, [0., 0.], false), 1.5);
        assert_eq!(gain(10_000, [100., 100.], true), 1.5);
        assert_eq!(gain(10_000, [100., 100.], false), 1.);
        assert_eq!(gain(10_000, [-400., 250.], true), 1.);
        assert_eq!(gain(10_000, [-400., 250.], false), 1.5);
        assert_eq!(gain(10_000, [0., -400.], false), 1.);
    }
}
