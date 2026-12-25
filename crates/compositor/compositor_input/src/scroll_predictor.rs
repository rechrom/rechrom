//! Blink platform/widget/input/scroll_predictor.cc:76-82,112-146,323-374,
//! 397-418,489-513 and ui/base/prediction/linear_resampling.cc:18-44,72-119.
//! Work in accumulated scroll coordinates. Filtered gesture updates (before
//! cc coalesces them) are the observations, never generated fling ticks.
use crate::input_handler::QueuedScrollUpdate;
use crate::scroll_state_data::ScrollStateData;
use scroll_animation::{TimeDelta, TimeTicks};

#[derive(Default)]
pub(crate) struct ScrollPredictor {
    last: Option<TimeTicks>,
    interval_us: i64,
    step: [f64; 2],
    accumulated: [f64; 2],
    applied: [f64; 2],
}

impl ScrollPredictor {
    pub fn Update(&mut self, data: &ScrollStateData, time: TimeTicks) {
        if !data.is_direct_manipulation || data.is_in_inertial_phase || time.is_null() {
            *self = Self::default();
            return;
        }
        self.interval_us = self.last.map_or(0, |last| (time - last).InMicroseconds());
        self.last = Some(time);
        self.step = [data.delta_x, data.delta_y];
        self.accumulated[0] += data.delta_x;
        self.accumulated[1] += data.delta_y;
    }

    pub fn Resample(&mut self, update: &mut QueuedScrollUpdate, frame: Option<TimeTicks>) {
        let Some(last) = self.last else { return };
        if last != update.event_timestamp {
            return;
        }
        // ui/base/prediction/input_predictor.h:76. After a gap use the
        // observed position until two samples of the new trajectory exist.
        let dt = self.interval_us;
        let mut fraction = 0.;
        if let Some(time) = frame.filter(|_| (2_000..=20_000).contains(&dt)) {
            let offset = (time - TimeDelta::Milliseconds(5) - last).InMicroseconds();
            // Never extrapolate backwards past the available segment on a
            // late BeginFrame. Preserve the real time for velocity tracking.
            let shift = offset.clamp(-dt, 8_000.min(dt / 2));
            fraction = shift as f64 / dt as f64;
            update.event_timestamp = last + TimeDelta::Microseconds(shift);
        }
        let data = &mut update.data;
        let original = [data.delta_x, data.delta_y];
        for (axis, delta) in [&mut data.delta_x, &mut data.delta_y]
            .into_iter()
            .enumerate()
        {
            let target = self.accumulated[axis] + self.step[axis] * fraction;
            let motion = target - self.applied[axis];
            // Blink suppresses corrections in the opposite direction.
            *delta = if motion * original[axis] < 0. {
                0.
            } else {
                motion
            };
            self.applied[axis] += *delta;
        }
        if browser_tracing::enabled() {
            browser_tracing::instant(
                "input",
                "ScrollPredictor",
                &[
                    ("interval_us", dt as f64),
                    (
                        "shift_us",
                        (update.event_timestamp - last).InMicrosecondsF(),
                    ),
                    ("raw_y", original[1]),
                    ("applied_y", data.delta_y),
                ],
            );
        }
    }
}
