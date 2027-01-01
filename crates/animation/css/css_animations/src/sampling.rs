//! CSS timing and keyframe sampling against the live effect records.
use crate::engine::RetainedCSSAnimation;
use animation_data::{
    interpolation::{ApplyEasing, CalculatePhase, InterpolateValue, Phase},
    *,
};
use cssom::CSSDeclaration;
use std::collections::BTreeSet;
fn SameTimingNumber(left: f64, right: f64) -> bool {
    left == right || (left.is_nan() && right.is_nan())
}

fn SameTimingFunction(left: &CSSTimingFunction, right: &CSSTimingFunction) -> bool {
    match (left, right) {
        (CSSTimingFunction::Linear, CSSTimingFunction::Linear) => true,
        (CSSTimingFunction::CubicBezier(left), CSSTimingFunction::CubicBezier(right)) => left
            .iter()
            .zip(right)
            .all(|(left, right)| SameTimingNumber(*left, *right)),
        (
            CSSTimingFunction::Steps {
                count: left_count,
                jump_at_start: left_jump,
            },
            CSSTimingFunction::Steps {
                count: right_count,
                jump_at_start: right_jump,
            },
        ) => left_count == right_count && left_jump == right_jump,
        _ => false,
    }
}

pub(crate) fn SameAnimationTiming(left: &CSSAnimationTiming, right: &CSSAnimationTiming) -> bool {
    SameTimingNumber(left.delay, right.delay)
        && SameTimingNumber(left.duration, right.duration)
        && SameTimingNumber(left.iterations, right.iterations)
        && left.direction == right.direction
        && left.fill == right.fill
        && left.play_state == right.play_state
        && SameTimingFunction(&left.easing, &right.easing)
}

pub(crate) fn AnimationTimingDifferenceMask(
    left: &CSSAnimationTiming,
    right: &CSSAnimationTiming,
) -> u32 {
    u32::from(!SameTimingNumber(left.delay, right.delay))
        | (u32::from(!SameTimingNumber(left.duration, right.duration)) << 1)
        | (u32::from(!SameTimingNumber(left.iterations, right.iterations)) << 2)
        | (u32::from(left.direction != right.direction) << 3)
        | (u32::from(left.fill != right.fill) << 4)
        | (u32::from(left.play_state != right.play_state) << 5)
        | (u32::from(!SameTimingFunction(&left.easing, &right.easing)) << 6)
}

pub(crate) struct CSSSample {
    pub(crate) declarations: Vec<CSSDeclaration>,
    pub(crate) active: bool,
}

/// The CSS animation's active duration (Timing::CalculateNormalizedTiming:
/// iteration duration times iteration count).
pub(crate) fn ActiveDuration(timing: &CSSAnimationTiming) -> f64 {
    let duration = timing.duration.max(0.0);
    if duration == 0.0 {
        0.0
    } else {
        duration * timing.iterations.max(0.0)
    }
}

/// Animation::TimeToEffectChange (animation.cc:3362-3385) over
/// KeyframeEffect::CalculateTimeToEffectChange (keyframe_effect.cc:811-870)
/// for a forwards-playing CSS animation in `phase` at `local_time`
/// (seconds). `None` while the start time is unresolved or the animation
/// is held (pending or paused), or when no later change exists. An
/// animation sampled on the main thread needs every frame while active.
/// Rechrom queues every animation event (no Document::HasListenerType), so
/// iteration events are always required (RequiresIterationEvents).
pub(crate) fn TimeToEffectChange(
    effect: &RetainedCSSAnimation,
    phase: Phase,
    local_time: f64,
    runs_on_compositor: bool,
) -> Option<f64> {
    let timing = &effect.definition.timing;
    if !effect.HasDocumentTimeline()
        || effect.start_time.is_none()
        || effect.IsPaused()
        || effect.object.cancelled
    {
        return None;
    }
    let start_delay = timing.delay;
    let after_time = start_delay + ActiveDuration(timing);
    match phase {
        Phase::None => None,
        Phase::Before => Some((start_delay - local_time).max(0.0)),
        Phase::Active if !runs_on_compositor => Some(0.0),
        Phase::Active => {
            let time_to_end = after_time - local_time;
            let duration = timing.duration.max(0.0);
            let time_to_next_iteration = if duration > 0.0 {
                duration - (local_time - start_delay).max(0.0).rem_euclid(duration)
            } else {
                f64::INFINITY
            };
            Some(time_to_end.min(time_to_next_iteration).max(0.0))
        }
        // No end delay for CSS animations: the after phase needs no tick.
        Phase::After => None,
    }
}

/// TimingCalculations::CalculatePhase and CalculateCurrentIteration
/// (timing_calculations.h) at `local_time` (seconds): the iteration is
/// null before the active interval without a backwards fill and after it
/// without a forwards fill.
pub(crate) fn AnimationPhaseAndIteration(
    timing: &CSSAnimationTiming,
    local_time: f64,
    end_aligned: bool,
) -> (Phase, Option<f64>) {
    let active_duration = ActiveDuration(timing);
    let at_end = local_time == (timing.delay + active_duration).max(0.0);
    let phase = if end_aligned && at_end {
        Phase::Active
    } else {
        CalculatePhase(local_time, timing.delay, active_duration)
    };
    let duration = timing.duration.max(0.0);
    let iteration = match phase {
        Phase::Before => {
            matches!(timing.fill, CSSFillMode::Backwards | CSSFillMode::Both).then_some(0.0)
        }
        Phase::Active if at_end => Some((timing.iterations.ceil() - 1.0).max(0.0)),
        Phase::Active => Some(if duration == 0.0 {
            0.0
        } else {
            ((local_time - timing.delay) / duration).floor().max(0.0)
        }),
        Phase::After => {
            matches!(timing.fill, CSSFillMode::Forwards | CSSFillMode::Both).then(|| {
                if timing.iterations.is_infinite() {
                    0.0
                } else {
                    (timing.iterations.ceil().max(1.0) - 1.0).max(0.0)
                }
            })
        }
        Phase::None => None,
    };
    (phase, iteration)
}

/// CSSAnimations::AnimationEventDelegate::OnEventCondition
/// (css_animations.cc:3524-3597) with IntervalStart / IntervalEnd /
/// IterationElapsedTime (css_animations.cc:730-762). Rechrom has no
/// Document::HasListenerType: every event is queued. The animationcancel
/// elapsed time is the active time at the cancel (AnimationEffect::
/// GetCancelTime).
pub(crate) fn OnAnimationEventCondition(
    effect: &mut RetainedCSSAnimation,
    current_phase: Phase,
    current_iteration: Option<f64>,
    local_time: f64,
    events: &mut Vec<CSSAnimationEvent>,
) {
    let timing = effect.Timing();
    let active_duration = ActiveDuration(timing);
    let previous_phase = effect.previous_phase;
    let node_id = effect.definition.key.node_id;
    let name = &effect.definition.name;
    let mut dispatch = |event_type: &'static str, elapsed_time: f64| {
        browser_tracing::instant(
            "animation",
            "Animation.CSSAnimationEventQueued",
            &[
                ("node_id", node_id as f64),
                ("end", (event_type == "animationend") as u8 as f64),
                ("start", (event_type == "animationstart") as u8 as f64),
                ("local_time", local_time),
                ("elapsed_time", elapsed_time),
            ],
        );
        events.push(CSSAnimationEvent {
            node_id,
            event_type,
            detail: CSSAnimationEventDetail::Animation {
                animation_name: name.clone(),
                elapsed_time,
            },
        });
    };
    let interval_start = {
        let start_delay = if timing.delay != 0.0 {
            -timing.delay
        } else {
            0.0
        };
        start_delay.min(active_duration).max(0.0)
    };
    let interval_end = {
        let target_effect_end = (timing.delay + active_duration).max(0.0);
        (target_effect_end - timing.delay)
            .min(active_duration)
            .max(0.0)
    };
    let phase_change = previous_phase != current_phase;
    let was_idle_or_before = matches!(previous_phase, Phase::None | Phase::Before);
    let is_active_or_after = matches!(current_phase, Phase::Active | Phase::After);
    let is_active_or_before = matches!(current_phase, Phase::Active | Phase::Before);
    let was_after = previous_phase == Phase::After;
    if phase_change
        && ((was_idle_or_before && is_active_or_after) || (was_after && is_active_or_before))
    {
        dispatch(
            "animationstart",
            if was_after {
                interval_end
            } else {
                interval_start
            },
        );
    }
    let was_active_or_after = matches!(previous_phase, Phase::Active | Phase::After);
    let is_after = current_phase == Phase::After;
    let is_before = current_phase == Phase::Before;
    if phase_change && (is_after || (was_active_or_after && is_before)) {
        dispatch(
            "animationend",
            if is_after {
                interval_end
            } else {
                interval_start
            },
        );
    }
    if phase_change && current_phase == Phase::None && previous_phase != Phase::After {
        let cancel_time = (local_time - timing.delay).clamp(0.0, active_duration.max(0.0));
        dispatch("animationcancel", cancel_time);
    }
    if !phase_change
        && current_phase == Phase::Active
        && effect.previous_iteration != current_iteration
    {
        if let (Some(previous), Some(current)) = (effect.previous_iteration, current_iteration) {
            // IterationElapsedTime: the boundary between the two iterations.
            let boundary = if previous > current {
                current + 1.0
            } else {
                current
            };
            dispatch("animationiteration", timing.duration.max(0.0) * boundary);
        }
    }
    effect.previous_iteration = current_iteration;
    effect.previous_phase = current_phase;
}

fn DirectedProgress(progress: f64, iteration: u64, direction: CSSPlaybackDirection) -> f64 {
    let reverse = match direction {
        CSSPlaybackDirection::Normal => false,
        CSSPlaybackDirection::Reverse => true,
        CSSPlaybackDirection::Alternate => iteration % 2 == 1,
        CSSPlaybackDirection::AlternateReverse => iteration % 2 == 0,
    };
    if reverse {
        1.0 - progress
    } else {
        progress
    }
}

pub(crate) fn SampleCSSAnimation(
    effect: &RetainedCSSAnimation,
    local_time: f64,
    unsupported: &mut Vec<UnsupportedInterpolation>,
) -> CSSSample {
    let timing = effect.Timing();
    let duration = timing.duration.max(0.0);
    let active_duration = if duration == 0.0 {
        0.0
    } else {
        duration * timing.iterations.max(0.0)
    };
    let active_time = local_time - timing.delay;
    let (progress, active) = if active_time < 0.0 {
        if matches!(timing.fill, CSSFillMode::Backwards | CSSFillMode::Both) {
            (Some(DirectedProgress(0.0, 0, timing.direction)), true)
        } else {
            (None, true)
        }
    } else if active_time < active_duration || active_duration.is_infinite() {
        if duration == 0.0 {
            (Some(DirectedProgress(1.0, 0, timing.direction)), false)
        } else {
            let overall = active_time / duration;
            let iteration = overall.floor().max(0.0) as u64;
            (
                Some(DirectedProgress(
                    overall.fract(),
                    iteration,
                    timing.direction,
                )),
                true,
            )
        }
    } else if matches!(timing.fill, CSSFillMode::Forwards | CSSFillMode::Both)
        || (effect.EndAligned() && local_time == (timing.delay + active_duration).max(0.0))
    {
        let final_iteration = timing.iterations.ceil().max(1.0) as u64 - 1;
        (
            Some(DirectedProgress(
                if timing.iterations.fract() > 0.0 {
                    timing.iterations.fract()
                } else {
                    1.0
                },
                final_iteration,
                timing.direction,
            )),
            false,
        )
    } else {
        (None, false)
    };
    let Some(progress) = progress else {
        return CSSSample {
            declarations: Vec::new(),
            active,
        };
    };
    CSSSample {
        declarations: SampleKeyframes(effect, progress, unsupported),
        active,
    }
}

fn SampleKeyframes(
    effect: &RetainedCSSAnimation,
    progress: f64,
    unsupported: &mut Vec<UnsupportedInterpolation>,
) -> Vec<CSSDeclaration> {
    let mut properties = BTreeSet::new();
    for frame in &effect.definition.keyframes {
        properties.extend(
            frame
                .declarations
                .iter()
                .map(|value| value.property.clone()),
        );
    }
    let mut result = Vec::new();
    for property in properties {
        let values = effect
            .definition
            .keyframes
            .iter()
            .filter_map(|frame| {
                frame
                    .declarations
                    .iter()
                    .rev()
                    .find(|value| value.property == property && !value.important)
                    .map(|value| (frame.offset, value.value.as_str()))
            })
            .collect::<Vec<_>>();
        if values.first().is_none_or(|value| value.0 > 0.0)
            || values.last().is_none_or(|value| value.0 < 1.0)
        {
            unsupported.push(UnsupportedInterpolation {
                node_id: effect.definition.key.node_id,
                effect_id: effect.effect_id,
                property,
            });
            continue;
        }
        let upper = values
            .iter()
            .position(|value| value.0 > progress)
            .unwrap_or(values.len() - 1);
        let lower = upper.saturating_sub(1);
        let (start_offset, start) = values[lower];
        let (end_offset, end) = values[upper];
        let interval = if end_offset == start_offset {
            1.0
        } else {
            (progress - start_offset) / (end_offset - start_offset)
        };
        // cpp: interpolation_effect.cc:9-44 GetActiveInterpolations. The CSS
        // animation timing function belongs to each keyframe interval.
        let interval = ApplyEasing(&effect.Timing().easing, interval);
        // A pair the interpolation types cannot merge (different keywords,
        // functions or unresolved var() references) is not dropped: Blink's
        // InvalidatableInterpolation falls back to a FlipPrimitiveInterpolation
        // (core/animation/invalidatable_interpolation.cc MaybeConvertPairwise
        // returning null; primitive_interpolation.h FlipPrimitiveInterpolation::
        // InterpolateValue: `fraction < 0.5 ? start : end`), as
        // CSSDefaultInterpolationType does for every non-interpolable value.
        let value = InterpolateValue(&property, start, end, interval)
            .unwrap_or_else(|| (if interval < 0.5 { start } else { end }).to_owned());
        result.push(CSSDeclaration {
            property,
            value,
            important: false,
        });
    }
    result
}
