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
// 3462-3473, AnimationNameIs* 3012-3040); core/css/properties/shorthands/
// shorthands_custom.cc (CheckAnimationNameConflicts 133-156,
// CSSValueFromComputedAnimation 160-250, SingleAnimationRangeCSSValueFrom
// ComputedStyle / AnimationRangeCSSValueFromComputedStyle 346-391,
// Transition 5598-5669 CSSValueFromComputedStyleInternal);
// core/animation/css/css_animation_data.h:154-169.
//! The computed values of the animation-* and transition-* list longhands,
//! read from the element's CSSAnimationData / CSSTransitionData owners.
use style_parser::css_value::ValueRef;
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
use style_model::{css_primitive_value::UnitType, properties::css_property::CSSValuePhase};
use style_parser::css_value::CSSValuePayload;
use style_values::{CSSPropertyID as P, CSSValueID as V};

fn Ident(id: V) -> ValueRef {
    values::identifier(id)
}

// computed_style_utils.cc:2548-2558 CreateAnimationValueList.
fn CommaList<T>(items: &[T], item: impl Fn(&T) -> ValueRef) -> ValueRef {
    values::list(items.iter().map(item).collect(), values::ListSeparator::Comma)
}

/// The animation-* / transition-* longhands; `None` for any other property.
pub(crate) fn AnimationValue(
    property: P,
    style: &ComputedStyle,
    phase: CSSValuePhase,
) -> Option<Result<ValueRef, ComputedStyleValueError>> {
    use style_model::css_registry::{CSSModule, CSS_REGISTRY};
    if !CSS_REGISTRY.Contains(CSSModule::Animations) {
        return None;
    }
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
            CommaList(list, |timeline| ValueForAnimationTimeline(timeline, style))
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
    fn pipe_list(self) -> ValueRef;
}
impl PipeList for ValueRef {
    fn pipe_list(self) -> ValueRef {
        values::list(vec![self], values::ListSeparator::Comma)
    }
}

// css_animation_data.h HasSingleInitialTimeline.
fn HasSingleInitialTimeline(data: &CSSAnimationData) -> bool {
    let timelines = data.TimelineList();
    timelines.len() == 1 && timelines[0] == CSSAnimationData::InitialTimeline()
}

// computed_style_utils.cc:2563-2576 ValueForAnimationDelay(List).
fn ValueForAnimationDelay(delay: &TimingDelay) -> ValueRef {
    values::numeric(delay.time_delay, UnitType::kSeconds)
}
fn ValueForAnimationDelayList(timing: Option<&CSSTimingData>) -> ValueRef {
    match timing {
        Some(timing) => CommaList(timing.DelayStartList(), ValueForAnimationDelay),
        None => ValueForAnimationDelay(&CSSTimingData::InitialDelayStart()).pipe_list(),
    }
}

// computed_style_utils.cc:2578-2592.
fn ValueForAnimationDirection(direction: PlaybackDirection) -> ValueRef {
    Ident(match direction {
        PlaybackDirection::NORMAL => V::kNormal,
        PlaybackDirection::ALTERNATE_NORMAL => V::kAlternate,
        PlaybackDirection::REVERSE => V::kReverse,
        PlaybackDirection::ALTERNATE_REVERSE => V::kAlternateReverse,
    })
}

// computed_style_utils.cc:2604-2614.
fn ValueForAnimationDuration(duration: Option<f64>, resolve_auto_to_zero: bool) -> ValueRef {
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
fn ValueForAnimationFillMode(fill_mode: FillMode) -> ValueRef {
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
fn ValueForAnimationIterationCount(iteration_count: f64) -> ValueRef {
    if iteration_count == f64::INFINITY {
        return Ident(V::kInfinite);
    }
    values::numeric(iteration_count, UnitType::kNumber)
}

// computed_style_utils.cc:2687-2694.
fn ValueForAnimationPlayState(play_state: EAnimPlayState) -> ValueRef {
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
) -> ValueRef {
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
fn ValueForAnimationTimingFunction(timing_function: &TimingFunction) -> ValueRef {
    match timing_function {
        TimingFunction::CubicBezierPreset(ease) => Ident(match ease {
            EaseType::EASE => V::kEase,
            EaseType::EASE_IN => V::kEaseIn,
            EaseType::EASE_OUT => V::kEaseOut,
            EaseType::EASE_IN_OUT => V::kEaseInOut,
        }),
        TimingFunction::CubicBezier(points) => Value::Shared(
            CSSValuePayload::kCubicBezierTimingFunctionClass(
                values::CSSCubicBezierTimingFunctionValue(*points).into(),
            ),
        ),
        // Canonical form of a step timing function is steps(n, type) or
        // steps(n), even if parsed as step-start or step-end.
        TimingFunction::Steps {
            number_of_steps,
            step_position,
        } => Value::Shared(CSSValuePayload::kStepsTimingFunctionClass(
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
            }.into(),
        )),
        // LinearTimingFunction::IsTrivial: no control points.
        TimingFunction::Linear(points) if points.is_empty() => Ident(V::kLinear),
        TimingFunction::Linear(points) => Value::Shared(
            CSSValuePayload::kLinearTimingFunctionClass(values::CSSLinearTimingFunctionValue(
                points
                    .iter()
                    .map(|point| values::LinearEasingPoint {
                        input: point.input,
                        output: point.output,
                    })
                    .collect(),
            ).into()),
        ),
    }
}
fn ValueForAnimationTimingFunctionList(timing: Option<&CSSTimingData>) -> ValueRef {
    match timing {
        Some(timing) => CommaList(timing.TimingFunctionList(), |function| {
            ValueForAnimationTimingFunction(function)
        }),
        None => ValueForAnimationTimingFunction(&CSSAnimationData::InitialTimingFunction()).pipe_list(),
    }
}

// cpp: computed_style_utils.cc:2839-2886 and style_timeline.h:24-68.
fn ValueForAnimationTimeline(timeline: &StyleTimeline, style: &ComputedStyle) -> ValueRef {
    use crate::computed_layout_values::{TimelineAxisID, ValueForTimelineInset};
    use layout_style::style::computed_style_constants::{TimelineAxis, TimelineScroller};
    let axis_value = |axis| (axis != TimelineAxis::kBlock).then(|| Ident(TimelineAxisID(axis)));
    match timeline {
        StyleTimeline::Keyword(keyword) => Ident(*keyword),
        StyleTimeline::Name(name) => ValueForAnimationName(name),
        StyleTimeline::Scroll { axis, scroller } => {
            let scroller = match scroller {
                TimelineScroller::kNearest => None,
                TimelineScroller::kRoot => Some(Ident(V::kRoot)),
                TimelineScroller::kSelf => Some(Ident(V::kSelf)),
            };
            Value::Shared(CSSValuePayload::kScrollClass(
                values::CSSScrollValue { scroller, axis: axis_value(*axis) }.into(),
            ))
        }
        StyleTimeline::View { axis, inset } => {
            let inset = (!inset.GetStart().IsAuto() || !inset.GetEnd().IsAuto())
                .then(|| ValueForTimelineInset(inset, style));
            Value::Shared(CSSValuePayload::kViewClass(
                values::CSSViewValue { axis: axis_value(*axis), inset }.into(),
            ))
        }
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
fn ValueForAnimationName(name: &AtomicString) -> ValueRef {
    if name.empty() {
        return Ident(V::kNone);
    }
    if IsValidIdentAnimationName(name) {
        return CustomIdent(name);
    }
    values::string(foundation::String::from(name.Utf8().as_str()))
}

// computed_style_utils.cc:2996-3011 ValueForAnimationNameList.
fn ValueForAnimationNameList(animations: Option<&CSSAnimationData>) -> ValueRef {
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
pub(crate) fn CustomIdent(name: &AtomicString) -> ValueRef {
    Value::Shared(CSSValuePayload::kCustomIdentClass(
        values::CSSCustomIdentValue {
            name: name.clone(),
            property: P::kInvalid,
            tree_scope: foundation::WeakMember::default(),
        },
    ))
}

// computed_style_utils.cc:3420-3434 CreateTransitionPropertyValue: a known
// property serializes as its (unresolved) property name.
fn CreateTransitionPropertyValue(property: &TransitionProperty) -> ValueRef {
    match property {
        TransitionProperty::None => Ident(V::kNone),
        TransitionProperty::Unknown(name) => CustomIdent(name),
        TransitionProperty::Known(id) => Value::Shared(CSSValuePayload::kCustomIdentClass(
            values::CSSCustomIdentValue {
                name: AtomicString::default(),
                property: *id,
                tree_scope: foundation::WeakMember::default(),
            },
        )),
    }
}

// shorthands_custom.cc:5598-5669 Transition::CSSValueFromComputedStyleInternal.
pub(crate) fn TransitionShorthandValue(style: &ComputedStyle) -> ValueRef {
    let Some(transition_data) = (unsafe { style.Transitions().Get().as_ref() }) else {
        // transition-property default value.
        return values::list(vec![Ident(V::kAll)], values::ListSeparator::Space);
    };
    let mut transitions_list = Vec::with_capacity(transition_data.PropertyList().len());
    for i in 0..transition_data.PropertyList().len() {
        let mut list = Vec::new();
        let property = &transition_data.PropertyList()[i];
        if *property != CSSTransitionData::InitialProperty() {
            list.push(CreateTransitionPropertyValue(property));
        }
        // If we have a transition-delay but no transition-duration set, we
        // must serialize the transition-duration because they're both <time>
        // values and transition-duration comes first.
        let delay = CSSTimingData::GetRepeated(transition_data.DelayStartList(), i);
        let duration = (*CSSTimingData::GetRepeated(transition_data.DurationList(), i))
            .expect("transition-duration is never auto");
        let shows_delay = *delay != CSSTimingData::InitialDelayStart();
        let shows_duration = shows_delay || Some(duration) != CSSTransitionData::InitialDuration();
        if shows_duration {
            list.push(values::numeric(duration, UnitType::kSeconds));
        }
        let timing_function = CSSTimingData::GetRepeated(transition_data.TimingFunctionList(), i);
        let timing_function = ValueForAnimationTimingFunction(&**timing_function);
        if !matches!(timing_function.Payload(), CSSValuePayload::kIdentifierClass(id) if id.0 == V::kEase)
        {
            list.push(timing_function);
        }
        if shows_delay {
            list.push(ValueForAnimationDelay(delay));
        }
        let behavior = *CSSTimingData::GetRepeated(transition_data.BehaviorList(), i);
        if behavior != CSSTransitionData::InitialBehavior() {
            list.push(Ident(match behavior {
                TransitionBehavior::kNormal => V::kNormal,
                TransitionBehavior::kAllowDiscrete => V::kAllowDiscrete,
            }));
        }
        if list.is_empty() {
            list.push(CreateTransitionPropertyValue(&CSSTransitionData::InitialProperty()));
        }
        transitions_list.push(values::list(list, values::ListSeparator::Space));
    }
    values::list(transitions_list, values::ListSeparator::Comma)
}

// computed_style_utils.cc:3012-3040 AnimationNameIs*; shorthands_custom.cc:
// 133-156 AnimationNameConflict / CheckAnimationNameConflicts.
#[derive(PartialEq)]
enum AnimationNameConflict {
    kNoConflict,
    kTimingFunctionConflict,
    kFillModeConflict,
    kDirectionConflict,
    kPlayStateConflict,
}
fn CheckAnimationNameConflicts(name: &AtomicString) -> AnimationNameConflict {
    let is_any = |keywords: &[&str]| {
        keywords
            .iter()
            .any(|keyword| name.EqualsUtf8IgnoringAsciiCase(keyword))
    };
    if is_any(&["linear", "ease", "ease-in", "ease-out", "ease-in-out", "step-start", "step-end"]) {
        return AnimationNameConflict::kTimingFunctionConflict;
    }
    if is_any(&["none", "forwards", "backwards", "both"]) {
        return AnimationNameConflict::kFillModeConflict;
    }
    if is_any(&["normal", "reverse", "alternate", "alternate-reverse"]) {
        return AnimationNameConflict::kDirectionConflict;
    }
    if is_any(&["running", "paused"]) {
        return AnimationNameConflict::kPlayStateConflict;
    }
    AnimationNameConflict::kNoConflict
}

// shorthands_custom.cc:160-250 CSSValueFromComputedAnimation (Animation
// 291-298). The shorthand cannot represent non-initial reset-only
// longhands: nullptr (`NoValue`).
pub(crate) fn AnimationShorthandValue(
    style: &ComputedStyle,
) -> Result<ValueRef, ComputedStyleValueError> {
    let Some(animation_data) = (unsafe { style.Animations().Get().as_ref() }) else {
        return Ok(values::list(vec![Ident(V::kNone)], values::ListSeparator::Space));
    };
    // css_animation_data.h:154-165 HasSingleInitial*; css_timing_data.h
    // HasSingleInitialDelayEnd (InitialDelayEnd is Timing::Delay()).
    let delay_end = animation_data.DelayEndList();
    let range_start = animation_data.RangeStartList();
    let range_end = animation_data.RangeEndList();
    if !HasSingleInitialTimeline(animation_data)
        || !(delay_end.len() == 1 && delay_end[0] == TimingDelay::default())
        || !(range_start.len() == 1 && range_start[0] == CSSAnimationData::InitialRangeStart())
        || !(range_end.len() == 1 && range_end[0] == CSSAnimationData::InitialRangeEnd())
    {
        return Err(ComputedStyleValueError::NoValue(P::kAnimation));
    }
    let initial_timing_function = CSSAnimationData::InitialTimingFunction();
    let mut animations_list = Vec::with_capacity(animation_data.NameList().len());
    for (i, scoped_name) in animation_data.NameList().iter().enumerate() {
        let mut list = Vec::new();
        let scoped_name = unsafe { scoped_name.Get().as_ref() };
        // CSSAnimationData::InitialNameString() is the null atom.
        let name = scoped_name
            .map(|scoped_name| scoped_name.GetName().clone())
            .unwrap_or_default();
        let conflict = CheckAnimationNameConflicts(&name);
        let duration = *CSSTimingData::GetRepeated(animation_data.DurationList(), i);
        if duration != CSSAnimationData::InitialDuration() {
            list.push(ValueForAnimationDuration(duration, true));
        }
        let timing_function = CSSTimingData::GetRepeated(animation_data.TimingFunctionList(), i);
        if **timing_function != *initial_timing_function
            || conflict == AnimationNameConflict::kTimingFunctionConflict
        {
            list.push(ValueForAnimationTimingFunction(&**timing_function));
        }
        let delay_start = CSSTimingData::GetRepeated(animation_data.DelayStartList(), i);
        if *delay_start != CSSAnimationData::InitialDelayStart() {
            if duration == CSSAnimationData::InitialDuration() {
                // If delay is specified without duration, we need to add the
                // initial duration to keep the order of values correct.
                list.push(ValueForAnimationDuration(CSSAnimationData::InitialDuration(), true));
            }
            list.push(ValueForAnimationDelay(delay_start));
        }
        let iteration_count = *CSSTimingData::GetRepeated(animation_data.IterationCountList(), i);
        if iteration_count != CSSAnimationData::InitialIterationCount() {
            list.push(ValueForAnimationIterationCount(iteration_count));
        }
        let direction = *CSSTimingData::GetRepeated(animation_data.DirectionList(), i);
        if direction != CSSAnimationData::InitialDirection()
            || conflict == AnimationNameConflict::kDirectionConflict
        {
            list.push(ValueForAnimationDirection(direction));
        }
        let fill_mode = *CSSTimingData::GetRepeated(animation_data.FillModeList(), i);
        if fill_mode != CSSAnimationData::InitialFillMode()
            || conflict == AnimationNameConflict::kFillModeConflict
        {
            list.push(ValueForAnimationFillMode(fill_mode));
        }
        let play_state = *CSSTimingData::GetRepeated(animation_data.PlayStateList(), i);
        if play_state != CSSAnimationData::InitialPlayState()
            || conflict == AnimationNameConflict::kPlayStateConflict
        {
            list.push(ValueForAnimationPlayState(play_state));
        }
        if scoped_name.is_some() {
            list.push(ValueForAnimationName(&name));
        }
        if list.is_empty() {
            // All properties have their initial value, so use the initial
            // value of the shorthand.
            list.push(Ident(V::kNone));
        }
        animations_list.push(values::list(list, values::ListSeparator::Space));
    }
    Ok(values::list(animations_list, values::ListSeparator::Comma))
}

// shorthands_custom.cc:346-391 SingleAnimationRangeCSSValueFromComputedStyle /
// AnimationRangeCSSValueFromComputedStyle (AnimationRange 497-513).
pub(crate) fn AnimationRangeShorthandValue(
    style: &ComputedStyle,
) -> Result<ValueRef, ComputedStyleValueError> {
    let animations: Option<&CSSAnimationData> = unsafe { style.Animations().Get().as_ref() };
    let initial_start = [CSSAnimationData::InitialRangeStart()];
    let initial_end = [CSSAnimationData::InitialRangeEnd()];
    let (range_start_list, range_end_list): (&[Option<TimelineOffset>], &[Option<TimelineOffset>]) =
        match animations {
            Some(data) => (data.RangeStartList().as_slice(), data.RangeEndList().as_slice()),
            None => (&initial_start[..], &initial_end[..]),
        };
    if range_start_list.len() != range_end_list.len() {
        return Err(ComputedStyleValueError::NoValue(P::kAnimationRange));
    }
    let offset = |name: TimelineNamedRange, offset: Length| TimelineOffset {
        name,
        offset,
        style_dependent_offset: None,
        zoom: None,
    };
    let default_start = offset(TimelineNamedRange::kNone, Length::Percent(0.0));
    let default_end = offset(TimelineNamedRange::kNone, Length::Percent(100.0));
    let mut outer_list = Vec::with_capacity(range_start_list.len());
    for (start, end) in range_start_list.iter().zip(range_end_list) {
        let mut list = vec![ValueForAnimationRange(start.as_ref(), style, &Length::Percent(0.0))];
        // The form "name X name 100%" must contract to "name X".
        let omittable_end =
            offset(start.as_ref().unwrap_or(&default_start).name, Length::Percent(100.0));
        if *end.as_ref().unwrap_or(&default_end) != omittable_end {
            list.push(ValueForAnimationRange(end.as_ref(), style, &Length::Percent(100.0)));
        }
        outer_list.push(values::list(list, values::ListSeparator::Space));
    }
    Ok(values::list(outer_list, values::ListSeparator::Comma))
}