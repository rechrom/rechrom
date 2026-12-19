// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/longhands/longhands_custom.cc
// (AnimationComposition 372-385, AnimationDelay 407-412, AnimationDirection
// 434-439, AnimationDuration 455-461, AnimationFillMode 481-486,
// AnimationIterationCount 502-508, AnimationName 527-533, AnimationPlayState
// 551-556, AnimationRangeStart 572-578, AnimationRangeEnd 594-600,
// AnimationTimeline 616-622, AnimationTimingFunction 638-644, TransitionDelay
// 10568-10573, TransitionDuration 10597-10602, TransitionProperty
// 10626-10631, TransitionBehavior 10646-10651, TransitionTimingFunction
// 10667-10673 CSSValueFromComputedStyleInternal); core/css/properties/
// computed_style_utils.cc (CreateAnimationValueList 2548-2558,
// ValueForAnimation* 2563-2753, ValueForAnimationTimingFunction 2772-2837,
// ValueForAnimationTimeline 2839-2886, ValueForAnimationName 2985-3011,
// CreateTransitionPropertyValue 3420-3434, CreateTransitionBehaviorValue
// 3436-3446, ValueForTransitionProperty 3448-3460, ValueForTransitionBehavior
// 3462-3473).
//! The computed values of the animation-* and transition-* list longhands,
//! read from the element's CSSAnimationData / CSSTransitionData owners.
use crate::{
    computed_style_utils as utils,
    css_value_from_computed_style::ComputedStyleValueError,
    css_values::{self as values, Value},
};
use foundation::{AtomicString, Length};
use layout_style::style::{
    computed_style::ComputedStyle,
    computed_style_constants::EAnimPlayState,
    css_timing_data::{
        CSSAnimationData, CSSTimingData, CSSTransitionData, CompositeOperation, EaseType,
        FillMode, PlaybackDirection, StepPosition, StyleTimeline, TimelineNamedRange,
        TimelineOffset, TimingDelay, TimingFunction, TransitionBehavior, TransitionProperty,
    },
};
use std::rc::Rc;
use style_model::{css_primitive_value::UnitType, properties::css_property::CSSValuePhase};
use style_parser::css_value::CSSValuePayload;
use style_values::{CSSPropertyID as P, CSSValueID as V};

fn Ident(id: V) -> Rc<Value> {
    values::identifier(id)
}

// computed_style_utils.cc:2548-2558 CreateAnimationValueList.
fn CommaList<T>(items: &[T], item: impl Fn(&T) -> Rc<Value>) -> Rc<Value> {
    values::list(items.iter().map(item).collect(), values::ListSeparator::Comma)
}

/// The animation-* / transition-* longhands; `None` for any other property.
pub(crate) fn AnimationValue(
    property: P,
    style: &ComputedStyle,
    phase: CSSValuePhase,
) -> Option<Result<Rc<Value>, ComputedStyleValueError>> {
    let animations: Option<&CSSAnimationData> = unsafe { style.Animations().Get().as_ref() };
    let transitions: Option<&CSSTransitionData> = unsafe { style.Transitions().Get().as_ref() };
    let animation_timing: Option<&CSSTimingData> = animations.map(|data| &**data);
    let transition_timing: Option<&CSSTimingData> = transitions.map(|data| &**data);
    Some(Ok(match property {
        P::kAnimationComposition => match animations {
            // AnimationComposition::InitialValue: a one-item `replace` list.
            None => values::list(vec![Ident(V::kReplace)], values::ListSeparator::Comma),
            Some(data) => CommaList(data.CompositionList(), |composition| {
                Ident(match composition {
                    CompositeOperation::kCompositeReplace => V::kReplace,
                    CompositeOperation::kCompositeAdd => V::kAdd,
                    CompositeOperation::kCompositeAccumulate => V::kAccumulate,
                })
            }),
        },
        P::kAnimationDelay => ValueForAnimationDelayList(animation_timing),
        P::kTransitionDelay => ValueForAnimationDelayList(transition_timing),
        P::kAnimationDirection => match animations {
            Some(data) => CommaList(data.DirectionList(), |&direction| {
                ValueForAnimationDirection(direction)
            }),
            None => CommaList(&[CSSAnimationData::InitialDirection()], |&direction| {
                ValueForAnimationDirection(direction)
            }),
        },
        // computed_style_utils.cc:2616-2632: for backwards compatibility the
        // resolved value of an `auto` duration is 0s while animation-timeline
        // is the single initial `auto`.
        P::kAnimationDuration => {
            let resolve_auto_to_zero = phase == CSSValuePhase::kResolvedValue
                && animations.is_none_or(HasSingleInitialTimeline);
            match animations {
                Some(data) => CommaList(data.DurationList(), |&duration| {
                    ValueForAnimationDuration(duration, resolve_auto_to_zero)
                }),
                None => ValueForAnimationDuration(CSSAnimationData::InitialDuration(), resolve_auto_to_zero)
                    .pipe_list(),
            }
        }
        // computed_style_utils.cc:2634-2642.
        P::kTransitionDuration => match transitions {
            Some(data) => CommaList(data.DurationList(), |&duration| {
                ValueForAnimationDuration(duration, false)
            }),
            None => ValueForAnimationDuration(CSSTransitionData::InitialDuration(), false).pipe_list(),
        },
        P::kAnimationFillMode => match animations {
            Some(data) => CommaList(data.FillModeList(), |&mode| ValueForAnimationFillMode(mode)),
            None => ValueForAnimationFillMode(CSSAnimationData::InitialFillMode()).pipe_list(),
        },
        P::kAnimationIterationCount => match animations {
            Some(data) => CommaList(data.IterationCountList(), |&count| {
                ValueForAnimationIterationCount(count)
            }),
            None => ValueForAnimationIterationCount(CSSAnimationData::InitialIterationCount())
                .pipe_list(),
        },
        P::kAnimationName => ValueForAnimationNameList(animations),
        P::kAnimationPlayState => match animations {
            Some(data) => CommaList(data.PlayStateList(), |&state| ValueForAnimationPlayState(state)),
            None => ValueForAnimationPlayState(CSSAnimationData::InitialPlayState()).pipe_list(),
        },
        P::kAnimationRangeStart | P::kAnimationRangeEnd => {
            let start = property == P::kAnimationRangeStart;
            let default_offset = Length::Percent(if start { 0.0 } else { 100.0 });
            let initial = [if start {
                CSSAnimationData::InitialRangeStart()
            } else {
                CSSAnimationData::InitialRangeEnd()
            }];
            let list: &[Option<TimelineOffset>] = match animations {
                Some(data) if start => data.RangeStartList(),
                Some(data) => data.RangeEndList(),
                None => &initial,
            };
            CommaList(list, |offset| ValueForAnimationRange(offset.as_ref(), style, &default_offset))
        }
        P::kAnimationTimeline => {
            let initial = [CSSAnimationData::InitialTimeline()];
            let list: &[StyleTimeline] = match animations {
                Some(data) => data.TimelineList(),
                None => &initial,
            };
            let mut items = Vec::with_capacity(list.len());
            for timeline in list {
                match ValueForAnimationTimeline(timeline) {
                    Some(value) => items.push(value),
                    None => {
                        return Some(Err(ComputedStyleValueError::UnsupportedProperty(property)))
                    }
                }
            }
            values::list(items, values::ListSeparator::Comma)
        }
        P::kAnimationTimingFunction => ValueForAnimationTimingFunctionList(animation_timing),
        P::kTransitionTimingFunction => ValueForAnimationTimingFunctionList(transition_timing),
        // computed_style_utils.cc:3448-3460 ValueForTransitionProperty.
        P::kTransitionProperty => match transitions {
            Some(data) => CommaList(data.PropertyList(), CreateTransitionPropertyValue),
            None => Ident(V::kAll).pipe_list(),
        },
        // computed_style_utils.cc:3462-3473 ValueForTransitionBehavior.
        P::kTransitionBehavior => match transitions {
            Some(data) => CommaList(data.BehaviorList(), |&behavior| {
                Ident(match behavior {
                    TransitionBehavior::kNormal => V::kNormal,
                    TransitionBehavior::kAllowDiscrete => V::kAllowDiscrete,
                })
            }),
            None => Ident(V::kNormal).pipe_list(),
        },
        _ => return None,
    }))
}

/// A one-item comma-separated CSSValueList (CreateAnimationValueList over
/// the single initial value).
trait PipeList {
    fn pipe_list(self) -> Rc<Value>;
}
impl PipeList for Rc<Value> {
    fn pipe_list(self) -> Rc<Value> {
        values::list(vec![self], values::ListSeparator::Comma)
    }
}

// css_animation_data.h HasSingleInitialTimeline.
fn HasSingleInitialTimeline(data: &CSSAnimationData) -> bool {
    let timelines = data.TimelineList();
    timelines.len() == 1 && timelines[0] == CSSAnimationData::InitialTimeline()
}

// computed_style_utils.cc:2563-2576 ValueForAnimationDelay(List).
fn ValueForAnimationDelay(delay: &TimingDelay) -> Rc<Value> {
    values::numeric(delay.time_delay, UnitType::kSeconds)
}
fn ValueForAnimationDelayList(timing: Option<&CSSTimingData>) -> Rc<Value> {
    match timing {
        Some(timing) => CommaList(timing.DelayStartList(), ValueForAnimationDelay),
        None => ValueForAnimationDelay(&CSSTimingData::InitialDelayStart()).pipe_list(),
    }
}

// computed_style_utils.cc:2578-2592.
fn ValueForAnimationDirection(direction: PlaybackDirection) -> Rc<Value> {
    Ident(match direction {
        PlaybackDirection::NORMAL => V::kNormal,
        PlaybackDirection::ALTERNATE_NORMAL => V::kAlternate,
        PlaybackDirection::REVERSE => V::kReverse,
        PlaybackDirection::ALTERNATE_REVERSE => V::kAlternateReverse,
    })
}

// computed_style_utils.cc:2604-2614.
fn ValueForAnimationDuration(duration: Option<f64>, resolve_auto_to_zero: bool) -> Rc<Value> {
    let resolved = if duration.is_none() && resolve_auto_to_zero {
        Some(0.0)
    } else {
        duration
    };
    match resolved {
        None => Ident(V::kAuto),
        Some(seconds) => values::numeric(seconds, UnitType::kSeconds),
    }
}

// computed_style_utils.cc:2644-2658.
fn ValueForAnimationFillMode(fill_mode: FillMode) -> Rc<Value> {
    Ident(match fill_mode {
        FillMode::NONE => V::kNone,
        FillMode::FORWARDS => V::kForwards,
        FillMode::BACKWARDS => V::kBackwards,
        FillMode::BOTH => V::kBoth,
        // NOTREACHED in Chromium: style never stores AUTO.
        FillMode::AUTO => V::kAuto,
    })
}

// computed_style_utils.cc:2669-2676.
fn ValueForAnimationIterationCount(iteration_count: f64) -> Rc<Value> {
    if iteration_count == f64::INFINITY {
        return Ident(V::kInfinite);
    }
    values::numeric(iteration_count, UnitType::kNumber)
}

// computed_style_utils.cc:2687-2694.
fn ValueForAnimationPlayState(play_state: EAnimPlayState) -> Rc<Value> {
    Ident(match play_state {
        EAnimPlayState::kPlaying => V::kRunning,
        EAnimPlayState::kPaused => V::kPaused,
    })
}

// computed_style_utils.cc:2705-2721 ValueForAnimationRange.
fn ValueForAnimationRange(
    offset: Option<&TimelineOffset>,
    style: &ComputedStyle,
    default_offset: &Length,
) -> Rc<Value> {
    let Some(offset) = offset else {
        return Ident(V::kNormal);
    };
    let mut list = Vec::new();
    if offset.name != TimelineNamedRange::kNone {
        list.push(Ident(match offset.name {
            TimelineNamedRange::kCover => V::kCover,
            TimelineNamedRange::kContain => V::kContain,
            TimelineNamedRange::kEntry => V::kEntry,
            TimelineNamedRange::kEntryCrossing => V::kEntryCrossing,
            TimelineNamedRange::kExit => V::kExit,
            TimelineNamedRange::kExitCrossing => V::kExitCrossing,
            TimelineNamedRange::kScroll => V::kScroll,
            TimelineNamedRange::kNone => unreachable!(),
        }));
    }
    if offset.offset != *default_offset || list.is_empty() {
        list.push(utils::ZoomAdjustedPixelValueForLength(&offset.offset, style));
    }
    values::list(list, values::ListSeparator::Space)
}

// computed_style_utils.cc:2772-2828 ValueForAnimationTimingFunction.
fn ValueForAnimationTimingFunction(timing_function: &TimingFunction) -> Rc<Value> {
    match timing_function {
        TimingFunction::CubicBezierPreset(ease) => Ident(match ease {
            EaseType::EASE => V::kEase,
            EaseType::EASE_IN => V::kEaseIn,
            EaseType::EASE_OUT => V::kEaseOut,
            EaseType::EASE_IN_OUT => V::kEaseInOut,
        }),
        TimingFunction::CubicBezier(points) => Rc::new(Value::new(
            CSSValuePayload::kCubicBezierTimingFunctionClass(
                values::CSSCubicBezierTimingFunctionValue(*points),
            ),
        )),
        // Canonical form of a step timing function is steps(n, type) or
        // steps(n), even if parsed as step-start or step-end.
        TimingFunction::Steps {
            number_of_steps,
            step_position,
        } => Rc::new(Value::new(CSSValuePayload::kStepsTimingFunctionClass(
            values::CSSStepsTimingFunctionValue {
                steps: values::numeric(*number_of_steps as f64, UnitType::kNumber),
                position: match step_position {
                    StepPosition::START => V::kStart,
                    StepPosition::END => V::kEnd,
                    StepPosition::JUMP_BOTH => V::kJumpBoth,
                    StepPosition::JUMP_END => V::kJumpEnd,
                    StepPosition::JUMP_NONE => V::kJumpNone,
                    StepPosition::JUMP_START => V::kJumpStart,
                },
            },
        ))),
        // LinearTimingFunction::IsTrivial: no control points.
        TimingFunction::Linear(points) if points.is_empty() => Ident(V::kLinear),
        TimingFunction::Linear(points) => Rc::new(Value::new(
            CSSValuePayload::kLinearTimingFunctionClass(values::CSSLinearTimingFunctionValue(
                points
                    .iter()
                    .map(|point| values::LinearEasingPoint {
                        input: point.input,
                        output: point.output,
                    })
                    .collect(),
            )),
        )),
    }
}
fn ValueForAnimationTimingFunctionList(timing: Option<&CSSTimingData>) -> Rc<Value> {
    match timing {
        Some(timing) => CommaList(timing.TimingFunctionList(), |function| {
            ValueForAnimationTimingFunction(function)
        }),
        None => ValueForAnimationTimingFunction(&CSSAnimationData::InitialTimingFunction()).pipe_list(),
    }
}

// computed_style_utils.cc:2839-2876 ValueForAnimationTimeline. The scroll()
// and view() forms need CSSScrollValue / CSSViewValue, which this value
// vocabulary does not carry yet (`None`).
fn ValueForAnimationTimeline(timeline: &StyleTimeline) -> Option<Rc<Value>> {
    match timeline {
        StyleTimeline::Keyword(keyword) => Some(Ident(*keyword)),
        StyleTimeline::Name(name) => Some(ValueForAnimationName(name)),
        StyleTimeline::Scroll { .. } | StyleTimeline::View { .. } => None,
    }
}

// css_parsing_utils.cc IsValidIdentAnimationName: not a CSS-wide keyword,
// `none` or `default`.
fn IsValidIdentAnimationName(name: &AtomicString) -> bool {
    ![
        "none",
        "default",
        "initial",
        "inherit",
        "unset",
        "revert",
        "revert-layer",
    ]
    .iter()
    .any(|keyword| name.EqualsUtf8IgnoringAsciiCase(keyword))
}

// computed_style_utils.cc:2985-2994 ValueForAnimationName: a <string> when
// the name is not a valid <custom-ident>.
fn ValueForAnimationName(name: &AtomicString) -> Rc<Value> {
    if name.empty() {
        return Ident(V::kNone);
    }
    if IsValidIdentAnimationName(name) {
        return CustomIdent(name);
    }
    values::string(foundation::String::from(name.Utf8().as_str()))
}

// computed_style_utils.cc:2996-3011 ValueForAnimationNameList.
fn ValueForAnimationNameList(animations: Option<&CSSAnimationData>) -> Rc<Value> {
    let Some(data) = animations else {
        return Ident(V::kNone).pipe_list();
    };
    let items = data
        .NameList()
        .iter()
        .map(|scoped_name| match unsafe { scoped_name.Get().as_ref() } {
            Some(scoped_name) => ValueForAnimationName(scoped_name.GetName()),
            // CSSAnimationData::InitialNameString(): the empty name, `none`.
            None => Ident(V::kNone),
        })
        .collect();
    values::list(items, values::ListSeparator::Comma)
}

/// CSSCustomIdentValue(const AtomicString&).
pub(crate) fn CustomIdent(name: &AtomicString) -> Rc<Value> {
    Rc::new(Value::new(CSSValuePayload::kCustomIdentClass(
        values::CSSCustomIdentValue {
            name: name.clone(),
            property: P::kInvalid,
            tree_scope: foundation::WeakMember::default(),
        },
    )))
}

// computed_style_utils.cc:3420-3434 CreateTransitionPropertyValue: a known
// property serializes as its (unresolved) property name.
fn CreateTransitionPropertyValue(property: &TransitionProperty) -> Rc<Value> {
    match property {
        TransitionProperty::None => Ident(V::kNone),
        TransitionProperty::Unknown(name) => CustomIdent(name),
        TransitionProperty::Known(id) => Rc::new(Value::new(CSSValuePayload::kCustomIdentClass(
            values::CSSCustomIdentValue {
                name: AtomicString::default(),
                property: *id,
                tree_scope: foundation::WeakMember::default(),
            },
        ))),
    }
}
