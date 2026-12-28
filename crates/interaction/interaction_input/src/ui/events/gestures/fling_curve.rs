// Chromium ui/events/gestures/fling_curve.h:18-47, fling_curve.cc:59-87:
// the curve returns absolute displacement and velocity at the supplied time.
// Rechrom's shared motion policy uses the projection in Apple's WWDC18
// session 803, Designing Fluid Interfaces, in place of the desktop fit.
// https://developer.apple.com/videos/play/wwdc2018/803/
use gfx::Vector2dF;

// UIScrollView.DecelerationRate.normal, velocity retained per millisecond.
// The compositor receives the same rate for the transition at an edge.
pub(crate) const DECELERATION_RATE: f64 = 0.998;

pub struct FlingCurve {
    velocity: Vector2dF,
    log_rate_per_second: f64,
    projection_seconds: f64,
}

impl FlingCurve {
    pub fn new(velocity: Vector2dF) -> Self {
        let r = DECELERATION_RATE;
        Self {
            velocity,
            log_rate_per_second: 1000.0 * r.ln(),
            // Each millisecond contributes v0 * r^n / 1000, starting at n = 1.
            projection_seconds: r / (1000.0 * (1.0 - r)),
        }
    }

    pub fn ComputeScrollOffset(&self, elapsed: f64) -> (bool, Vector2dF, Vector2dF) {
        if elapsed <= 0.0 {
            return (true, Vector2dF::default(), self.velocity);
        }
        // Sampling absolute time keeps the projection independent of frame
        // frequency, including skipped frames. exp_m1 preserves short steps.
        let exponent = self.log_rate_per_second * elapsed;
        let fraction = -exponent.exp_m1();
        let retained = 1.0 - fraction;
        let remaining = self.projection_seconds * retained;
        // ui/events/mobile_scroller.cc:31-34,439-442: settle both axes at
        // their final position once the remaining travel is below 0.1 DIP.
        let active =
            f64::from(self.velocity.x().abs().max(self.velocity.y().abs())) * remaining >= 0.1;
        let mut offset = self.velocity;
        let mut velocity = self.velocity;
        if active {
            offset.ScaleUniform((fraction * self.projection_seconds) as f32);
            velocity.ScaleUniform(retained as f32);
        } else {
            offset.ScaleUniform(self.projection_seconds as f32);
            velocity = Vector2dF::default();
        }
        (active, offset, velocity)
    }
}

// UIScrollView::_getStandardDecelerationOffset:, supplied iOS 18.6
// UIKitCore 22G86 observation at 0x136142c. Unlike the absolute curve above,
// each display interval contributes its own approximation to the product.
pub(crate) struct ScrollViewFlingCurve {
    initial: [f64; 2],
    retained: f64,
    log_rate: f64,
    projection_seconds: f64,
}

impl ScrollViewFlingCurve {
    pub(crate) const STOP_SPEED: f64 = 10.; // DIP/s per axis, before gain.

    pub(crate) fn new(initial: [f64; 2]) -> Self {
        let r = DECELERATION_RATE;
        Self {
            initial,
            retained: 1.,
            log_rate: r.ln(),
            projection_seconds: r / (1000. * (1. - r)),
        }
    }

    pub(crate) fn advance(
        &mut self,
        interval: std::time::Duration,
        gain: [f64; 2],
    ) -> (bool, Vector2dF, Vector2dF) {
        let x = interval.as_secs_f64() * 1000. * self.log_rate;
        let old = self.retained;
        self.retained *= if x < -0.5 {
            x.exp()
        } else {
            1. + x * (1. + x / 2.)
        };
        let mut delta = [0.; 2];
        let mut velocity = [0.; 2];
        for i in 0..2 {
            let initial = self.initial[i];
            // Integrate the crossing step once. An axis that has settled must
            // stay still even if the other axis continues for many frames.
            if (initial * old).abs() <= Self::STOP_SPEED {
                continue;
            }
            delta[i] = (initial * (old - self.retained) * self.projection_seconds * gain[i]) as f32;
            let current = initial * self.retained;
            if current.abs() > Self::STOP_SPEED {
                velocity[i] = current as f32;
            }
        }
        (
            velocity != [0.; 2],
            Vector2dF::new(delta[0], delta[1]),
            Vector2dF::new(velocity[0], velocity[1]),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn native_deceleration_matches_recorded_three_x_pixels() {
        let mut curve = ScrollViewFlingCurve::new([0., 1010.29517]);
        let mut y = 220.;
        let mut samples = Vec::new();
        for n in 1..=46 {
            let (_, delta, _) = curve.advance(Duration::from_secs_f64(1. / 60.), [1.; 2]);
            y += f64::from(delta.y());
            if [15, 22, 30, 33, 46].contains(&n) {
                samples.push((y * 3.).round() as i32);
            }
        }
        assert_eq!(samples, [1255, 1446, 1616, 1669, 1846]);
    }

    #[test]
    fn scroll_view_integrates_each_interval_and_stops_axes_independently() {
        let mut curve = ScrollViewFlingCurve::new([10.1, -5000.]);
        let mut retained = 1.;
        for ms in [8, 17, 75, 300] {
            let x = ms as f64 * 0.998_f64.ln();
            let old = retained;
            retained *= if ms == 300 {
                x.exp()
            } else {
                1. + x + x * x / 2.
            };
            let (active, delta, velocity) = curve.advance(Duration::from_millis(ms), [1.; 2]);
            assert!(active);
            assert_eq!(velocity.x(), 0.);
            assert_eq!(delta.x() > 0., ms == 8);
            assert!((f64::from(delta.y()) + 5000. * (old - retained) * 0.499).abs() < 0.0001);
            assert!((f64::from(velocity.y()) + 5000. * retained).abs() < 0.0003);
        }
        let (active, delta, velocity) = curve.advance(Duration::from_secs(5), [1.; 2]);
        assert!(!active && velocity.y() == 0. && delta.y() < 0. && delta.x() == 0.);
    }
}
