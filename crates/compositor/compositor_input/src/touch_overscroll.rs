//! Direct-touch policy for Blink's ElasticOverscrollController (see
//! elastic_overscroll_controller.cc:61-103, 194-366). The scroll tree
//! remains clamped. Only its elastic translation can cross an edge.
//!
//! Motion model: UIScrollView touch recordings and analysis, sections 1–3,
//! Telegram-iOS/CoreList at 4334a025cfdfcbf10ed5d98d5f07914797e7c19f,
//! docs/plans/2026-05-22-uikit-scrollview-physics-analysis.md. The distances
//! are in widget pixels throughout, and time in milliseconds.
use compositor_tree::geometry::Vector2dF;
use scroll_animation::TimeTicks;

const RESISTANCE: f64 = 0.55;
const RETURN_RATE: f64 = 0.99;

#[derive(Clone, Copy, Debug)]
pub struct TouchFlingStep {
    pub duration: std::time::Duration,
    pub deceleration_rate: f64,
}

// Signed excess relative to the nearest edge. Recovering the input position
// also lets a finger grab a partially returned view without applying the
// resistance twice.
fn rubber_band(raw: f64, extent: f64) -> f64 {
    let scaled = raw * RESISTANCE;
    scaled / (1. + scaled.abs() / extent)
}

fn inverse(stretch: f64, extent: f64) -> f64 {
    stretch / (RESISTANCE * (1. - stretch.abs() / extent).max(f64::EPSILON))
}

// Distance covered for unit initial velocity, with the first millisecond
// already decelerated (same convention as the input owner's FlingCurve).
fn travel(rate: f64, ms: f64) -> f64 {
    -rate * (ms * rate.ln()).exp_m1() / (1. - rate)
}

#[derive(Clone, Copy, Debug)]
struct Return {
    time: TimeTicks,
    position: f64,
    velocity: f64,
    rate: f64,
}

impl Return {
    fn stationary(time: TimeTicks, position: f64) -> Self {
        Self {
            time,
            position,
            velocity: 0.,
            rate: RETURN_RATE,
        }
    }

    fn impact(
        time: TimeTicks,
        step: TouchFlingStep,
        position: f64,
        delta: f64,
        unused: f64,
    ) -> Self {
        let dt = step.duration.as_secs_f64() * 1000.;
        let rate = step.deceleration_rate;
        if dt <= 0. || !(rate > 0. && rate < 1.) || delta == 0. {
            return Self::stationary(time, position);
        }
        // Split this frame at impact. The timestamp names the END of the
        // step. Invert the integrated, scaled delta to obtain its starting
        // velocity. This keeps the actual filtered direction and DPR.
        let before = if position != 0. {
            0.
        } else {
            dt * (1. - unused / delta).clamp(0., 1.)
        };
        let start_velocity = delta / travel(rate, dt);
        let impact_velocity = start_velocity * rate.powf(before);
        let residual = if before == 0. {
            position
        } else {
            start_velocity * travel(rate, before) - (delta - unused)
        };
        let remaining = dt - before;
        let decay = RETURN_RATE.powf(remaining);
        Self {
            time,
            position: decay * (residual + impact_velocity * travel(rate, remaining)),
            velocity: impact_velocity * rate.powf(remaining) * decay,
            rate,
        }
    }

    fn at(self, now: TimeTicks) -> f64 {
        let ms = (now - self.time).InMicrosecondsF().max(0.) / 1000.;
        // The free component and the return envelope compose exactly.
        // Sample absolute time so skipped frames don't change the motion.
        let envelope = RETURN_RATE.powf(ms);
        let offset = envelope * (self.position + self.velocity * travel(self.rate, ms));
        // Do not settle a newly crossed edge with a subpixel displacement
        // and a large outgoing velocity.
        if offset * self.position < 0.
            || (offset.abs() < 0.5 && self.velocity.abs() * envelope * self.rate.powf(ms) < 0.01)
        {
            0.
        } else {
            offset
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct TouchOverscroll {
    returns: [Option<Return>; 2],
    // An axis can finish bouncing before the diagonal fling on the other
    // axis. Never let its remaining generated events start a second bounce.
    transferred: [bool; 2],
    // An inward flick can cross back into regular scrolling. The fling
    // owner still supplies its free deltas, attenuated only for time spent
    // outside. The scroll tree handles all remaining in-bounds motion.
    inward_ms: [f64; 2],
    pub(super) ended: bool,
    pub(super) held: bool,
}

fn axes(v: Vector2dF) -> [f64; 2] {
    [v.x().into(), v.y().into()]
}

fn vector(v: [f64; 2]) -> Vector2dF {
    Vector2dF::new(v[0] as f32, v[1] as f32)
}

impl TouchOverscroll {
    pub(super) fn moving(&self) -> bool {
        self.returns.iter().any(Option::is_some)
    }

    /// Before cc consumes ordinary scrolling, a reversal must first unwind
    /// the current stretch. Return only the delta left for the scroll tree.
    pub(super) fn unwind(
        &mut self,
        stretch: &mut Vector2dF,
        delta: Vector2dF,
        extent: Vector2dF,
        step: Option<TouchFlingStep>,
    ) -> Vector2dF {
        let mut offset = axes(*stretch);
        let mut remaining = axes(delta);
        let bounds = axes(extent);
        for i in 0..2 {
            if self.transferred[i] {
                remaining[i] = 0.;
                continue;
            }
            if self.inward_ms[i] > 0. {
                remaining[i] *= RETURN_RATE.powf(self.inward_ms[i]);
            }
            if offset[i] * remaining[i] >= 0. || bounds[i] <= 0. {
                continue;
            }
            let next = if let Some(step) = step {
                let dt = step.duration.as_secs_f64() * 1000.;
                self.inward_ms[i] += dt;
                (offset[i] + remaining[i]) * RETURN_RATE.powf(dt)
            } else {
                inverse(offset[i], bounds[i]) + remaining[i]
            };
            if next * offset[i] <= 0. {
                offset[i] = 0.;
                remaining[i] = next;
            } else {
                offset[i] = if step.is_some() {
                    next
                } else {
                    rubber_band(next, bounds[i])
                };
                remaining[i] = 0.;
            }
        }
        *stretch = vector(offset);
        vector(remaining)
    }

    pub(super) fn update(
        &mut self,
        stretch: Vector2dF,
        delta: Vector2dF,
        unused: Vector2dF,
        extent: Vector2dF,
        time: TimeTicks,
        step: Option<TouchFlingStep>,
    ) -> (Vector2dF, bool) {
        let mut offset = axes(stretch);
        let movement = axes(delta);
        let excess = axes(unused);
        let size = axes(extent);
        for i in 0..2 {
            if size[i] <= 0. || self.transferred[i] {
                continue;
            }
            if let Some(step) = step {
                if excess[i] != 0. || (offset[i] != 0. && offset[i] * movement[i] >= 0.) {
                    let delta = movement[i] * RETURN_RATE.powf(self.inward_ms[i]);
                    let motion = Return::impact(time, step, offset[i], delta, excess[i]);
                    self.transferred[i] = true;
                    offset[i] = motion.position;
                    self.returns[i] = Some(motion);
                }
            } else if excess[i] != 0. {
                offset[i] = rubber_band(inverse(offset[i], size[i]) + excess[i], size[i]);
            }
        }
        let transferred = step.is_some()
            && self.transferred.iter().any(|&v| v)
            && (0..2).all(|i| self.transferred[i] || movement[i] == 0. || size[i] <= 0.);
        (vector(offset), transferred)
    }

    pub(super) fn release(&mut self, stretch: Vector2dF, time: TimeTicks) {
        self.ended = true;
        self.held = false;
        for (motion, offset) in self.returns.iter_mut().zip(axes(stretch)) {
            if motion.is_none() && offset != 0. {
                *motion = Some(Return::stationary(time, offset));
            }
        }
    }

    pub(super) fn reconcile(&mut self, adjustment: Vector2dF) {
        for (motion, amount) in self.returns.iter_mut().zip(axes(adjustment)) {
            if amount != 0. {
                *motion = None;
            }
        }
    }

    pub(super) fn sample(&mut self, time: TimeTicks, stretch: Vector2dF) -> Vector2dF {
        let mut offset = axes(stretch);
        for (motion, value) in self.returns.iter_mut().zip(&mut offset) {
            if self.ended && motion.is_none() && *value != 0. {
                // A range change can absorb only part of the old curve.
                *motion = Some(Return::stationary(time, *value));
            }
            if let Some(curve) = motion {
                *value = curve.at(time);
                if *value == 0. {
                    *motion = None;
                }
            }
        }
        vector(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(time: i64) -> TimeTicks {
        TimeTicks::FromMicroseconds(time * 1000)
    }

    fn y(amount: f32) -> Vector2dF {
        Vector2dF::new(0., amount)
    }

    fn step(us: u64) -> TouchFlingStep {
        TouchFlingStep {
            duration: std::time::Duration::from_micros(us),
            deceleration_rate: 0.998,
        }
    }

    #[test]
    fn dragging_and_reversing_use_the_bounds_of_the_same_view() {
        // Telegram-iOS CoreListDemoTests/ScrollPhysics/Fixtures,
        // overscroll-release: 444.333 pt of finger travel beyond the end.
        for scale in [1., 2., 3.] {
            for direction in [-1., 1.] {
                let mut touch = TouchOverscroll::default();
                let extent = y(874. * scale);
                let drag = y(444.33334 * direction * scale);
                let (mut stretch, _) = touch.update(y(0.), drag, drag, extent, ms(0), None);
                assert!((stretch.y() / scale - 190.98196 * direction).abs() < 0.001);
                let reverse = y(-200. * direction * scale);
                assert!(touch.unwind(&mut stretch, reverse, extent, None).IsZero());
                let rest = touch.unwind(&mut stretch, y(-300. * direction * scale), extent, None);
                assert!(stretch.IsZero());
                assert!((rest.y() / scale + 55.66666 * direction).abs() < 0.001);
            }
        }
    }

    #[test]
    fn release_preserves_velocity_and_does_not_restart_on_scroll_end() {
        let mut touch = TouchOverscroll::default();
        let delta = y((2.397537 * travel(0.998, 16.667)) as f32);
        let (stretch, done) =
            touch.update(y(191.), delta, delta, y(874.), ms(17), Some(step(16667)));
        assert!(done);
        assert!((stretch.y() - 194.91562).abs() < 0.2);
        touch.release(stretch, ms(25));
        let mut skipped = touch.clone();
        for t in [25, 33, 42, 50, 58, 67] {
            touch.sample(ms(t), stretch);
        }
        assert_eq!(
            touch.sample(ms(100), stretch),
            skipped.sample(ms(100), stretch)
        );
        assert!(touch.sample(ms(1000), stretch).IsZero());
        assert!(!touch.moving());
    }

    #[test]
    fn impact_uses_only_time_outside_and_keeps_the_other_axis_scrolling() {
        let mut touch = TouchOverscroll::default();
        let bounds = Vector2dF::new(400., 800.);
        let delta = Vector2dF::new(5., 40.);
        let (mut stretch, done) =
            touch.update(y(0.), delta, y(10.), bounds, ms(20), Some(step(20000)));
        assert!(!done);
        assert!((stretch.y() - 10. * 0.99f32.powi(5)).abs() < 0.001);
        let next = touch.unwind(&mut stretch, delta, bounds, Some(step(20000)));
        assert_eq!(next, Vector2dF::new(5., 0.));
        let peak = touch.sample(ms(100), stretch);
        assert!(peak.y() > 60.);
        touch.reconcile(y(-peak.y()));
        assert!(touch.sample(ms(120), y(0.)).IsZero());
    }

    #[test]
    fn inward_flick_reenters_content_without_losing_the_residual_velocity() {
        let mut touch = TouchOverscroll::default();
        let mut stretch = y(-30.);
        let step = Some(step(10000));
        let bounds = y(800.);
        assert!(touch.unwind(&mut stretch, y(20.), bounds, step).IsZero());
        let (mut stretch, done) = touch.update(stretch, y(20.), y(0.), bounds, ms(10), step);
        assert!(!done);
        let remaining = touch.unwind(&mut stretch, y(20.), bounds, step);
        assert!(stretch.IsZero());
        let decay = 0.99f32.powi(20);
        assert!((remaining.y() - 10. * decay).abs() < 0.001);
        let next = touch.unwind(&mut stretch, y(15.), bounds, step);
        assert!((next.y() - 15. * decay).abs() < 0.001);
    }

    #[test]
    fn regrabbing_a_stationary_release_preserves_the_drawn_position() {
        let mut touch = TouchOverscroll::default();
        touch.release(y(-80.), ms(20));
        let mut held = touch.sample(ms(90), y(-80.));
        assert!((held.y() + 80. * 0.99f32.powi(70)).abs() < 0.001);
        let mut pan = TouchOverscroll::default();
        let (pulled, _) = pan.update(held, y(-20.), y(-20.), y(800.), ms(100), None);
        let before = held;
        held = pulled;
        assert!(pan.unwind(&mut held, y(20.), y(800.), None).IsZero());
        assert!((held.y() - before.y()).abs() < 0.001);
    }
}
