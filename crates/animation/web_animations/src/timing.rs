//! Web Animations effect timing, easing and progress (Blink Timing and
//! TimingCalculations). Script times are in milliseconds.
use animation_data::CSSPlaybackDirection;
use scroll_animation::cubic_bezier::CubicBezier;

/// Timing::FillMode (timing.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptFillMode {
    Auto,
    None,
    Forwards,
    Backwards,
    Both,
}

/// StepsTimingFunction::StepPosition (timing_function.h). jump-start /
/// jump-end are start / end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptStepPosition {
    Start,
    End,
    JumpBoth,
    JumpNone,
}

/// TimingFunction (platform/animation/timing_function.h): the easing of an
/// effect or of a keyframe.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptTimingFunction {
    /// `linear`, or `linear(...)` with its (input, output) points; inputs
    /// are fractions.
    Linear(Vec<(f64, f64)>),
    /// A cubic Bézier; `preset` keeps the keyword it was written as
    /// (CubicBezierTimingFunction::EaseType).
    CubicBezier {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        preset: Option<&'static str>,
    },
    Steps {
        count: u32,
        position: ScriptStepPosition,
    },
}

impl Default for ScriptTimingFunction {
    fn default() -> Self {
        Self::Linear(Vec::new())
    }
}

/// TimingFunction::LimitDirection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitDirection {
    Left,
    Right,
}

fn NumberString(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

impl ScriptTimingFunction {
    /// TimingFunction::Evaluate (gfx/animation/keyframe/timing_function.cc).
    pub fn Evaluate(&self, fraction: f64, limit: LimitDirection) -> f64 {
        match self {
            Self::Linear(points) if points.len() < 2 => fraction,
            Self::Linear(points) => {
                // LinearTimingFunction::GetValue: the segment around the
                // input, extrapolated from the first / last segment.
                let mut index = points
                    .iter()
                    .position(|(input, _)| *input > fraction)
                    .unwrap_or(points.len() - 1);
                if index == 0 {
                    index = 1;
                }
                let (start_input, start_output) = points[index - 1];
                let (end_input, end_output) = points[index];
                if end_input == start_input {
                    return end_output;
                }
                let ratio = (fraction - start_input) / (end_input - start_input);
                start_output + (end_output - start_output) * ratio
            }
            Self::CubicBezier { x1, y1, x2, y2, .. } => {
                CubicBezier::new(*x1, *y1, *x2, *y2).Solve(fraction)
            }
            Self::Steps { count, position } => {
                // StepsTimingFunction::GetPreciseValue.
                let steps = f64::from((*count).max(1));
                let start_offset = match position {
                    ScriptStepPosition::Start | ScriptStepPosition::JumpBoth => 1.0,
                    ScriptStepPosition::End | ScriptStepPosition::JumpNone => 0.0,
                };
                let mut current_step = (steps * fraction + start_offset).floor();
                if limit == LimitDirection::Left
                    && steps * fraction - (steps * fraction).floor() == 0.0
                {
                    current_step -= 1.0;
                }
                let jumps = match position {
                    ScriptStepPosition::Start | ScriptStepPosition::End => steps,
                    ScriptStepPosition::JumpBoth => steps + 1.0,
                    ScriptStepPosition::JumpNone => steps - 1.0,
                };
                if fraction >= 0.0 && current_step < 0.0 {
                    current_step = 0.0;
                }
                if fraction <= 1.0 && current_step > jumps {
                    current_step = jumps;
                }
                current_step / jumps
            }
        }
    }

    /// TimingFunction::ToString: the easing getTiming() reports.
    pub fn Serialize(&self) -> String {
        match self {
            Self::Linear(points) if points.is_empty() => "linear".into(),
            Self::Linear(points) => {
                let items = points
                    .iter()
                    .map(|(input, output)| {
                        format!("{} {}%", NumberString(*output), NumberString(input * 100.0))
                    })
                    .collect::<Vec<_>>();
                format!("linear({})", items.join(", "))
            }
            Self::CubicBezier {
                preset: Some(preset),
                ..
            } => (*preset).into(),
            Self::CubicBezier { x1, y1, x2, y2, .. } => format!(
                "cubic-bezier({}, {}, {}, {})",
                NumberString(*x1),
                NumberString(*y1),
                NumberString(*x2),
                NumberString(*y2)
            ),
            Self::Steps { count, position } => match position {
                ScriptStepPosition::Start => format!("steps({count}, start)"),
                ScriptStepPosition::End => format!("steps({count})"),
                ScriptStepPosition::JumpBoth => format!("steps({count}, jump-both)"),
                ScriptStepPosition::JumpNone => format!("steps({count}, jump-none)"),
            },
        }
    }
}

/// Timing (timing.h): the specified timing of an effect. Times are
/// milliseconds; `iteration_duration` None is `auto`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptTiming {
    pub start_delay: f64,
    pub end_delay: f64,
    pub fill_mode: ScriptFillMode,
    pub iteration_start: f64,
    pub iteration_count: f64,
    pub iteration_duration: Option<f64>,
    pub direction: CSSPlaybackDirection,
    pub timing_function: ScriptTimingFunction,
}

impl Default for ScriptTiming {
    fn default() -> Self {
        Self {
            start_delay: 0.0,
            end_delay: 0.0,
            fill_mode: ScriptFillMode::Auto,
            iteration_start: 0.0,
            iteration_count: 1.0,
            iteration_duration: None,
            direction: CSSPlaybackDirection::Normal,
            timing_function: ScriptTimingFunction::default(),
        }
    }
}

/// Timing::NormalizedTiming (timing.h) for a document timeline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NormalizedTiming {
    pub(crate) start_delay: f64,
    pub(crate) iteration_duration: f64,
    pub(crate) active_duration: f64,
    pub(crate) end_time: f64,
}

fn MultiplyZeroAlwaysGivesZero(x: f64, y: f64) -> f64 {
    if x == 0.0 || y == 0.0 {
        0.0
    } else {
        x * y
    }
}

impl ScriptTiming {
    /// AnimationEffect::EnsureNormalizedTiming (animation_effect.cc) for a
    /// monotonic timeline: auto duration is zero.
    pub(crate) fn Normalized(&self) -> NormalizedTiming {
        let iteration_duration = self.iteration_duration.unwrap_or(0.0);
        let active_duration = MultiplyZeroAlwaysGivesZero(iteration_duration, self.iteration_count);
        let end_time = (self.start_delay + active_duration + self.end_delay).max(0.0);
        NormalizedTiming {
            start_delay: self.start_delay,
            iteration_duration,
            active_duration,
            end_time,
        }
    }

    /// Timing::ResolvedFillMode for a keyframe effect.
    pub fn ResolvedFillMode(&self) -> ScriptFillMode {
        match self.fill_mode {
            ScriptFillMode::Auto => ScriptFillMode::None,
            fill => fill,
        }
    }
}

/// Timing::Phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Before,
    Active,
    After,
    None,
}

/// Timing::CalculatedTiming.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CalculatedTiming {
    pub(crate) progress: Option<f64>,
    pub(crate) current_iteration: Option<f64>,
    pub(crate) local_time: Option<f64>,
    pub(crate) is_current: bool,
}

const TIME_TOLERANCE: f64 = 0.001; // one microsecond, in milliseconds

fn TimingCalculationEpsilon() -> f64 {
    2.0 * f64::EPSILON
}

pub(crate) fn IsWithinAnimationTimeEpsilon(a: f64, b: f64) -> bool {
    (a - b).abs() <= TimingCalculationEpsilon()
}

fn IsWithinAnimationTimeTolerance(a: f64, b: f64) -> bool {
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= TIME_TOLERANCE
}

pub(crate) fn GreaterThanOrEqualWithinTimeTolerance(a: f64, b: f64) -> bool {
    a >= b - TIME_TOLERANCE
}

// timing_calculations.cc:113-160 CalculatePhase.
fn CalculatePhase(
    normalized: &NormalizedTiming,
    local_time: &mut Option<f64>,
    forwards: bool,
) -> Phase {
    let Some(time) = *local_time else {
        return Phase::None;
    };
    let before_active_boundary_time = normalized.start_delay.min(normalized.end_time).max(0.0);
    let mut time = time;
    if IsWithinAnimationTimeTolerance(time, before_active_boundary_time) {
        time = before_active_boundary_time;
    }
    *local_time = Some(time);
    if time < before_active_boundary_time {
        return Phase::Before;
    }
    if !forwards && time == before_active_boundary_time {
        return Phase::Before;
    }
    let active_after_boundary_time = (normalized.start_delay + normalized.active_duration)
        .min(normalized.end_time)
        .max(0.0);
    if IsWithinAnimationTimeTolerance(time, active_after_boundary_time) {
        time = active_after_boundary_time;
        *local_time = Some(time);
    }
    if time > active_after_boundary_time {
        return Phase::After;
    }
    if forwards && time == active_after_boundary_time {
        return Phase::After;
    }
    Phase::Active
}

// timing_calculations.cc:162-191 CalculateActiveTime.
fn CalculateActiveTime(
    normalized: &NormalizedTiming,
    fill: ScriptFillMode,
    local_time: Option<f64>,
    phase: Phase,
) -> Option<f64> {
    match phase {
        Phase::Before => matches!(fill, ScriptFillMode::Backwards | ScriptFillMode::Both)
            .then(|| (local_time.unwrap_or(0.0) - normalized.start_delay).max(0.0)),
        Phase::Active => Some(local_time.unwrap_or(0.0) - normalized.start_delay),
        Phase::After => {
            matches!(fill, ScriptFillMode::Forwards | ScriptFillMode::Both).then(|| {
                (local_time.unwrap_or(0.0) - normalized.start_delay)
                    .min(normalized.active_duration)
                    .max(0.0)
            })
        }
        Phase::None => None,
    }
}

impl ScriptTiming {
    /// Timing::CalculateTimings (timing.cc:200-278) for a keyframe effect
    /// of a document timeline.
    pub(crate) fn CalculateTimings(
        &self,
        local_time: Option<f64>,
        is_idle: bool,
        playback_rate: Option<f64>,
    ) -> CalculatedTiming {
        let normalized = self.Normalized();
        let mut local_time = local_time;
        let forwards = playback_rate.is_none_or(|rate| rate >= 0.0);
        let phase = CalculatePhase(&normalized, &mut local_time, forwards);
        let active_time =
            CalculateActiveTime(&normalized, self.ResolvedFillMode(), local_time, phase);
        // CalculateOverallProgress (timing_calculations.cc:193-217).
        let overall_progress = active_time.map(|active| {
            let progress = if IsWithinAnimationTimeTolerance(normalized.iteration_duration, 0.0) {
                if phase != Phase::Before {
                    self.iteration_count
                } else {
                    0.0
                }
            } else {
                active / normalized.iteration_duration
            };
            progress + self.iteration_start
        });
        // CalculateSimpleIterationProgress (timing_calculations.cc:219-252).
        let simple_iteration_progress = overall_progress.map(|overall| {
            let mut simple = if overall.is_infinite() {
                self.iteration_start % 1.0
            } else {
                overall % 1.0
            };
            if IsWithinAnimationTimeEpsilon(simple, 0.0)
                && matches!(phase, Phase::Active | Phase::After)
                && IsWithinAnimationTimeTolerance(
                    active_time.unwrap_or(0.0),
                    normalized.active_duration,
                )
                && !IsWithinAnimationTimeEpsilon(self.iteration_count, 0.0)
            {
                simple = 1.0;
            }
            simple
        });
        // CalculateCurrentIteration (timing_calculations.cc:254-284).
        let current_iteration = match active_time {
            None => None,
            Some(_) if phase == Phase::After && self.iteration_count.is_infinite() => {
                Some(f64::INFINITY)
            }
            Some(_) => overall_progress.map(|overall| {
                if simple_iteration_progress == Some(1.0) {
                    (overall.floor() - 1.0).max(0.0)
                } else {
                    overall.floor()
                }
            }),
        };
        // IsCurrentDirectionForwards / CalculateDirectedProgress.
        let iteration_is_even = current_iteration.is_some_and(|iteration| {
            iteration.is_infinite() || IsWithinAnimationTimeEpsilon(iteration % 2.0, 0.0)
        });
        let direction_forwards = match self.direction {
            CSSPlaybackDirection::Normal => true,
            CSSPlaybackDirection::Reverse => false,
            CSSPlaybackDirection::Alternate => iteration_is_even,
            CSSPlaybackDirection::AlternateReverse => !iteration_is_even,
        };
        let directed_progress = simple_iteration_progress.map(|simple| {
            if direction_forwards {
                simple
            } else {
                1.0 - simple
            }
        });
        // CalculateTransformedProgress (timing_calculations.cc:320-353).
        let progress = directed_progress.map(|mut directed| {
            let before = if direction_forwards {
                phase == Phase::Before
            } else {
                phase == Phase::After
            };
            if phase == Phase::After {
                if direction_forwards && IsWithinAnimationTimeEpsilon(directed, 1.0) {
                    directed = 1.0;
                } else if !direction_forwards && IsWithinAnimationTimeEpsilon(directed, 0.0) {
                    directed = 0.0;
                }
            }
            self.timing_function.Evaluate(
                directed,
                if before {
                    LimitDirection::Left
                } else {
                    LimitDirection::Right
                },
            )
        });
        let is_in_play = phase == Phase::Active;
        let _ = is_idle;
        CalculatedTiming {
            progress,
            current_iteration,
            local_time,
            is_current: is_in_play
                || (playback_rate.is_some_and(|rate| rate > 0.0) && phase == Phase::Before)
                || (playback_rate.is_some_and(|rate| rate < 0.0) && phase == Phase::After),
        }
    }
}

/// ComputedEffectTiming (timing.cc:139-198 getComputedTiming).
#[derive(Clone, Debug)]
pub struct ScriptComputedTiming {
    pub timing: ScriptTiming,
    pub resolved_fill: ScriptFillMode,
    pub duration: f64,
    pub end_time: f64,
    pub active_duration: f64,
    pub local_time: Option<f64>,
    pub progress: Option<f64>,
    pub current_iteration: Option<f64>,
}

/// AnimationEffect::getComputedTiming (timing.cc:139-198) and
/// Animation::IsRelevant (effect current or in effect, animation.cc) of an
/// effect of `timing` whose animation plays at rate 1 and is at
/// `local_time` (milliseconds; None while the animation is idle): the
/// CSSAnimation / CSSTransition objects' effects (`css_animation_objects`).
pub fn ComputedTimingAt(
    timing: &ScriptTiming,
    local_time: Option<f64>,
) -> (ScriptComputedTiming, bool) {
    let normalized = timing.Normalized();
    let calculated = timing.CalculateTimings(local_time, local_time.is_none(), Some(1.0));
    let in_effect = calculated.progress.is_some();
    (
        ScriptComputedTiming {
            timing: timing.clone(),
            resolved_fill: timing.ResolvedFillMode(),
            duration: normalized.iteration_duration,
            end_time: normalized.end_time,
            active_duration: normalized.active_duration,
            local_time: calculated.local_time,
            progress: in_effect.then_some(calculated.progress).flatten(),
            current_iteration: in_effect.then_some(calculated.current_iteration).flatten(),
        },
        calculated.is_current || in_effect,
    )
}

/// AnimationEffect::getComputedTiming of an effect of `timing` whose
/// animation is idle (no local time, progress or iteration).
pub fn IdleComputedTiming(timing: &ScriptTiming) -> ScriptComputedTiming {
    ComputedTimingAt(timing, None).0
}
