//! Direct-touch policy for Blink's ElasticOverscrollController (see
//! elastic_overscroll_controller.cc:61-103, 194-366). The scroll tree
//! remains clamped. Only its elastic translation can cross an edge.
//!
//! Motion model: UIScrollView touch recordings and analysis, sections 1–3,
//! Telegram-iOS/CoreList at 4334a025cfdfcbf10ed5d98d5f07914797e7c19f,
//! docs/plans/2026-05-22-uikit-scrollview-physics-analysis.md. The distances
//! are in widget pixels throughout, and time in milliseconds.
use compositor_tree::geometry::{PointF, Vector2dF};
use scroll_animation::TimeTicks;

const RESISTANCE: f64 = 0.55;
const RETURN_RATE: f64 = 0.99;

#[derive(Clone, Copy, Debug)]
pub struct TouchFlingStep {
    pub duration: std::time::Duration,
    pub deceleration_rate: f64,
    /// Already applied to the free displacement by the fling curve.
    pub gain: [f64; 2],
    /// Current pan velocity divided by the widget's minimum speed, first step only.
    pub release_velocity_ratio: Option<[f64; 2]>,
}

impl TouchFlingStep {
    // UIKitCore 23D8133 _updatePanGesture + _endPanNormal. Apply both
    // constraints before testing the vector. Direction locking is separate.
    pub(crate) fn requires_stretch(self, axes: [bool; 2]) -> bool {
        self.release_velocity_ratio.is_some_and(|mut v| {
            for i in 0..2 {
                if !axes[i] {
                    v[i] = 0.;
                }
            }
            v[0].hypot(v[1]) < 1.
        })
    }
}

// iOS 18.6 (22G86) observations, UIKitCore +0x136142c, +0x13610b8,
// +0x13678d4. This path is selected by the host scroll policy only.
fn retention(x: f64) -> f64 {
    if x < -0.5 {
        x.exp()
    } else {
        1. + x * (1. + x / 2.)
    }
}

#[derive(Clone, Copy)]
enum Decay {
    Exponential,
    ScrollView,
}

impl Decay {
    fn for_widget(scale: Option<f64>) -> Self {
        if scale.is_some() {
            Self::ScrollView
        } else {
            Self::Exponential
        }
    }

    fn velocity(self, rate: f64, ms: f64) -> f64 {
        match self {
            Self::Exponential => rate.powf(ms),
            Self::ScrollView => retention(ms * rate.ln()),
        }
    }

    // Unit initial speed, with the first millisecond already decelerated.
    fn travel(self, rate: f64, ms: f64) -> f64 {
        let loss = match self {
            Self::Exponential => -(ms * rate.ln()).exp_m1(),
            Self::ScrollView => 1. - self.velocity(rate, ms),
        };
        rate * loss / (1. - rate)
    }

    fn envelope(self, ms: f64) -> f64 {
        match self {
            Self::Exponential => RETURN_RATE.powf(ms),
            Self::ScrollView => retention(-0.01005 * ms),
        }
    }
}

// The fractional part of a floored coordinate rounds a negative half
// pixel toward zero, including at the leading edge.
fn pixel(value: f64) -> f64 {
    let floor = value.floor();
    floor + (value - floor).round()
}

pub(super) fn drawn_translation(amount: Vector2dF) -> Vector2dF {
    vector(axes(amount).map(pixel))
}

// Widget coordinates are already device pixels. Preserve the fraction along
// a single motion, returning it to the elastic controller on edge impact.
#[derive(Default)]
pub(crate) struct PixelMotion {
    pub origin: PointF,
    residual: [f64; 2],
    momentum: bool,
}

impl PixelMotion {
    pub(crate) fn new(origin: PointF) -> Self {
        Self { origin, ..Default::default() }
    }

    pub(crate) fn consume(
        &mut self,
        delta: Vector2dF,
        momentum: bool,
        bounds: Option<(PointF, PointF)>,
    ) -> Vector2dF {
        if self.momentum != momentum {
            self.residual = [0.; 2];
            self.momentum = momentum;
        }
        let mut movement = axes(delta);
        let (position, limit) = bounds.map_or(([0.; 2], [0.; 2]), |(current, max)| {
            ([current.x(), current.y()], [max.x(), max.y()])
        });
        for i in 0..2 {
            if movement[i] == 0. {
                continue;
            }
            // A caught return can leave a fractional tree offset. Start
            // momentum from its displayed pixel. At impact pass the entire
            // excess to cc so the spring can split this very interval.
            let current = f64::from(position[i]);
            let origin = if momentum { pixel(current) } else { current };
            let target = origin + movement[i] + self.residual[i];
            let displayed = if limit[i] > 0. && (target <= 0. || target >= f64::from(limit[i])) {
                target
            } else {
                pixel(target)
            };
            self.residual[i] = target - displayed;
            movement[i] = displayed - current;
        }
        vector(movement)
    }

    pub(crate) fn at_edge(&mut self, unused: &mut Vector2dF) {
        let mut excess = axes(*unused);
        for (v, r) in excess.iter_mut().zip(&mut self.residual) {
            if *v != 0. {
                *v += std::mem::take(r);
            }
        }
        *unused = vector(excess);
    }
}

// Signed excess relative to the nearest edge. Recovering the input position
// also lets a finger grab a partially returned view without applying the
// resistance twice.
fn rubber_band(raw: f64, extent: f64) -> f64 {
    raw.signum() * extent * (1. - 1. / (1. + raw.abs() / extent * RESISTANCE))
}

fn inverse(stretch: f64, extent: f64) -> f64 {
    stretch / (RESISTANCE * (1. - stretch.abs() / extent).max(f64::EPSILON))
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
        gain: f64,
        decay: Decay,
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
        let speed = delta / decay.travel(rate, dt);
        // Preserve the boosted travel up to the edge, including the
        // fractional residual. Only the unboosted speed enters the spring.
        let residual = if before > 0. {
            speed * decay.travel(rate, before) - (delta - unused)
        } else if position == 0. && matches!(decay, Decay::ScrollView) {
            // UIKitCore 23D8133 0x16fcff8..0x16fd040. Starting exactly
            // on the edge keeps the tentative offset. An already stretched
            // view skips the free step altogether (0x16fcf6c).
            unused
        } else {
            position
        };
        let mut motion = Self {
            time,
            position: residual,
            velocity: speed * decay.velocity(rate, before) / gain.max(1.),
            rate,
        };
        motion.advance(dt - before, decay);
        motion
    }

    fn advance(&mut self, ms: f64, decay: Decay) {
        let envelope = decay.envelope(ms);
        self.position = envelope * (self.position + self.velocity * decay.travel(self.rate, ms));
        self.velocity *= decay.velocity(self.rate, ms) * envelope;
    }

    fn at(&mut self, now: TimeTicks, widget_scale: Option<f64>) -> f64 {
        let ms = (now - self.time).InMicrosecondsF().max(0.) / 1000.;
        if widget_scale.is_some() && ms < 1. {
            return self.position;
        }
        // The exponential curve samples absolute time. UIScrollView
        // integrates each display interval from the preceding sample.
        let mut next = *self;
        next.advance(ms, Decay::for_widget(widget_scale));
        let scale = widget_scale.unwrap_or(1.);
        if next.position * self.position < 0.
            || (next.position.abs() < 0.5 * scale && next.velocity.abs() < 0.01 * scale)
        {
            next.position = 0.;
            next.velocity = 0.;
        }
        if widget_scale.is_some() {
            next.time = now;
            *self = next;
        }
        next.position
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct TouchOverscroll {
    pub(super) widget_scale: Option<f64>,
    raw: [Option<f64>; 2],
    returns: [Option<Return>; 2],
    // An axis can finish bouncing before the diagonal fling on the other
    // axis. Never let its remaining generated events start a second bounce.
    transferred: [bool; 2],
    // An inward flick can cross back into regular scrolling. The fling
    // owner still supplies its free deltas, attenuated only for time spent
    // outside. The scroll tree handles all remaining in-bounds motion.
    inward_decay: [Option<f64>; 2],
    pub(super) lift_time: Option<TimeTicks>,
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
    // The scroll tree carries f32, but the host evaluates resistance and
    // springs in f64. A value just below a half pixel can narrow to the tie
    // itself, which pixel() rounds up. Keep the nearest representable value
    // on the original side of that boundary until the draw transform snaps.
    fn tree_offset(&self, offset: [f64; 2]) -> Vector2dF {
        if self.widget_scale.is_none() {
            return vector(offset);
        }
        let [x, y] = offset.map(|value| {
            let narrowed = value as f32;
            if f64::from(narrowed) > value && narrowed.fract().abs() == 0.5 {
                narrowed.next_down()
            } else {
                narrowed
            }
        });
        Vector2dF::new(x, y)
    }

    pub(super) fn has_raw_drag(&self) -> bool {
        self.raw.iter().any(Option::is_some)
    }

    pub(super) fn catch(&mut self, widget_scale: Option<f32>) -> bool {
        let caught = self.widget_scale.is_some() && widget_scale.is_some();
        *self = Self {
            widget_scale: widget_scale.map(f64::from),
            held: true,
            ..Default::default()
        };
        caught
    }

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
        let decay = Decay::for_widget(self.widget_scale);
        for i in 0..2 {
            if self.transferred[i] {
                remaining[i] = 0.;
                continue;
            }
            if let Some(step) = step {
                self.raw[i] = None;
                if let Some(factor) = self.inward_decay[i] {
                    remaining[i] *= factor;
                    // The fling owner sees the free velocity. After reentry
                    // apply the same 10 pt/s cutoff to the attenuated speed.
                    if let Some(scale) = self.widget_scale.filter(|_| offset[i] == 0.) {
                        let ms = step.duration.as_secs_f64() * 1000.;
                        let cutoff = 0.01 * scale * decay.travel(step.deceleration_rate, ms);
                        if remaining[i].abs() <= cutoff {
                            remaining[i] = 0.;
                        }
                    }
                } else if self.widget_scale.is_some() {
                    // Start from the drawn translation only once. Later
                    // inward steps use the continuous spring position.
                    offset[i] = pixel(offset[i]);
                }
            }
            let direction = self.raw[i].unwrap_or(offset[i]);
            if direction * remaining[i] >= 0. || bounds[i] <= 0. {
                continue;
            }
            let next = if let Some(step) = step {
                let envelope = decay.envelope(step.duration.as_secs_f64() * 1000.);
                // On the first inward step the axis is already outside.
                // Keep the gain removal in the factor for subsequent steps.
                let factor = match self.inward_decay[i] {
                    Some(factor) => factor,
                    None if self.widget_scale.is_some() => {
                        let inverse_gain = 1. / step.gain[i].max(1.);
                        remaining[i] *= inverse_gain;
                        inverse_gain
                    }
                    None => 1.,
                };
                self.inward_decay[i] = Some(factor * envelope);
                (offset[i] + remaining[i]) * envelope
            } else {
                self.raw[i]
                    .take()
                    .unwrap_or_else(|| inverse(offset[i], bounds[i]))
                    + remaining[i]
            };
            if next * direction <= 0. {
                offset[i] = 0.;
                remaining[i] = next;
            } else {
                offset[i] = if step.is_some() {
                    next
                } else {
                    if self.widget_scale.is_some() {
                        self.raw[i] = Some(next);
                    }
                    rubber_band(next, bounds[i])
                };
                remaining[i] = 0.;
            }
        }
        *stretch = self.tree_offset(offset);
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
                    let factor = self.inward_decay[i];
                    let gain = if self.widget_scale.is_some() && factor.is_none() {
                        step.gain[i]
                    } else {
                        1.
                    };
                    let motion = Return::impact(
                        time,
                        step,
                        offset[i],
                        movement[i] * factor.unwrap_or(1.),
                        excess[i],
                        gain,
                        Decay::for_widget(self.widget_scale),
                    );
                    self.transferred[i] = true;
                    offset[i] = motion.position;
                    self.returns[i] = Some(motion);
                }
            } else if excess[i] != 0. {
                let raw = self.raw[i].unwrap_or_else(|| inverse(offset[i], size[i])) + excess[i];
                if self.widget_scale.is_some() {
                    self.raw[i] = Some(raw);
                }
                offset[i] = rubber_band(raw, size[i]);
            }
        }
        let transferred = step.is_some()
            && self.transferred.iter().any(|&v| v)
            && (0..2).all(|i| self.transferred[i] || movement[i] == 0. || size[i] <= 0.);
        (self.tree_offset(offset), transferred)
    }

    pub(super) fn release(&mut self, stretch: Vector2dF, time: TimeTicks) {
        self.raw = [None; 2];
        let time = self.lift_time.take().unwrap_or(time);
        self.ended = true;
        self.held = false;
        for (motion, offset) in self.returns.iter_mut().zip(axes(stretch)) {
            if motion.is_none() && offset != 0. {
                // Even a pull that draws as zero must clear its continuous
                // tree value and complete cc's deferred scroll end.
                let start = if self.widget_scale.is_some() {
                    pixel(offset)
                } else {
                    offset
                };
                *motion = Some(Return::stationary(time, start));
            }
        }
    }

    pub(super) fn reconcile(&mut self, adjustment: Vector2dF) {
        for (i, (motion, amount)) in self.returns.iter_mut().zip(axes(adjustment)).enumerate() {
            if amount != 0. {
                self.raw[i] = None;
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
                *value = curve.at(time, self.widget_scale);
                if *value == 0. {
                    *motion = None;
                }
            }
        }
        self.tree_offset(offset)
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
            gain: [1.; 2],
            release_velocity_ratio: None,
        }
    }

    #[test]
    fn release_uses_only_the_axes_of_the_latched_scroller() {
        let mut first = step(8333);
        first.release_velocity_ratio = Some([-151.81 / 250., 199.75 / 250.]);
        assert!(first.requires_stretch([false, true]));
        assert!(first.requires_stretch([true, false]));
        assert!(!first.requires_stretch([true, true]));
        assert!(first.requires_stretch([false, false]));
        first.release_velocity_ratio = Some([0., -1.]);
        assert!(!first.requires_stretch([false, true]));
        assert!(!step(8333).requires_stretch([false, false]));
    }

    fn host_touch(scale: f64) -> TouchOverscroll {
        TouchOverscroll {
            widget_scale: Some(scale),
            ..Default::default()
        }
    }

    #[test]
    fn widget_pixels_keep_raw_pull_across_batches_at_three_x() {
        let mut touch = host_touch(3.);
        let mut stretch = y(0.);
        let extent = y(726. * 3.);
        for n in 1..=440 {
            (stretch, _) = touch.update(stretch, y(-3.), y(-3.), extent, ms(n), None);
            if n == 120 {
                assert_eq!(stretch, y(-181.5));
                assert_eq!(drawn_translation(stretch), y(-181.));
                assert_eq!(drawn_translation(y(181.5)), y(182.));
                let mut lift = touch.clone();
                lift.release(stretch, ms(n));
                assert_eq!(lift.sample(ms(n), stretch), y(-181.));
            }
        }
        assert_eq!(drawn_translation(stretch), y(-545.));
        let mut lift = touch.clone();
        lift.release(stretch, ms(440));
        assert_eq!(lift.sample(ms(440), stretch), y(-545.));
        assert_eq!(touch.unwind(&mut stretch, y(1330.), extent, None), y(10.));
        assert!(stretch.IsZero());
    }

    #[test]
    fn impact_matches_native_inside_on_and_outside_either_edge() {
        // UIKitCore 23D8133 _getBouncingDecelerationOffset: on a 1000 pt
        // range. One 8.333 ms step with 20 pt free travel at rate 0.998.
        // The inputs are distance from the edge and excess, in points.
        for (start, unused, position, velocity) in [
            (-1., 19., 17.548628052289, 2.200608687109),
            (0., 20., 36.790404027724, 2.191446715844),
            (1., 20., 19.314962114555, 2.191446715844),
        ] {
            for sign in [-1., 1.] {
                let motion = Return::impact(
                    ms(0), step(8333), f64::max(start, 0.) * sign,
                    20. * sign, unused * sign, 1., Decay::ScrollView,
                );
                assert!((motion.position - position * sign).abs() < 1e-9);
                assert!((motion.velocity - velocity * sign).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn impact_strips_gain_and_uses_elapsed_frame_steps() {
        let tick = step(8333);
        let regular = Return::impact(ms(0), tick, 0., 20., 20., 1., Decay::ScrollView);
        let mut boosted = Return::impact(ms(0), tick, 0., 65., 65., 3.25, Decay::ScrollView);
        let free_difference = (65. - 20.) * Decay::ScrollView.envelope(8.333);
        assert!((boosted.position - regular.position - free_difference).abs() < 1e-9);
        assert!((boosted.velocity - regular.velocity).abs() < 1e-9);
        let sampled = boosted.at(ms(16), Some(3.));
        assert!(sampled > 20.);
        assert_eq!(boosted.at(ms(16), Some(3.)), sampled);
        assert_eq!(boosted.at(ms(2000), Some(3.)), 0.);

        // Recorded 3x fast scroll, crossing the upper edge mid-step.
        let mut tick = step(8340);
        tick.gain = [1., 3.25];
        let delta = -4.8283 * Decay::ScrollView.travel(tick.deceleration_rate, 8.34) * tick.gain[1];
        let (bounce, _) = host_touch(3.).update(
            y(0.),
            y((delta * 3.) as f32),
            y(((delta + 31.67) * 3.) as f32),
            y(2178.),
            ms(8),
            Some(tick),
        );
        assert_eq!(drawn_translation(bounce), y(-85.));
    }

    #[test]
    fn half_pixels_are_signed_and_residue_ends_at_release() {
        let mut pixels = PixelMotion::default();
        assert_eq!(pixels.consume(y(-1.5), false, None), y(-1.));
        assert_eq!(pixels.consume(y(-1.5), false, None), y(-2.));
        assert_eq!(pixels.consume(y(0.4), false, None), y(0.));
        assert_eq!(pixels.consume(y(0.4), true, None), y(0.));
        assert_eq!(pixels.consume(y(0.4), true, None), y(1.));
        let mut excess = y(1.);
        pixels.at_edge(&mut excess);
        assert_eq!(excess, y(0.8));
    }

    #[test]
    fn consecutive_flings_restart_at_the_visible_pixel() {
        let advance = |pixels: &mut PixelMotion, at| {
            let bounds = (PointF::new(0., at), PointF::new(0., 100.));
            pixels.consume(y(1.4), true, Some(bounds)).y()
        };
        let mut motion = PixelMotion::default();
        assert_eq!(advance(&mut motion, 0.), 1.);
        assert_eq!(advance(&mut motion, 1.), 2.);
        assert_eq!(advance(&mut PixelMotion::default(), 1.), 1.);
        // A caught return left 0.36 px beyond the visible origin.
        let mut caught = PixelMotion::default();
        assert!((1.36 + advance(&mut caught, 1.36) - 2.).abs() < 1e-6);
        assert_eq!(advance(&mut caught, 2.), 2.);
        // Even a subpixel crossing must reach the elastic controller.
        let bounds = (PointF::new(0., 1.), PointF::new(0., 100.));
        let mut motion = PixelMotion::default();
        assert_eq!(motion.consume(y(-1.25), true, Some(bounds)), y(-1.25));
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
        let delta = y((2.397537 * Decay::Exponential.travel(0.998, 16.667)) as f32);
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
    fn host_return_uses_lift_time_and_settles_in_points() {
        for scale in [1., 2., 3.] {
            let mut touch = host_touch(scale);
            let stretch = y((-120. * scale) as f32);
            touch.lift_time = Some(ms(20));
            touch.release(stretch, ms(4));
            assert_eq!(touch.sample(ms(20), stretch), stretch);
            assert!(!touch.sample(ms(560), stretch).IsZero());
            assert!(touch.sample(ms(570), stretch).IsZero());
            assert!(!touch.moving());
        }
    }

    #[test]
    fn host_impact_keeps_its_clock_across_scroll_end() {
        let mut touch = host_touch(1.);
        touch.lift_time = Some(ms(10));
        let delta = y((2.397537 * Decay::ScrollView.travel(0.998, 16.667)) as f32);
        let (stretch, done) =
            touch.update(y(191.), delta, delta, y(874.), ms(17), Some(step(16667)));
        assert!(done);
        assert!((stretch.y() - 194.91564).abs() < 0.001);
        touch.release(stretch, ms(25));
        let mut skipped = touch.clone();
        for t in [25, 33, 42, 50, 58, 67] {
            touch.sample(ms(t), stretch);
        }
        // Short display intervals and a single long frame integrate differently.
        assert!((touch.sample(ms(100), stretch).y() - 151.00558).abs() < 0.001);
        assert!((skipped.sample(ms(100), stretch).y() - 149.44804).abs() < 0.001);
    }

    #[test]
    fn return_tracks_native_pull_at_device_pixel_precision() {
        // Recorded top-edge release at -115 2/3 pt on a 3x screen.
        let mut touch = host_touch(3.);
        touch.returns[1] = Some(Return {
            time: ms(0),
            position: -347.,
            velocity: -0.607697801 * 3.,
            rate: 0.998,
        });
        let mut stretch = y(-347.);
        for n in 1..=12 {
            let time = TimeTicks::FromMicroseconds(n * 1_000_000 / 60);
            stretch = touch.sample(time, stretch);
            if n % 3 == 0 {
                let expected = [-263., -188., -130., -88.][(n / 3 - 1) as usize];
                assert_eq!(drawn_translation(stretch), y(expected));
            }
        }
        assert!(touch.catch(Some(3.)));
        assert!(!touch.moving());
        touch.release(stretch, ms(440));
        assert_eq!(touch.sample(ms(440), stretch), y(-88.));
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
    fn inward_flick_stops_at_the_attenuated_velocity() {
        // A 16 pt stretch unwinds over two 60 Hz ticks. The free curve
        // would otherwise keep scrolling for another ten frames.
        let mut touch = host_touch(3.);
        let mut stretch = y(-48.);
        let mut pixels = PixelMotion::default();
        let mut position = 0.;
        for frame in 0..140 {
            let dt = 1000. / 60.;
            let speed = 0.864656988 * 3. * 0.998_f64.powf(frame as f64 * dt);
            let movement = y((speed * Decay::ScrollView.travel(0.998, dt)) as f32);
            let remaining = touch.unwind(&mut stretch, movement, y(2178.), Some(step(16667)));
            let bounds = (PointF::new(0., position), PointF::new(0., 3000.));
            position += pixels.consume(remaining, true, Some(bounds)).y();
            if frame >= 123 {
                assert_eq!(position, 878.);
            }
        }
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
