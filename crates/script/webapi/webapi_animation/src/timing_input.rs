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

/// Whether `text` has a comma outside parentheses (a list of easings).
fn HasTopLevelComma(text: &str) -> bool {
    let mut depth = 0i32;
    for character in text.chars() {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// AnimationInputHelpers::ParseTimingFunction (animation_input_helpers.cc):
/// `easing` parses as one <easing-function> (the transition-timing-function
/// grammar through the translated CSS parser), then maps to the timing
/// function as CSSToStyleMap::MapAnimationTimingFunction does
/// (css_to_style_map.cc). Anything else throws a TypeError.
pub fn ParseTimingFunction(easing: &str) -> IDLResult<ScriptTimingFunction> {
    let invalid = || IDLException::TypeError(format!("'{easing}' is not a valid value for easing"));
    let text = easing.trim();
    let lower = text.to_ascii_lowercase();
    if text.is_empty()
        || HasTopLevelComma(text)
        || text.contains(';')
        || text.contains('{')
        || text.contains('}')
        || lower.contains("var(")
        || matches!(
            lower.as_str(),
            "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
        )
    {
        return Err(invalid());
    }
    let declarations =
        style::ParseCSSDeclarationList(&format!("animation-timing-function: {text}"));
    let [declaration] = declarations.as_slice() else {
        return Err(invalid());
    };
    if declaration.property != "animation-timing-function" || declaration.important {
        return Err(invalid());
    }
    MapTimingFunction(&declaration.value).ok_or_else(invalid)
}

fn Numbers(arguments: &str) -> Option<Vec<f64>> {
    arguments
        .split(',')
        .map(|part| part.trim().parse::<f64>().ok().filter(|value| value.is_finite()))
        .collect()
}

/// CSSToStyleMap::MapAnimationTimingFunction over the serialized
/// <easing-function> the parser produced.
fn MapTimingFunction(value: &str) -> Option<ScriptTimingFunction> {
    let value = value.trim();
    let cubic = |x1, y1, x2, y2, preset| ScriptTimingFunction::CubicBezier {
        x1,
        y1,
        x2,
        y2,
        preset,
    };
    match value.to_ascii_lowercase().as_str() {
        "linear" => return Some(ScriptTimingFunction::Linear(Vec::new())),
        "ease" => return Some(cubic(0.25, 0.1, 0.25, 1.0, Some("ease"))),
        "ease-in" => return Some(cubic(0.42, 0.0, 1.0, 1.0, Some("ease-in"))),
        "ease-out" => return Some(cubic(0.0, 0.0, 0.58, 1.0, Some("ease-out"))),
        "ease-in-out" => return Some(cubic(0.42, 0.0, 0.58, 1.0, Some("ease-in-out"))),
        "step-start" => {
            return Some(ScriptTimingFunction::Steps {
                count: 1,
                position: ScriptStepPosition::Start,
            })
        }
        "step-end" => {
            return Some(ScriptTimingFunction::Steps {
                count: 1,
                position: ScriptStepPosition::End,
            })
        }
        _ => {}
    }
    let open = value.find('(')?;
    let name = value[..open].trim().to_ascii_lowercase();
    let arguments = value[open + 1..].strip_suffix(')')?;
    match name.as_str() {
        "cubic-bezier" => {
            let numbers = Numbers(arguments)?;
            let [x1, y1, x2, y2] = numbers.as_slice() else {
                return None;
            };
            Some(cubic(*x1, *y1, *x2, *y2, None))
        }
        "steps" => {
            let mut parts = arguments.split(',').map(str::trim);
            let count = parts.next()?.parse::<f64>().ok()?;
            let position = match parts.next().map(str::to_ascii_lowercase).as_deref() {
                None | Some("end") | Some("jump-end") => ScriptStepPosition::End,
                Some("start") | Some("jump-start") => ScriptStepPosition::Start,
                Some("jump-both") => ScriptStepPosition::JumpBoth,
                Some("jump-none") => ScriptStepPosition::JumpNone,
                Some(_) => return None,
            };
            let mut count = count.max(1.0) as u32;
            if position == ScriptStepPosition::JumpNone && count < 2 {
                count = 2;
            }
            Some(ScriptTimingFunction::Steps { count, position })
        }
        "linear" => {
            // linear(<number> [<percentage>{1,2}]?, ...): the points with
            // their inputs, missing inputs spread evenly (CSS Easing 2
            // "linear easing function").
            let mut points: Vec<(Option<f64>, f64)> = Vec::new();
            for stop in arguments.split(',') {
                let mut tokens = stop.split_whitespace();
                let output = tokens.next()?.parse::<f64>().ok()?;
                let mut inputs = tokens
                    .map(|token| token.strip_suffix('%')?.parse::<f64>().ok().map(|p| p / 100.0))
                    .collect::<Option<Vec<_>>>()?;
                if inputs.len() > 2 {
                    return None;
                }
                if inputs.is_empty() {
                    points.push((None, output));
                } else {
                    for input in inputs.drain(..) {
                        points.push((Some(input), output));
                    }
                }
            }
            if points.len() < 2 {
                return None;
            }
            let count = points.len();
            if points[0].0.is_none() {
                points[0].0 = Some(0.0);
            }
            if points[count - 1].0.is_none() {
                points[count - 1].0 = Some(1.0);
            }
            let mut largest = f64::NEG_INFINITY;
            for point in points.iter_mut() {
                if let Some(input) = point.0 {
                    let clamped = input.max(largest);
                    point.0 = Some(clamped);
                    largest = clamped;
                }
            }
            let mut last = 0;
            for index in 1..count {
                if let Some(input) = points[index].0 {
                    let start = points[last].0.unwrap_or(0.0);
                    for between in last + 1..index {
                        points[between].0 = Some(
                            start + (input - start) * (between - last) as f64 / (index - last) as f64,
                        );
                    }
                    last = index;
                }
            }
            Some(ScriptTimingFunction::Linear(
                points
                    .into_iter()
                    .map(|(input, output)| (input.unwrap_or(0.0), output))
                    .collect(),
            ))
        }
        _ => None,
    }
}
