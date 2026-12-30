//! TimingInput (Chromium core/animation/timing_input.cc at 6c1d401f) and
//! AnimationInputHelpers::ParseTimingFunction: the EffectTiming /
//! OptionalEffectTiming dictionaries to the engine's `ScriptTiming`.

use animation::script_animation::{
    ScriptFillMode, ScriptStepPosition, ScriptTiming, ScriptTimingFunction,
};
use animation::CSSPlaybackDirection;
use javascript::javascript_runtime::HostValue;
use webapi_bindings::idl::{IDLException, IDLResult};

use crate::idl;

/// The members of an (Optional)EffectTiming dictionary: absent members
/// are `None`.
#[derive(Default)]
pub struct TimingInput {
    pub delay: Option<HostValue>,
    pub end_delay: Option<HostValue>,
    pub fill: Option<idl::FillMode>,
    pub iteration_start: Option<f64>,
    pub iterations: Option<f64>,
    pub duration: Option<HostValue>,
    pub direction: Option<idl::PlaybackDirection>,
    pub easing: Option<String>,
}

impl TimingInput {
    /// An EffectTiming (every member present, with its IDL default).
    pub fn FromEffectTiming(timing: &idl::EffectTiming) -> Self {
        Self {
            delay: Some(timing.delay.clone()),
            end_delay: Some(timing.endDelay.clone()),
            fill: Some(timing.fill),
            iteration_start: Some(timing.iterationStart),
            iterations: Some(timing.iterations),
            duration: Some(timing.duration.clone()),
            direction: Some(timing.direction),
            easing: Some(timing.easing.ToText()),
        }
    }
    /// A KeyframeEffectOptions' EffectTiming members.
    pub fn FromKeyframeEffectOptions(options: &idl::KeyframeEffectOptions) -> Self {
        Self {
            delay: Some(options.delay.clone()),
            end_delay: Some(options.endDelay.clone()),
            fill: Some(options.fill),
            iteration_start: Some(options.iterationStart),
            iterations: Some(options.iterations),
            duration: Some(options.duration.clone()),
            direction: Some(options.direction),
            easing: Some(options.easing.ToText()),
        }
    }
    /// A KeyframeAnimationOptions' EffectTiming members.
    pub fn FromKeyframeAnimationOptions(options: &idl::KeyframeAnimationOptions) -> Self {
        Self {
            delay: Some(options.delay.clone()),
            end_delay: Some(options.endDelay.clone()),
            fill: Some(options.fill),
            iteration_start: Some(options.iterationStart),
            iterations: Some(options.iterations),
            duration: Some(options.duration.clone()),
            direction: Some(options.direction),
            easing: Some(options.easing.ToText()),
        }
    }
    /// An OptionalEffectTiming.
    pub fn FromOptionalEffectTiming(timing: &idl::OptionalEffectTiming) -> Self {
        Self {
            delay: timing.delay.clone(),
            end_delay: timing.endDelay.clone(),
            fill: timing.fill,
            iteration_start: timing.iterationStart,
            iterations: timing.iterations,
            duration: timing.duration.clone(),
            direction: timing.direction,
            easing: timing.easing.as_ref().map(|easing| easing.ToText()),
        }
    }
    /// TimingInput::Convert of an `unrestricted double` options value: an
    /// EffectTiming with every default and this duration.
    pub fn FromDuration(duration: f64) -> Self {
        Self {
            duration: Some(HostValue::Number(duration)),
            ..Default::default()
        }
    }
}

// timing_input.cc:45-63 ConvertDelay: a finite double (a CSSNumericValue
// never converts here).
fn ConvertDelay(value: &HostValue) -> IDLResult<f64> {
    match value {
        HostValue::Number(delay) if delay.is_finite() => Ok(*delay),
        HostValue::Number(_) => Err(IDLException::TypeError(
            "The provided double value is non-finite.".into(),
        )),
        _ => Err(IDLException::TypeError(
            "Delay must be a finite double or percentage for animation delay.".into(),
        )),
    }
}

/// TimingInput::Update (timing_input.cc:137-269): validate `input`, then
/// assign each present member to `timing`. Returns whether it changed.
pub fn Update(timing: &mut ScriptTiming, input: &TimingInput) -> IDLResult<bool> {
    // 1.
    if input.iteration_start.is_some_and(|start| start < 0.0) {
        return Err(IDLException::TypeError("iterationStart must be non-negative".into()));
    }
    // 2.
    if input
        .iterations
        .is_some_and(|iterations| iterations.is_nan() || iterations < 0.0)
    {
        return Err(IDLException::TypeError("iterationCount must be non-negative".into()));
    }
    // 3.
    let duration = match &input.duration {
        None => None,
        Some(HostValue::Number(duration)) => {
            if duration.is_nan() || *duration < 0.0 {
                return Err(IDLException::TypeError(
                    "duration must be non-negative or auto".into(),
                ));
            }
            Some(Some(*duration))
        }
        Some(HostValue::String(text)) if text == "auto" => Some(None),
        Some(HostValue::String16(units)) if String::from_utf16_lossy(units) == "auto" => Some(None),
        Some(_) => {
            return Err(IDLException::TypeError(
                "duration must be non-negative or auto".into(),
            ))
        }
    };
    // 4.
    let timing_function = match &input.easing {
        Some(easing) => Some(ParseTimingFunction(easing)?),
        None => None,
    };
    let start_delay = input.delay.as_ref().map(ConvertDelay).transpose()?;
    let end_delay = input.end_delay.as_ref().map(ConvertDelay).transpose()?;
    // 5.
    let before = timing.clone();
    if let Some(delay) = start_delay {
        timing.start_delay = delay;
    }
    if let Some(delay) = end_delay {
        timing.end_delay = delay;
    }
    if let Some(fill) = input.fill {
        timing.fill_mode = match fill {
            idl::FillMode::None => ScriptFillMode::None,
            idl::FillMode::Forwards => ScriptFillMode::Forwards,
            idl::FillMode::Backwards => ScriptFillMode::Backwards,
            idl::FillMode::Both => ScriptFillMode::Both,
            idl::FillMode::Auto => ScriptFillMode::Auto,
        };
    }
    if let Some(start) = input.iteration_start {
        timing.iteration_start = start;
    }
    if let Some(iterations) = input.iterations {
        timing.iteration_count = iterations;
    }
    if let Some(duration) = duration {
        timing.iteration_duration = duration;
    }
    if let Some(direction) = input.direction {
        timing.direction = match direction {
            idl::PlaybackDirection::Normal => CSSPlaybackDirection::Normal,
            idl::PlaybackDirection::Reverse => CSSPlaybackDirection::Reverse,
            idl::PlaybackDirection::Alternate => CSSPlaybackDirection::Alternate,
            idl::PlaybackDirection::AlternateReverse => CSSPlaybackDirection::AlternateReverse,
        };
    }
    if let Some(function) = timing_function {
        timing.timing_function = function;
    }
    Ok(*timing != before)
}

/// TimingInput::Convert (timing_input.cc:81-135): a new timing from
/// `input`.
pub fn Convert(input: &TimingInput) -> IDLResult<ScriptTiming> {
    let mut timing = ScriptTiming::default();
    Update(&mut timing, input)?;
    Ok(timing)
}

/// Timing::FillModeEnum.
pub fn FillModeEnum(fill: ScriptFillMode) -> idl::FillMode {
    match fill {
        ScriptFillMode::None => idl::FillMode::None,
        ScriptFillMode::Forwards => idl::FillMode::Forwards,
        ScriptFillMode::Backwards => idl::FillMode::Backwards,
        ScriptFillMode::Both => idl::FillMode::Both,
        ScriptFillMode::Auto => idl::FillMode::Auto,
    }
}

/// Timing::PlaybackDirectionEnum.
pub fn PlaybackDirectionEnum(direction: CSSPlaybackDirection) -> idl::PlaybackDirection {
    match direction {
        CSSPlaybackDirection::Normal => idl::PlaybackDirection::Normal,
        CSSPlaybackDirection::Reverse => idl::PlaybackDirection::Reverse,
        CSSPlaybackDirection::Alternate => idl::PlaybackDirection::Alternate,
        CSSPlaybackDirection::AlternateReverse => idl::PlaybackDirection::AlternateReverse,
    }
}

/// AnimationInputHelpers::ParseTimingFunction (animation_input_helpers.cc):
/// `easing` parses as one <easing-function> (the transition-timing-function
/// grammar through the translated CSS parser), then maps to the timing
/// function as CSSToStyleMap::MapAnimationTimingFunction does
/// (css_to_style_map.cc). Anything else throws a TypeError.
pub fn ParseTimingFunction(easing: &str) -> IDLResult<ScriptTimingFunction> {
    style::queries::ParseEasingFunction(easing)
        .and_then(MapTimingFunction)
        .ok_or_else(|| IDLException::TypeError(format!("'{easing}' is not a valid value for easing")))
}

/// CSSToStyleMap::MapAnimationTimingFunction over the same parsed easing
/// used by stylesheets. No CSS serialization or second parsing pass.
fn MapTimingFunction(value: style::queries::ParsedEasingFunction) -> Option<ScriptTimingFunction> {
    use style::queries::CSSValueID::*;
    use style::queries::ParsedEasingFunction::*;
    let cubic = |x1, y1, x2, y2, preset| ScriptTimingFunction::CubicBezier {
        x1,
        y1,
        x2,
        y2,
        preset,
    };
    Some(match value {
        Keyword(kLinear) => ScriptTimingFunction::Linear(Vec::new()),
        Keyword(kEase) => cubic(0.25, 0.1, 0.25, 1.0, Some("ease")),
        Keyword(kEaseIn) => cubic(0.42, 0.0, 1.0, 1.0, Some("ease-in")),
        Keyword(kEaseOut) => cubic(0.0, 0.0, 0.58, 1.0, Some("ease-out")),
        Keyword(kEaseInOut) => cubic(0.42, 0.0, 0.58, 1.0, Some("ease-in-out")),
        Keyword(kStepStart) => ScriptTimingFunction::Steps {
            count: 1,
            position: ScriptStepPosition::Start,
        },
        Keyword(kStepEnd) => ScriptTimingFunction::Steps {
            count: 1,
            position: ScriptStepPosition::End,
        },
        Keyword(_) => return None,
        CubicBezier([x1, y1, x2, y2]) => cubic(x1, y1, x2, y2, None),
        Steps { value, count } => ScriptTimingFunction::Steps {
            count: count as u32,
            position: match value.position {
                kStart | kJumpStart => ScriptStepPosition::Start,
                kEnd | kJumpEnd => ScriptStepPosition::End,
                kJumpBoth => ScriptStepPosition::JumpBoth,
                kJumpNone => ScriptStepPosition::JumpNone,
                _ => return None,
            },
        },
        Linear(points) => ScriptTimingFunction::Linear(
            points.into_iter().map(|p| (p.input / 100.0, p.output)).collect(),
        ),
    })
}
