// Chromium ui/events/gestures/fling_curve.h:18-47, fling_curve.cc:59-87:
// the curve returns absolute displacement and velocity at the supplied time.
// Rechrom's shared motion policy uses the projection in Apple's WWDC18
// session 803, Designing Fluid Interfaces, in place of the desktop fit.
// https://developer.apple.com/videos/play/wwdc2018/803/
use crate::host::input_preferences::FlingDecelerationRate;
use gfx::Vector2dF;

pub struct FlingCurve {
    velocity: Vector2dF,
    log_rate_per_second: f64,
    projection_seconds: f64,
}

impl FlingCurve {
    pub fn new(velocity: Vector2dF, rate: FlingDecelerationRate) -> Self {
        let r = rate.value();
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
