//! Convert native monotonic seconds to Instant once per active scene.
//! UITouch/UIUpdateInfo and MotionEvent/Choreographer each share an epoch
//! with their host clock. Idle frames and new contacts must not shift it.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct SceneClock {
    anchor: Cell<Option<(f64, Instant)>>,
}

impl SceneClock {
    pub fn at(&self, seconds: f64, media_now: f64) -> Instant {
        self.at_with_clock(seconds, || media_now)
    }

    /// Sample an accessible host clock beside Instant, once per scene.
    /// A timestamp taken before entering the engine includes entry latency.
    pub fn at_with_clock(&self, seconds: f64, now: impl FnOnce() -> f64) -> Instant {
        let (epoch, origin) = self.anchor.get().unwrap_or_else(|| {
            let origin = Instant::now();
            let media_now = now();
            let anchor = (media_now, origin);
            if media_now.is_finite() {
                self.anchor.set(Some(anchor));
            }
            anchor
        });
        let offset = seconds - epoch;
        let Ok(delta) = Duration::try_from_secs_f64(offset.abs()) else {
            return origin;
        };
        if offset < 0. {
            origin.checked_sub(delta)
        } else {
            origin.checked_add(delta)
        }
        .unwrap_or(origin)
    }

    pub fn reset(&self) {
        self.anchor.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_time_can_lead_the_callback_and_skip_frames() {
        let clock = SceneClock::default();
        let at = |s| clock.at(1_000_000. + s, 1_000_000.);
        let now = at(0.);
        assert_eq!(at(0.0009) - now, Duration::from_micros(900));
        assert_eq!(at(3.0 / 120.) - now, Duration::from_millis(25));
        assert_eq!(now - at(-0.000_012_345), Duration::from_nanos(12_345));
    }

    #[test]
    fn display_and_touch_share_one_epoch_until_suspension() {
        let clock = SceneClock::default();
        let sample = clock.at(123.45, 123.48);
        let history = clock.at(123.449, 123.48);
        let display = clock.at(123.452_000_001, 123.49);
        assert_eq!(display - history, Duration::from_nanos(3_000_001));
        assert_eq!(sample, clock.at(123.45, 124.));
        clock.reset();
        assert_eq!(clock.at(125., 125.), clock.at(125., 126.));
        assert_eq!(clock.anchor.get().unwrap().0, 125.);
    }
}
