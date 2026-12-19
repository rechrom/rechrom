//! Script (Web Animations API) animations of the document timeline.
//!
//! Chromium source (pinned 6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
//! - core/animation/animation.cc: the play-state machine (play / pause /
//!   reverse / finish / cancel / updatePlaybackRate, the current-time and
//!   start-time setters, pending play / pause tasks, the finished-state
//!   procedure and its finish notification, the ready / finished promises);
//! - core/animation/timing.cc (Timing::CalculateTimings, getComputedTiming)
//!   and timing_calculations.cc (phases, active time, overall / simple /
//!   directed / transformed progress);
//! - core/animation/keyframe_effect_model.cc (keyframe interval selection)
//!   and keyframe_effect.cc;
//! - core/animation/document_timeline.cc / animation_clock.cc (the
//!   document timeline's current time) and pending_animations.cc
//!   (PendingAnimations::Update commits pending play / pause tasks after
//!   paint).
//!
//! The JavaScript objects (Animation, KeyframeEffect, DocumentTimeline, the
//! promises and AnimationPlaybackEvents) are the WebAPI area's
//! (`webapi_animation`). This module owns the timing model those objects
//! read and mutate; it reports the promise transitions, the async finish
//! microtask and the queued finish / cancel events as
//! [`ScriptAnimationNotification`]s, which the area drains, and samples
//! every effect into the Animation cascade bucket (the same
//! `AnimationStyleSample` path as CSS animations), never inline style.
//!
//! Not translated: scroll-driven timelines and animation ranges,
//! composite add / accumulate (every keyframe replaces), the compositor
//! (script effects sample on the document sequence), replaceable-animation
//! removal. The CSSAnimation / CSSTransition script objects are
//! `css_animation_objects`, over the CSS engine's own animations.

use crate::{AnimationCascadeOrigin, AnimationStyleSample, CSSPlaybackDirection};
use cssom::CSSDeclaration;
use scroll_animation::cubic_bezier::CubicBezier;
use std::collections::BTreeMap;

/// The style effect ids of script animations: above every CSS animation id
/// (which start at 1 << 63), so a script animation composites after the CSS
/// animations of the same element (Blink's animation composite order: CSS
/// animations, then script animations by sequence number).
const SCRIPT_SAMPLE_BASE: u64 = (1u64 << 63) | (1u64 << 62);

// ------------------------------------------------------------ timing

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
struct NormalizedTiming {
    start_delay: f64,
    iteration_duration: f64,
    active_duration: f64,
    end_time: f64,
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
    fn Normalized(&self) -> NormalizedTiming {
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
struct CalculatedTiming {
    progress: Option<f64>,
    current_iteration: Option<f64>,
    local_time: Option<f64>,
    is_current: bool,
}

const TIME_TOLERANCE: f64 = 0.001; // one microsecond, in milliseconds

fn TimingCalculationEpsilon() -> f64 {
    2.0 * f64::EPSILON
}

fn IsWithinAnimationTimeEpsilon(a: f64, b: f64) -> bool {
    (a - b).abs() <= TimingCalculationEpsilon()
}

fn IsWithinAnimationTimeTolerance(a: f64, b: f64) -> bool {
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= TIME_TOLERANCE
}

fn GreaterThanOrEqualWithinTimeTolerance(a: f64, b: f64) -> bool {
    a >= b - TIME_TOLERANCE
}

// timing_calculations.cc:113-160 CalculatePhase.
fn CalculatePhase(normalized: &NormalizedTiming, local_time: &mut Option<f64>, forwards: bool) -> Phase {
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
        Phase::After => matches!(fill, ScriptFillMode::Forwards | ScriptFillMode::Both).then(|| {
            (local_time.unwrap_or(0.0) - normalized.start_delay)
                .min(normalized.active_duration)
                .max(0.0)
        }),
        Phase::None => None,
    }
}

impl ScriptTiming {
    /// Timing::CalculateTimings (timing.cc:200-278) for a keyframe effect
    /// of a document timeline.
    fn CalculateTimings(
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
        let directed_progress = simple_iteration_progress
            .map(|simple| if direction_forwards { simple } else { 1.0 - simple });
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
pub(crate) fn ComputedTimingAt(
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

// ------------------------------------------------------------ keyframes

/// EffectModel::CompositeOperation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptComposite {
    Replace,
    Add,
    Accumulate,
}

/// One StringKeyframe (string_keyframe.h) after EffectInput::Convert.
#[derive(Clone, Debug)]
pub struct ScriptKeyframe {
    pub offset: Option<f64>,
    pub easing: ScriptTimingFunction,
    pub composite: Option<ScriptComposite>,
    /// The (CSS property name, value) pairs as set
    /// (StringKeyframe::SetCSSPropertyValue), for getKeyframes().
    pub properties: Vec<(String, String)>,
    /// The parsed longhand declarations the pairs expand to.
    pub declarations: Vec<CSSDeclaration>,
}

/// KeyframeEffect (keyframe_effect.h) state the engine owns.
struct ScriptEffect {
    target: Option<u64>,
    keyframes: Vec<ScriptKeyframe>,
    /// The underlying (neutral keyframe) values of properties that lack a
    /// 0% or 100% keyframe, read when the keyframes were set.
    neutral: Vec<CSSDeclaration>,
    timing: ScriptTiming,
    composite: ScriptComposite,
    animation: Option<u64>,
}

/// KeyframeEffectModelBase::GetComputedOffsets (keyframe_effect_model.cc):
/// missing offsets are spaced evenly between their resolved neighbours, the
/// first defaults to 0 and the last (or a sole keyframe) to 1.
pub fn ComputedOffsets(keyframes: &[ScriptKeyframe]) -> Vec<f64> {
    let count = keyframes.len();
    let mut result: Vec<Option<f64>> = keyframes.iter().map(|keyframe| keyframe.offset).collect();
    if count == 0 {
        return Vec::new();
    }
    if count > 1 && result[0].is_none() {
        result[0] = Some(0.0);
    }
    if result[count - 1].is_none() {
        result[count - 1] = Some(1.0);
    }
    let mut last_index = 0;
    for index in 1..count {
        if let Some(offset) = result[index] {
            let start = result[last_index].unwrap_or(0.0);
            let span = (index - last_index) as f64;
            for between in last_index + 1..index {
                result[between] =
                    Some(start + (offset - start) * (between - last_index) as f64 / span);
            }
            last_index = index;
        }
    }
    result.into_iter().map(|offset| offset.unwrap_or(0.0)).collect()
}

/// The interpolation of one property between two keyframe values: the
/// engine's numeric template interpolation, or the discrete animation
/// type (the 50% flip) for values it cannot interpolate and for
/// unregistered custom properties.
fn InterpolateValue(property: &str, start: &str, end: &str, fraction: f64) -> String {
    if !property.starts_with("--") {
        if let Some(value) = crate::InterpolateCSSValue(property, start, end, fraction) {
            return value;
        }
    }
    if fraction < 0.5 { start } else { end }.to_owned()
}

impl ScriptEffect {
    /// KeyframeEffectModelBase::Sample at transformed progress `fraction`:
    /// per property the keyframe interval whose [apply_from, apply_to)
    /// range holds the fraction (the first interval extends to -inf and the
    /// last to +inf, keyframe_effect_model.cc
    /// EnsureInterpolationEffectPopulated), eased by its start keyframe's
    /// easing.
    fn Sample(&self, fraction: f64) -> Vec<CSSDeclaration> {
        let offsets = ComputedOffsets(&self.keyframes);
        let mut properties = Vec::<String>::new();
        for keyframe in &self.keyframes {
            for declaration in &keyframe.declarations {
                if !declaration.important && !properties.contains(&declaration.property) {
                    properties.push(declaration.property.clone());
                }
            }
        }
        let mut result = Vec::new();
        for property in properties {
            let mut frames: Vec<(f64, &str, &ScriptTimingFunction)> = Vec::new();
            for (keyframe, offset) in self.keyframes.iter().zip(&offsets) {
                if let Some(declaration) = keyframe
                    .declarations
                    .iter()
                    .rev()
                    .find(|declaration| declaration.property == property && !declaration.important)
                {
                    frames.push((*offset, declaration.value.as_str(), &keyframe.easing));
                }
            }
            let linear = ScriptTimingFunction::default();
            let neutral = self
                .neutral
                .iter()
                .find(|declaration| declaration.property == property)
                .map(|declaration| declaration.value.as_str());
            if frames.first().is_some_and(|frame| frame.0 != 0.0) {
                let Some(value) = neutral else { continue };
                frames.insert(0, (0.0, value, &linear));
            }
            if frames.last().is_some_and(|frame| frame.0 != 1.0) {
                let Some(value) = neutral else { continue };
                frames.push((1.0, value, &linear));
            }
            if frames.len() < 2 {
                continue;
            }
            let last = frames.len() - 2;
            let mut chosen = None;
            for index in 0..=last {
                let start = frames[index].0;
                let end = frames[index + 1].0;
                let apply_from = if index == 0 { f64::NEG_INFINITY } else { start };
                let apply_to = if index == last { f64::INFINITY } else { end };
                if apply_from == apply_to {
                    continue;
                }
                if fraction >= apply_from && fraction < apply_to {
                    chosen = Some(index);
                    break;
                }
            }
            let Some(index) = chosen else { continue };
            let (start_offset, start_value, easing) = frames[index];
            let (end_offset, end_value, _) = frames[index + 1];
            let local = if end_offset == start_offset {
                if fraction < start_offset { 0.0 } else { 1.0 }
            } else {
                (fraction - start_offset) / (end_offset - start_offset)
            };
            let eased = easing.Evaluate(local, LimitDirection::Right);
            result.push(CSSDeclaration {
                value: InterpolateValue(&property, start_value, end_value, eased),
                property,
                important: false,
            });
        }
        result
    }
}

/// The properties of `keyframes` that lack a 0% or 100% keyframe: they
/// need the underlying value as their neutral keyframe
/// (KeyframeEffectModelBase's neutral keyframes).
pub fn PropertiesNeedingNeutral(keyframes: &[ScriptKeyframe]) -> Vec<String> {
    {
        let offsets = ComputedOffsets(keyframes);
        let mut result = Vec::<String>::new();
        let mut seen = Vec::<String>::new();
        for keyframe in keyframes {
            for declaration in &keyframe.declarations {
                if !seen.contains(&declaration.property) {
                    seen.push(declaration.property.clone());
                }
            }
        }
        for property in seen {
            let present = keyframes
                .iter()
                .zip(&offsets)
                .filter(|(keyframe, _)| {
                    keyframe
                        .declarations
                        .iter()
                        .any(|declaration| declaration.property == property)
                })
                .map(|(_, offset)| *offset)
                .collect::<Vec<_>>();
            if present.first() != Some(&0.0) || present.last() != Some(&1.0) {
                result.push(property);
            }
        }
        result
    }
}

// ------------------------------------------------------------ animations

/// V8AnimationPlayState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptPlayState {
    Idle,
    Pending,
    Running,
    Paused,
    Finished,
}

impl ScriptPlayState {
    pub fn AsStr(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Finished => "finished",
        }
    }
}

/// Which promise of an Animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationPromiseKind {
    Ready,
    Finished,
}

/// AnimationPromise (ScriptPromiseProperty<Animation, DOMException>) state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationPromiseState {
    Pending,
    Resolved,
    Rejected,
}

/// One AnimationPromise: whether script created it (`ready_promise_` /
/// `finished_promise_` is non-null) and the current promise of its
/// property. Reset makes a new pending promise (a new generation).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PromiseSlot {
    pub(crate) created: bool,
    pub(crate) state: AnimationPromiseState,
    pub(crate) generation: u64,
}

impl Default for PromiseSlot {
    fn default() -> Self {
        Self {
            created: false,
            state: AnimationPromiseState::Pending,
            generation: 0,
        }
    }
}

/// The queued AnimationPlaybackEvent types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationEventKind {
    Finish,
    Cancel,
}

/// Work for the script objects that the timing model produced, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptAnimationNotification {
    /// Resolve (or reject with an AbortError) the promise `generation` of
    /// the animation's ready / finished property.
    SettlePromise {
        animation: u64,
        promise: AnimationPromiseKind,
        generation: u64,
        resolved: bool,
    },
    /// Animation::ScheduleAsyncFinish: enqueue a microtask that calls
    /// [`ScriptAnimations::AsyncFinishMicrotask`].
    ScheduleAsyncFinish { animation: u64 },
    /// QueueFinishedEvent / the cancel event: an AnimationPlaybackEvent the
    /// Document enqueues as an animation-frame event when the Animation has
    /// listeners of its type.
    QueueEvent {
        animation: u64,
        kind: AnimationEventKind,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
    },
}

/// A script call the timing model rejects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptAnimationError {
    InvalidState(&'static str),
    TypeError(&'static str),
    UnknownObject,
}

/// Animation (animation.h) timing state.
struct ScriptAnimation {
    effect: Option<u64>,
    timeline: Option<u64>,
    start_time: Option<f64>,
    hold_time: Option<f64>,
    previous_current_time: Option<f64>,
    playback_rate: f64,
    pending_playback_rate: Option<f64>,
    pending_play: bool,
    pending_pause: bool,
    ready: PromiseSlot,
    finished: PromiseSlot,
    pending_finish_notification: bool,
    committed_finish_notification: bool,
    has_queued_microtask: bool,
    /// The (node, declarations) last published for this animation.
    last_sample: Option<(u64, Vec<CSSDeclaration>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UpdateType {
    Continuous,
    Discontinuous,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NotificationType {
    Async,
    Sync,
}

/// The document's script animations, effects and timelines.
pub struct ScriptAnimations {
    /// AnimationClock time of the document timeline (milliseconds since the
    /// time origin), once known.
    clock_time: Option<f64>,
    /// AnimationClock::can_dynamically_update_time_.
    can_dynamically_update_time: bool,
    /// Timeline id -> origin time (DocumentTimelineOptions.originTime); 0 is
    /// the document's default timeline.
    timelines: BTreeMap<u64, f64>,
    next_timeline: u64,
    effects: BTreeMap<u64, ScriptEffect>,
    animations: BTreeMap<u64, ScriptAnimation>,
    next_id: u64,
    notifications: Vec<ScriptAnimationNotification>,
    samples: Vec<AnimationStyleSample>,
}

impl Default for ScriptAnimations {
    fn default() -> Self {
        let mut timelines = BTreeMap::new();
        timelines.insert(0, 0.0);
        Self {
            clock_time: None,
            can_dynamically_update_time: true,
            timelines,
            next_timeline: 1,
            effects: BTreeMap::new(),
            animations: BTreeMap::new(),
            next_id: 1,
            notifications: Vec::new(),
            samples: Vec::new(),
        }
    }
}

/// The document's default timeline (`document.timeline`).
pub const DOCUMENT_TIMELINE: u64 = 0;

fn LessThanOrEqualTo(left: Option<f64>, right: f64) -> bool {
    left.is_some_and(|left| left <= right)
}

impl ScriptAnimations {
    // ---------------------------------------------------------- clock

    /// AnimationClock::UpdateTime at a rendering opportunity
    /// (PageAnimator::ServiceScriptedAnimations): the frame time locks the
    /// clock until PostAnimate.
    pub(crate) fn UpdateTime(&mut self, frame_time: f64) {
        if self.clock_time.is_none_or(|time| frame_time > time) {
            self.clock_time = Some(frame_time);
        }
        self.can_dynamically_update_time = false;
    }

    /// PageAnimator::PostAnimate: without a pending requestAnimationFrame
    /// the clock may follow the current time outside frames.
    pub(crate) fn PostAnimate(&mut self, next_frame_has_pending_raf: bool) {
        if !next_frame_has_pending_raf {
            self.can_dynamically_update_time = true;
        }
    }

    /// AnimationClock::CurrentTime's dynamic update for a script read at
    /// `now` (milliseconds since the time origin).
    pub fn UpdateDynamicTime(&mut self, now: f64) {
        if self.can_dynamically_update_time && self.clock_time.is_none_or(|time| now > time) {
            self.clock_time = Some(now);
        }
    }

    /// DocumentTimeline::CurrentTime of `timeline`.
    pub fn TimelineCurrentTime(&self, timeline: u64) -> Option<f64> {
        let origin = self.timelines.get(&timeline)?;
        self.clock_time.map(|time| time - origin)
    }

    /// new DocumentTimeline(options): a timeline offset by `origin_time`.
    pub fn CreateTimeline(&mut self, origin_time: f64) -> u64 {
        let id = self.next_timeline;
        self.next_timeline += 1;
        self.timelines.insert(id, origin_time);
        id
    }

    // ---------------------------------------------------------- effects

    /// KeyframeEffect::Create: a new effect (not yet associated).
    pub fn CreateEffect(
        &mut self,
        target: Option<u64>,
        keyframes: Vec<ScriptKeyframe>,
        neutral: Vec<CSSDeclaration>,
        timing: ScriptTiming,
        composite: ScriptComposite,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.effects.insert(
            id,
            ScriptEffect {
                target,
                keyframes,
                neutral,
                timing,
                composite,
                animation: None,
            },
        );
        id
    }

    pub fn EffectTarget(&self, effect: u64) -> Option<u64> {
        self.effects.get(&effect)?.target
    }
    pub fn EffectTiming(&self, effect: u64) -> Option<&ScriptTiming> {
        Some(&self.effects.get(&effect)?.timing)
    }
    pub fn EffectKeyframes(&self, effect: u64) -> Option<&[ScriptKeyframe]> {
        Some(&self.effects.get(&effect)?.keyframes)
    }
    pub fn EffectComposite(&self, effect: u64) -> Option<ScriptComposite> {
        Some(self.effects.get(&effect)?.composite)
    }
    pub fn EffectAnimation(&self, effect: u64) -> Option<u64> {
        self.effects.get(&effect)?.animation
    }

    /// KeyframeEffect::setTarget.
    pub fn SetEffectTarget(&mut self, effect: u64, target: Option<u64>) {
        let Some(owner) = self.effects.get_mut(&effect) else { return };
        if owner.target == target {
            return;
        }
        owner.target = target;
        let animation = owner.animation;
        if let Some(animation) = animation {
            self.EffectInvalidated(animation);
        }
        self.Sample();
    }

    /// KeyframeEffect::setKeyframes.
    pub fn SetEffectKeyframes(
        &mut self,
        effect: u64,
        keyframes: Vec<ScriptKeyframe>,
        neutral: Vec<CSSDeclaration>,
    ) {
        let Some(owner) = self.effects.get_mut(&effect) else { return };
        owner.keyframes = keyframes;
        owner.neutral = neutral;
        let animation = owner.animation;
        if let Some(animation) = animation {
            self.EffectInvalidated(animation);
        }
        self.Sample();
    }

    /// KeyframeEffect::setComposite.
    pub fn SetEffectComposite(&mut self, effect: u64, composite: ScriptComposite) {
        if let Some(owner) = self.effects.get_mut(&effect) {
            owner.composite = composite;
        }
    }

    /// AnimationEffect::updateTiming (animation_effect.cc): the updated
    /// timing invalidates the animation (EffectInvalidated).
    pub fn SetEffectTiming(&mut self, effect: u64, timing: ScriptTiming) {
        let Some(owner) = self.effects.get_mut(&effect) else { return };
        if owner.timing == timing {
            return;
        }
        owner.timing = timing;
        let animation = owner.animation;
        if let Some(animation) = animation {
            self.EffectInvalidated(animation);
        }
        self.Sample();
    }

    /// AnimationEffect::getComputedTiming.
    pub fn ComputedTiming(&self, effect: u64) -> Option<ScriptComputedTiming> {
        let owner = self.effects.get(&effect)?;
        let normalized = owner.timing.Normalized();
        let (local_time, is_idle, rate) = match owner.animation.and_then(|id| self.animations.get(&id)) {
            Some(animation) => {
                let idle = self.CalculateAnimationPlayState(animation) == ScriptPlayState::Idle;
                (
                    if idle { None } else { self.CurrentTimeInternal(animation) },
                    idle,
                    Some(animation.playback_rate),
                )
            }
            None => (None, true, None),
        };
        let calculated = owner.timing.CalculateTimings(local_time, is_idle, rate);
        let in_effect = calculated.progress.is_some();
        Some(ScriptComputedTiming {
            timing: owner.timing.clone(),
            resolved_fill: owner.timing.ResolvedFillMode(),
            duration: normalized.iteration_duration,
            end_time: normalized.end_time,
            active_duration: normalized.active_duration,
            local_time: calculated.local_time,
            progress: in_effect.then_some(calculated.progress).flatten(),
            current_iteration: in_effect.then_some(calculated.current_iteration).flatten(),
        })
    }

    // ---------------------------------------------------------- animations

    /// Animation::Create(effect, timeline): a new idle animation.
    pub fn CreateAnimation(&mut self, effect: Option<u64>, timeline: Option<u64>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.animations.insert(
            id,
            ScriptAnimation {
                effect: None,
                timeline,
                start_time: None,
                hold_time: None,
                previous_current_time: None,
                playback_rate: 1.0,
                pending_playback_rate: None,
                pending_play: false,
                pending_pause: false,
                ready: PromiseSlot::default(),
                finished: PromiseSlot::default(),
                pending_finish_notification: false,
                committed_finish_notification: false,
                has_queued_microtask: false,
                last_sample: None,
            },
        );
        if effect.is_some() {
            self.SetEffect(id, effect);
        }
        id
    }

    /// The animations in composite order (sequence number), with their
    /// effect's target.
    pub fn Animations(&self) -> impl Iterator<Item = (u64, Option<u64>)> + '_ {
        self.animations.iter().map(|(id, animation)| {
            (
                *id,
                animation
                    .effect
                    .and_then(|effect| self.effects.get(&effect))
                    .and_then(|effect| effect.target),
            )
        })
    }

    /// Animation::effect.
    pub fn AnimationEffect(&self, animation: u64) -> Option<u64> {
        self.animations.get(&animation)?.effect
    }
    /// Animation::timeline.
    pub fn AnimationTimeline(&self, animation: u64) -> Option<u64> {
        self.animations.get(&animation)?.timeline
    }

    /// Whether `animation` is relevant (Animation::IsRelevant, for
    /// getAnimations): its effect is current or in effect.
    pub fn IsRelevant(&self, animation: u64) -> bool {
        let Some(owner) = self.animations.get(&animation) else {
            return false;
        };
        let Some(effect) = owner.effect.and_then(|effect| self.effects.get(&effect)) else {
            return false;
        };
        let idle = self.CalculateAnimationPlayState(owner) == ScriptPlayState::Idle;
        let local_time = if idle { None } else { self.CurrentTimeInternal(owner) };
        let calculated = effect
            .timing
            .CalculateTimings(local_time, idle, Some(owner.playback_rate));
        calculated.is_current || calculated.progress.is_some()
    }

    fn TimelineTime(&self, animation: &ScriptAnimation) -> Option<f64> {
        animation
            .timeline
            .and_then(|timeline| self.TimelineCurrentTime(timeline))
    }

    fn EffectEnd(&self, animation: &ScriptAnimation) -> f64 {
        animation
            .effect
            .and_then(|effect| self.effects.get(&effect))
            .map_or(0.0, |effect| effect.timing.Normalized().end_time)
    }

    fn EffectivePlaybackRate(animation: &ScriptAnimation) -> f64 {
        animation.pending_playback_rate.unwrap_or(animation.playback_rate)
    }

    // animation.cc:1327-1337 CalculateCurrentTime.
    fn CalculateCurrentTime(&self, animation: &ScriptAnimation) -> Option<f64> {
        let start_time = animation.start_time?;
        let timeline_time = self.TimelineTime(animation)?;
        Some((timeline_time - start_time) * animation.playback_rate)
    }

    // animation.cc:696-698 CurrentTimeInternal.
    fn CurrentTimeInternal(&self, animation: &ScriptAnimation) -> Option<f64> {
        animation
            .hold_time
            .or_else(|| self.CalculateCurrentTime(animation))
    }

    // animation.cc:1314-1325 CalculateStartTime.
    fn CalculateStartTime(&self, animation: &ScriptAnimation, current_time: f64) -> Option<f64> {
        self.TimelineTime(animation)
            .map(|timeline_time| timeline_time - current_time / animation.playback_rate)
    }

    // animation.cc:467-476 Limited.
    fn Limited(&self, animation: &ScriptAnimation, current_time: Option<f64>) -> bool {
        let Some(current_time) = current_time else {
            return false;
        };
        let rate = Self::EffectivePlaybackRate(animation);
        (rate < 0.0 && current_time <= 0.0)
            || (rate > 0.0
                && GreaterThanOrEqualWithinTimeTolerance(current_time, self.EffectEnd(animation)))
    }

    // animation.cc:1557-1586 CalculateAnimationPlayState.
    fn CalculateAnimationPlayState(&self, animation: &ScriptAnimation) -> ScriptPlayState {
        let current_time = self.CurrentTimeInternal(animation);
        if current_time.is_none()
            && animation.start_time.is_none()
            && !animation.pending_play
            && !animation.pending_pause
        {
            return ScriptPlayState::Idle;
        }
        if animation.pending_pause || (animation.start_time.is_none() && !animation.pending_play) {
            return ScriptPlayState::Paused;
        }
        if self.Limited(animation, current_time) {
            return ScriptPlayState::Finished;
        }
        ScriptPlayState::Running
    }

    /// Animation::playState.
    pub fn PlayState(&self, animation: u64) -> ScriptPlayState {
        self.animations
            .get(&animation)
            .map_or(ScriptPlayState::Idle, |owner| self.CalculateAnimationPlayState(owner))
    }
    /// Animation::pending.
    pub fn Pending(&self, animation: u64) -> bool {
        self.animations
            .get(&animation)
            .is_some_and(|owner| owner.pending_play || owner.pending_pause)
    }
    /// Animation::currentTime.
    pub fn CurrentTime(&self, animation: u64) -> Option<f64> {
        self.CurrentTimeInternal(self.animations.get(&animation)?)
    }
    /// Animation::startTime.
    pub fn StartTime(&self, animation: u64) -> Option<f64> {
        self.animations.get(&animation)?.start_time
    }
    /// Animation::playbackRate.
    pub fn PlaybackRate(&self, animation: u64) -> f64 {
        self.animations
            .get(&animation)
            .map_or(1.0, |owner| owner.playback_rate)
    }

    fn Get(&mut self, animation: u64) -> Result<&mut ScriptAnimation, ScriptAnimationError> {
        self.animations
            .get_mut(&animation)
            .ok_or(ScriptAnimationError::UnknownObject)
    }

    pub(crate) fn Notify(&mut self, notification: ScriptAnimationNotification) {
        self.notifications.push(notification);
    }

    /// The promise of `kind` as script reads it (Animation::ready /
    /// Animation::finished): created on the first read, resolved at once
    /// when not pending (ready) or when finished without a pending finish
    /// notification (finished). Returns (generation, state).
    pub fn ReadPromise(
        &mut self,
        animation: u64,
        kind: AnimationPromiseKind,
    ) -> Option<(u64, AnimationPromiseState)> {
        let (pending, finished) = {
            let owner = self.animations.get(&animation)?;
            (
                owner.pending_play || owner.pending_pause,
                self.CalculateAnimationPlayState(owner) == ScriptPlayState::Finished
                    && !owner.pending_finish_notification,
            )
        };
        let owner = self.animations.get_mut(&animation)?;
        let slot = match kind {
            AnimationPromiseKind::Ready => &mut owner.ready,
            AnimationPromiseKind::Finished => &mut owner.finished,
        };
        if !slot.created {
            slot.created = true;
            slot.generation += 1;
            slot.state = AnimationPromiseState::Pending;
            let resolve = match kind {
                AnimationPromiseKind::Ready => !pending,
                AnimationPromiseKind::Finished => finished,
            };
            if resolve {
                slot.state = AnimationPromiseState::Resolved;
            }
        }
        Some((slot.generation, slot.state))
    }

    fn Slot(animation: &mut ScriptAnimation, kind: AnimationPromiseKind) -> &mut PromiseSlot {
        match kind {
            AnimationPromiseKind::Ready => &mut animation.ready,
            AnimationPromiseKind::Finished => &mut animation.finished,
        }
    }

    /// AnimationPromise::Resolve of a created promise.
    fn ResolvePromise(&mut self, id: u64, kind: AnimationPromiseKind) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        let slot = Self::Slot(animation, kind);
        if !slot.created || slot.state != AnimationPromiseState::Pending {
            return;
        }
        slot.state = AnimationPromiseState::Resolved;
        let generation = slot.generation;
        self.Notify(ScriptAnimationNotification::SettlePromise {
            animation: id,
            promise: kind,
            generation,
            resolved: true,
        });
    }

    /// AnimationPromise::Reset: a new pending promise on the next read.
    fn ResetPromise(&mut self, id: u64, kind: AnimationPromiseKind) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        let slot = Self::Slot(animation, kind);
        if slot.created {
            slot.generation += 1;
            slot.state = AnimationPromiseState::Pending;
        }
    }

    /// Animation::RejectAndResetPromise: reject with an AbortError, then
    /// reset.
    fn RejectAndResetPromise(&mut self, id: u64, kind: AnimationPromiseKind) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        let slot = Self::Slot(animation, kind);
        if !slot.created {
            return;
        }
        let generation = slot.generation;
        slot.generation += 1;
        slot.state = AnimationPromiseState::Pending;
        self.Notify(ScriptAnimationNotification::SettlePromise {
            animation: id,
            promise: kind,
            generation,
            resolved: false,
        });
    }

    fn PromiseCreated(&self, id: u64, kind: AnimationPromiseKind) -> bool {
        self.animations.get(&id).is_some_and(|animation| match kind {
            AnimationPromiseKind::Ready => animation.ready.created,
            AnimationPromiseKind::Finished => animation.finished.created,
        })
    }

    fn PromiseState(&self, id: u64, kind: AnimationPromiseKind) -> AnimationPromiseState {
        self.animations.get(&id).map_or(AnimationPromiseState::Pending, |animation| match kind {
            AnimationPromiseKind::Ready => animation.ready.state,
            AnimationPromiseKind::Finished => animation.finished.state,
        })
    }

    fn ResolveReadyIfPending(&mut self, id: u64) {
        if self.PromiseCreated(id, AnimationPromiseKind::Ready)
            && self.PromiseState(id, AnimationPromiseKind::Ready) == AnimationPromiseState::Pending
        {
            self.ResolvePromise(id, AnimationPromiseKind::Ready);
        }
    }

    // animation.cc:2377-2383 ApplyPendingPlaybackRate.
    fn ApplyPendingPlaybackRate(animation: &mut ScriptAnimation) {
        if let Some(rate) = animation.pending_playback_rate.take() {
            animation.playback_rate = rate;
        }
    }

    // animation.cc:617-639 SetCurrentTimeInternal.
    fn SetCurrentTimeInternal(&mut self, id: u64, new_current_time: f64) {
        let start_time = {
            let Some(animation) = self.animations.get(&id) else { return };
            if animation.hold_time.is_some()
                || animation.start_time.is_none()
                || self.TimelineTime(animation).is_none()
                || animation.playback_rate == 0.0
            {
                None
            } else {
                Some(self.CalculateStartTime(animation, new_current_time))
            }
        };
        let active = self
            .animations
            .get(&id)
            .is_some_and(|animation| self.TimelineTime(animation).is_some());
        let Some(animation) = self.animations.get_mut(&id) else { return };
        match start_time {
            None => animation.hold_time = Some(new_current_time),
            Some(start) => animation.start_time = start,
        }
        if !active {
            animation.start_time = None;
        }
        animation.previous_current_time = None;
    }

    /// Animation::setCurrentTime (animation.cc:567-615).
    pub fn SetCurrentTime(
        &mut self,
        id: u64,
        current_time: Option<f64>,
    ) -> Result<(), ScriptAnimationError> {
        let Some(new_current_time) = current_time else {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            if self.CurrentTimeInternal(owner).is_some() {
                return Err(ScriptAnimationError::TypeError(
                    "currentTime may not be changed from resolved to unresolved",
                ));
            }
            return Ok(());
        };
        self.SetCurrentTimeInternal(id, new_current_time);
        let animation = self.Get(id)?;
        if animation.pending_pause {
            animation.hold_time = Some(new_current_time);
            Self::ApplyPendingPlaybackRate(animation);
            animation.start_time = None;
            animation.pending_pause = false;
            self.ResolveReadyIfCreated(id);
        }
        self.UpdateFinishedState(id, UpdateType::Discontinuous, NotificationType::Async);
        self.Sample();
        Ok(())
    }

    /// ResolvePromiseMaybeAsync(ready_promise_) when it exists.
    fn ResolveReadyIfCreated(&mut self, id: u64) {
        if self.PromiseCreated(id, AnimationPromiseKind::Ready) {
            self.ResolvePromise(id, AnimationPromiseKind::Ready);
        }
    }

    /// Animation::setStartTime (animation.cc:1339-1433).
    pub fn SetStartTime(
        &mut self,
        id: u64,
        new_start_time: Option<f64>,
    ) -> Result<(), ScriptAnimationError> {
        let (timeline_time, previous_current_time) = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            (self.TimelineTime(owner), self.CurrentTimeInternal(owner))
        };
        let animation = self.Get(id)?;
        if timeline_time.is_none() && new_start_time.is_some() {
            animation.hold_time = None;
        }
        Self::ApplyPendingPlaybackRate(animation);
        let mut new_start_time = new_start_time;
        if let (Some(timeline_time), Some(start)) = (timeline_time, new_start_time) {
            if IsWithinAnimationTimeEpsilon(timeline_time / 1000.0, start / 1000.0) {
                new_start_time = Some(timeline_time);
            }
        }
        animation.start_time = new_start_time;
        if animation.start_time.is_some() {
            if animation.playback_rate != 0.0 {
                animation.hold_time = None;
            }
        } else {
            animation.hold_time = previous_current_time;
        }
        if animation.pending_play || animation.pending_pause {
            animation.pending_pause = false;
            animation.pending_play = false;
            self.ResolveReadyIfPending(id);
        }
        self.UpdateFinishedState(id, UpdateType::Discontinuous, NotificationType::Async);
        self.Sample();
        Ok(())
    }

    /// Animation::setEffect (animation.cc:1435-1555): the old effect is
    /// detached (its sample cleared), a new effect leaves its previous
    /// animation.
    pub fn SetEffect(&mut self, id: u64, effect: Option<u64>) {
        let Some(old) = self.animations.get(&id).map(|animation| animation.effect) else {
            return;
        };
        if old == effect {
            return;
        }
        if let Some(effect) = effect {
            if let Some(previous) = self.effects.get(&effect).and_then(|owner| owner.animation) {
                if previous != id {
                    if let Some(animation) = self.animations.get_mut(&previous) {
                        animation.effect = None;
                    }
                    self.UpdateFinishedState(previous, UpdateType::Continuous, NotificationType::Async);
                }
            }
        }
        if let Some(old) = old.and_then(|old| self.effects.get_mut(&old)) {
            old.animation = None;
        }
        if let Some(new) = effect.and_then(|effect| self.effects.get_mut(&effect)) {
            new.animation = Some(id);
        }
        if let Some(animation) = self.animations.get_mut(&id) {
            animation.effect = effect;
        }
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
        self.Sample();
    }

    /// Animation::setTimeline for document timelines: the current time is
    /// preserved as a hold time when the new timeline is null.
    pub fn SetTimeline(&mut self, id: u64, timeline: Option<u64>) {
        let previous_current_time = match self.animations.get(&id) {
            Some(owner) if owner.timeline != timeline => self.CurrentTimeInternal(owner),
            _ => return,
        };
        let Some(animation) = self.animations.get_mut(&id) else { return };
        animation.timeline = timeline;
        if timeline.is_none() && animation.start_time.is_some() {
            animation.hold_time = previous_current_time;
            animation.start_time = None;
        }
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
        self.Sample();
    }

    // animation.cc:1597-1623 ResetPendingTasks.
    fn ResetPendingTasks(&mut self, id: u64) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        if !animation.pending_play && !animation.pending_pause {
            return;
        }
        animation.pending_play = false;
        animation.pending_pause = false;
        Self::ApplyPendingPlaybackRate(animation);
        self.RejectAndResetPromise(id, AnimationPromiseKind::Ready);
    }

    /// Animation::pause (animation.cc:1629-1717).
    pub fn Pause(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let (state, current_time, end) = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            (
                self.CalculateAnimationPlayState(owner),
                self.CurrentTimeInternal(owner),
                self.EffectEnd(owner),
            )
        };
        let animation = self.Get(id)?;
        if animation.pending_pause || state == ScriptPlayState::Paused {
            return Ok(());
        }
        let mut seek_time = None;
        if current_time.is_none() {
            if animation.playback_rate >= 0.0 {
                seek_time = Some(0.0);
            } else {
                if end.is_infinite() {
                    return Err(ScriptAnimationError::InvalidState(
                        "Cannot play reversed Animation with infinite target effect end.",
                    ));
                }
                seek_time = Some(end);
            }
        }
        if seek_time.is_some() {
            animation.hold_time = seek_time;
        }
        let reset_ready = if animation.pending_play {
            animation.pending_play = false;
            false
        } else {
            true
        };
        animation.pending_pause = true;
        if reset_ready {
            self.ResetPromise(id, AnimationPromiseKind::Ready);
        }
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
        self.Sample();
        Ok(())
    }

    /// Animation::play (animation.cc:1734-1937 PlayInternal with
    /// auto-rewind).
    pub fn Play(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        self.PlayInternal(id, true)
    }

    fn PlayInternal(&mut self, id: u64, auto_rewind: bool) -> Result<(), ScriptAnimationError> {
        let (current_time, effect_end) = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            (self.CurrentTimeInternal(owner), self.EffectEnd(owner))
        };
        let animation = self.Get(id)?;
        let aborted_pause = animation.pending_pause;
        let mut has_pending_ready_promise = false;
        let rate = Self::EffectivePlaybackRate(animation);
        if rate > 0.0
            && auto_rewind
            && (current_time.is_none_or(|time| time < 0.0 || time >= effect_end))
        {
            animation.hold_time = Some(0.0);
        } else if rate < 0.0
            && auto_rewind
            && (current_time.is_none_or(|time| time <= 0.0 || time > effect_end))
        {
            if effect_end.is_infinite() {
                return Err(ScriptAnimationError::InvalidState(
                    "Cannot play reversed Animation with infinite target effect end.",
                ));
            }
            animation.hold_time = Some(effect_end);
        } else if rate == 0.0 && current_time.is_none() {
            animation.hold_time = Some(0.0);
        }
        if animation.hold_time.is_some() {
            animation.start_time = None;
        }
        if animation.pending_play || animation.pending_pause {
            animation.pending_play = false;
            animation.pending_pause = false;
            has_pending_ready_promise = true;
        }
        if animation.hold_time.is_none()
            && !aborted_pause
            && animation.pending_playback_rate.is_none()
        {
            return Ok(());
        }
        animation.pending_play = true;
        animation.committed_finish_notification = false;
        if !has_pending_ready_promise {
            self.ResetPromise(id, AnimationPromiseKind::Ready);
        }
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
        self.Sample();
        Ok(())
    }

    /// Animation::reverse (animation.cc:1939-1981).
    pub fn Reverse(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let active = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            self.TimelineTime(owner).is_some()
        };
        if !active {
            return Err(ScriptAnimationError::InvalidState(
                "Cannot reverse an animation with no active timeline",
            ));
        }
        let animation = self.Get(id)?;
        let original = animation.pending_playback_rate;
        let mut rate = -Self::EffectivePlaybackRate(animation);
        if rate == 0.0 {
            rate = 0.0;
        }
        animation.pending_playback_rate = Some(rate);
        let result = self.PlayInternal(id, true);
        if result.is_err() {
            if let Some(animation) = self.animations.get_mut(&id) {
                animation.pending_playback_rate = original;
            }
        }
        result
    }

    /// Animation::finish (animation.cc:1983-2027).
    pub fn Finish(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let effect_end = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            self.EffectEnd(owner)
        };
        let animation = self.Get(id)?;
        let rate = Self::EffectivePlaybackRate(animation);
        if rate == 0.0 {
            return Err(ScriptAnimationError::InvalidState(
                "Cannot finish Animation with a playbackRate of 0.",
            ));
        }
        if rate > 0.0 && effect_end.is_infinite() {
            return Err(ScriptAnimationError::InvalidState(
                "Cannot finish Animation with an infinite target effect end.",
            ));
        }
        Self::ApplyPendingPlaybackRate(animation);
        let new_current_time = if animation.playback_rate < 0.0 { 0.0 } else { effect_end };
        self.SetCurrentTimeInternal(id, new_current_time);
        let start_time = {
            let owner = &self.animations[&id];
            if owner.start_time.is_none() && self.TimelineTime(owner).is_some() {
                self.CalculateStartTime(owner, new_current_time)
            } else {
                owner.start_time
            }
        };
        let animation = self.Get(id)?;
        animation.start_time = start_time;
        let mut resolve_ready = false;
        if animation.pending_pause && animation.start_time.is_some() {
            animation.hold_time = None;
            animation.pending_pause = false;
            resolve_ready = true;
        }
        if animation.pending_play && animation.start_time.is_some() {
            animation.pending_play = false;
            resolve_ready = true;
        }
        if resolve_ready {
            self.ResolveReadyIfCreated(id);
        }
        self.UpdateFinishedState(id, UpdateType::Discontinuous, NotificationType::Sync);
        self.Sample();
        Ok(())
    }

    /// Animation::cancel (animation.cc:3388-3434).
    pub fn Cancel(&mut self, id: u64) -> Result<(), ScriptAnimationError> {
        let (state, timeline_time) = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            (self.CalculateAnimationPlayState(owner), self.TimelineTime(owner))
        };
        if state != ScriptPlayState::Idle {
            self.ResetPendingTasks(id);
            if self.PromiseCreated(id, AnimationPromiseKind::Finished) {
                if self.PromiseState(id, AnimationPromiseKind::Finished)
                    == AnimationPromiseState::Pending
                {
                    self.RejectAndResetPromise(id, AnimationPromiseKind::Finished);
                } else {
                    self.ResetPromise(id, AnimationPromiseKind::Finished);
                }
            }
            self.Notify(ScriptAnimationNotification::QueueEvent {
                animation: id,
                kind: AnimationEventKind::Cancel,
                current_time: None,
                timeline_time,
            });
        } else {
            let animation = self.Get(id)?;
            animation.pending_playback_rate = None;
            animation.pending_pause = false;
            animation.pending_play = false;
        }
        let animation = self.Get(id)?;
        animation.hold_time = None;
        animation.start_time = None;
        self.Sample();
        Ok(())
    }

    /// Animation::updatePlaybackRate (animation.cc:2192-2267).
    pub fn UpdatePlaybackRate(&mut self, id: u64, playback_rate: f64) -> Result<(), ScriptAnimationError> {
        let (state, unconstrained_current_time, timeline_time) = {
            let owner = self.animations.get(&id).ok_or(ScriptAnimationError::UnknownObject)?;
            (
                self.CalculateAnimationPlayState(owner),
                self.CalculateCurrentTime(owner),
                self.TimelineTime(owner),
            )
        };
        let animation = self.Get(id)?;
        animation.pending_playback_rate = Some(playback_rate);
        if animation.pending_play || animation.pending_pause {
            return Ok(());
        }
        match state {
            ScriptPlayState::Idle | ScriptPlayState::Paused => {
                Self::ApplyPendingPlaybackRate(animation);
            }
            ScriptPlayState::Finished => {
                if playback_rate != 0.0 {
                    if let Some(timeline_time) = timeline_time {
                        animation.start_time = unconstrained_current_time
                            .map(|current| (timeline_time - current) / playback_rate);
                    }
                } else {
                    animation.start_time = timeline_time;
                }
                Self::ApplyPendingPlaybackRate(animation);
                self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
            }
            ScriptPlayState::Running | ScriptPlayState::Pending => {
                self.PlayInternal(id, false)?;
            }
        }
        self.Sample();
        Ok(())
    }

    /// Animation::setPlaybackRate (animation.cc:2385-2435) for a monotonic
    /// timeline: the current time is preserved.
    pub fn SetPlaybackRate(&mut self, id: u64, playback_rate: f64) -> Result<(), ScriptAnimationError> {
        let animation = self.Get(id)?;
        animation.pending_playback_rate = None;
        let previous_current_time = {
            let owner = &self.animations[&id];
            self.CurrentTimeInternal(owner)
        };
        self.Get(id)?.playback_rate = playback_rate;
        if let Some(previous) = previous_current_time {
            self.SetCurrentTime(id, Some(previous))?;
        }
        self.Sample();
        Ok(())
    }

    // animation.cc:3348-3356 EffectInvalidated.
    fn EffectInvalidated(&mut self, id: u64) {
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
    }

    // animation.cc:2029-2133 UpdateFinishedState.
    fn UpdateFinishedState(&mut self, id: u64, update_type: UpdateType, notification: NotificationType) {
        let did_seek = update_type == UpdateType::Discontinuous;
        let (unconstrained_current_time, effect_end) = {
            let Some(owner) = self.animations.get(&id) else { return };
            (
                if did_seek {
                    self.CurrentTimeInternal(owner)
                } else {
                    self.CalculateCurrentTime(owner)
                },
                self.EffectEnd(owner),
            )
        };
        {
            let Some(animation) = self.animations.get(&id) else { return };
            if let (Some(unconstrained), true, false, false) = (
                unconstrained_current_time,
                animation.start_time.is_some(),
                animation.pending_play,
                animation.pending_pause,
            ) {
                let rate = Self::EffectivePlaybackRate(animation);
                let previous = animation.previous_current_time;
                let hold_start = animation.hold_time;
                let start_for_seek = if did_seek && rate != 0.0 {
                    hold_start.map(|hold| self.CalculateStartTime(animation, hold))
                } else {
                    None
                };
                let animation = self.animations.get_mut(&id).expect("animation");
                if rate > 0.0 && GreaterThanOrEqualWithinTimeTolerance(unconstrained, effect_end) {
                    animation.hold_time = Some(if did_seek {
                        unconstrained
                    } else if previous.is_some_and(|previous| previous > effect_end) {
                        previous.unwrap()
                    } else {
                        effect_end
                    });
                } else if rate < 0.0 && unconstrained <= 0.0 {
                    let mut hold = if did_seek {
                        unconstrained
                    } else if LessThanOrEqualTo(previous, 0.0) {
                        previous.unwrap()
                    } else {
                        0.0
                    };
                    if IsWithinAnimationTimeEpsilon(hold / 1000.0, -0.0) {
                        hold = 0.0;
                    }
                    animation.hold_time = Some(hold);
                } else if rate != 0.0 {
                    if let Some(start) = start_for_seek {
                        animation.start_time = start;
                    }
                    animation.hold_time = None;
                }
            }
        }
        let current = {
            let owner = &self.animations[&id];
            self.CurrentTimeInternal(owner)
        };
        let state = {
            let owner = &self.animations[&id];
            self.CalculateAnimationPlayState(owner)
        };
        let animation = self.animations.get_mut(&id).expect("animation");
        animation.previous_current_time = current;
        if state == ScriptPlayState::Finished {
            if !animation.committed_finish_notification {
                match notification {
                    NotificationType::Sync => self.CommitFinishNotification(id),
                    NotificationType::Async => self.ScheduleAsyncFinish(id),
                }
            }
        } else {
            animation.pending_finish_notification = false;
            animation.committed_finish_notification = false;
            if self.PromiseCreated(id, AnimationPromiseKind::Finished)
                && self.PromiseState(id, AnimationPromiseKind::Finished)
                    == AnimationPromiseState::Resolved
            {
                self.ResetPromise(id, AnimationPromiseKind::Finished);
            }
        }
    }

    // animation.cc:2135-2149 ScheduleAsyncFinish.
    fn ScheduleAsyncFinish(&mut self, id: u64) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        animation.pending_finish_notification = true;
        if !animation.has_queued_microtask {
            animation.has_queued_microtask = true;
            self.Notify(ScriptAnimationNotification::ScheduleAsyncFinish { animation: id });
        }
    }

    /// Animation::AsyncFinishMicrotask (animation.cc:2151-2166): the
    /// microtask [`ScriptAnimationNotification::ScheduleAsyncFinish`]
    /// enqueued.
    pub fn AsyncFinishMicrotask(&mut self, id: u64) {
        let Some(animation) = self.animations.get(&id) else { return };
        if animation.pending_finish_notification {
            // A pending play or pause must resolve before the finished
            // promise.
            if (animation.pending_play || animation.pending_pause) && animation.timeline.is_some() {
                let time = self.TimelineTime(animation).unwrap_or(0.0);
                self.NotifyReady(id, time);
            }
            self.CommitFinishNotification(id);
        }
        if let Some(animation) = self.animations.get_mut(&id) {
            animation.has_queued_microtask = false;
        }
        self.Sample();
    }

    // animation.cc:2168-2190 CommitFinishNotification.
    fn CommitFinishNotification(&mut self, id: u64) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        if animation.committed_finish_notification {
            return;
        }
        animation.pending_finish_notification = false;
        let (state, current_time, timeline_time) = {
            let owner = &self.animations[&id];
            (
                self.CalculateAnimationPlayState(owner),
                self.CurrentTimeInternal(owner),
                self.TimelineTime(owner),
            )
        };
        if state != ScriptPlayState::Finished {
            return;
        }
        if self.PromiseCreated(id, AnimationPromiseKind::Finished)
            && self.PromiseState(id, AnimationPromiseKind::Finished) == AnimationPromiseState::Pending
        {
            self.ResolvePromise(id, AnimationPromiseKind::Finished);
        }
        // QueueFinishedEvent (animation.cc:3331-3340).
        self.Notify(ScriptAnimationNotification::QueueEvent {
            animation: id,
            kind: AnimationEventKind::Finish,
            current_time,
            timeline_time,
        });
        if let Some(animation) = self.animations.get_mut(&id) {
            animation.committed_finish_notification = true;
        }
    }

    // animation.cc:1063-1084 NotifyReady.
    fn NotifyReady(&mut self, id: u64, ready_time: f64) {
        let Some(animation) = self.animations.get(&id) else { return };
        if animation.pending_play {
            self.CommitPendingPlay(id, ready_time);
        } else if animation.pending_pause {
            self.CommitPendingPause(id, ready_time);
        }
    }

    // animation.cc:1086-1145 CommitPendingPlay.
    fn CommitPendingPlay(&mut self, id: u64, ready_time: f64) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        animation.pending_play = false;
        if let Some(hold) = animation.hold_time {
            Self::ApplyPendingPlaybackRate(animation);
            if animation.playback_rate == 0.0 {
                animation.start_time = Some(ready_time);
            } else {
                animation.start_time = Some(ready_time - hold / animation.playback_rate);
                animation.hold_time = None;
            }
        } else if let (Some(start), Some(_)) = (animation.start_time, animation.pending_playback_rate) {
            let current_time_to_match = (ready_time - start) * animation.playback_rate;
            Self::ApplyPendingPlaybackRate(animation);
            if animation.playback_rate == 0.0 {
                animation.hold_time = Some(current_time_to_match);
                animation.start_time = Some(ready_time);
            } else {
                animation.start_time = Some(ready_time - current_time_to_match / animation.playback_rate);
            }
        }
        self.ResolveReadyIfPending(id);
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
    }

    // animation.cc:1147-1175 CommitPendingPause.
    fn CommitPendingPause(&mut self, id: u64, ready_time: f64) {
        let Some(animation) = self.animations.get_mut(&id) else { return };
        animation.pending_pause = false;
        if let (Some(start), None) = (animation.start_time, animation.hold_time) {
            animation.hold_time = Some((ready_time - start) * animation.playback_rate);
        }
        Self::ApplyPendingPlaybackRate(animation);
        animation.start_time = None;
        self.ResolveReadyIfPending(id);
        self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
    }

    // ---------------------------------------------------------- frames

    /// DocumentAnimations::UpdateAnimationTimingForAnimationFrame: every
    /// non-idle animation runs the finished-state procedure
    /// (Animation::Update with kTimingUpdateForAnimationFrame), then every
    /// effect samples at its new time.
    pub(crate) fn UpdateAnimationTimingForAnimationFrame(&mut self) {
        let ids = self.animations.keys().copied().collect::<Vec<_>>();
        for id in ids {
            let idle = self.CalculateAnimationPlayState(&self.animations[&id]) == ScriptPlayState::Idle;
            if !idle {
                self.UpdateFinishedState(id, UpdateType::Continuous, NotificationType::Async);
            }
        }
        self.Sample();
    }

    /// PendingAnimations::Update (pending_animations.cc:62-200) after
    /// paint: every pending play / pause task of an animation with an
    /// active timeline commits at the timeline's current time (script
    /// effects run on the document sequence, so none waits for a
    /// compositor start time).
    pub(crate) fn UpdatePendingAnimations(&mut self) {
        let ids = self
            .animations
            .iter()
            .filter(|(_, animation)| animation.pending_play || animation.pending_pause)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            let Some(time) = self.TimelineTime(&self.animations[&id]) else {
                continue;
            };
            self.NotifyReady(id, time);
        }
        self.Sample();
    }

    /// Whether the next frame must service an animation
    /// (DocumentTimeline::ScheduleNextService): a pending task, or a
    /// running animation of an active timeline.
    pub fn NeedsAnimationFrame(&self) -> bool {
        self.animations.values().any(|animation| {
            animation.pending_play
                || animation.pending_pause
                || animation.has_queued_microtask
                || (self.CalculateAnimationPlayState(animation) == ScriptPlayState::Running
                    && self.TimelineTime(animation).is_some())
        })
    }

    /// Whether notifications wait for the script objects.
    pub fn HasNotifications(&self) -> bool {
        !self.notifications.is_empty()
    }

    /// Take the queued notifications.
    pub fn TakeNotifications(&mut self) -> Vec<ScriptAnimationNotification> {
        std::mem::take(&mut self.notifications)
    }

    pub(crate) fn TakeSamples(&mut self) -> Vec<AnimationStyleSample> {
        std::mem::take(&mut self.samples)
    }

    /// The (node, declarations) the animation last applied, for
    /// commitStyles.
    pub fn AppliedStyle(&self, animation: u64) -> Option<&(u64, Vec<CSSDeclaration>)> {
        self.animations.get(&animation)?.last_sample.as_ref()
    }

    /// Sample every animation's effect at its current time (KeyframeEffect
    /// UpdateInheritedTime -> the target's animation style), queueing the
    /// changed samples for the Animation cascade bucket.
    fn Sample(&mut self) {
        let ids = self.animations.keys().copied().collect::<Vec<_>>();
        for id in ids {
            let owner = &self.animations[&id];
            let idle = self.CalculateAnimationPlayState(owner) == ScriptPlayState::Idle;
            let effect = owner.effect.and_then(|effect| self.effects.get(&effect));
            let next = match effect {
                Some(effect) if !idle => effect.target.map(|target| {
                    let calculated = effect.timing.CalculateTimings(
                        self.CurrentTimeInternal(owner),
                        idle,
                        Some(owner.playback_rate),
                    );
                    let declarations = calculated
                        .progress
                        .map(|progress| effect.Sample(progress))
                        .unwrap_or_default();
                    (target, declarations)
                }),
                _ => None,
            };
            let next = next.filter(|(_, declarations)| !declarations.is_empty());
            let previous = owner.last_sample.clone();
            if previous == next {
                continue;
            }
            let effect_id = SCRIPT_SAMPLE_BASE + id;
            if let Some((node, _)) = &previous {
                if next.as_ref().is_none_or(|(target, _)| target != node) {
                    self.samples.push(AnimationStyleSample {
                        node_id: *node,
                        effect_id,
                        cascade_origin: AnimationCascadeOrigin::Animation,
                        declarations: Vec::new(),
                    });
                }
            }
            if let Some((node, declarations)) = &next {
                self.samples.push(AnimationStyleSample {
                    node_id: *node,
                    effect_id,
                    cascade_origin: AnimationCascadeOrigin::Animation,
                    declarations: declarations.clone(),
                });
            }
            self.animations.get_mut(&id).expect("animation").last_sample = next;
        }
    }
}
