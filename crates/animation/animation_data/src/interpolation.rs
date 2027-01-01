//! Shared timing, easing and interpolation for keyframes and transitions.
use crate::CSSTimingFunction;
/// Timing::Phase (core/animation/timing.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    None,
    Before,
    Active,
    After,
}

/// TimingCalculations::CalculatePhase (timing_calculations.h) for one
/// iteration-sequence of `active_duration` starting after `delay`, with no
/// end delay: before / active / after by the local time.
pub fn CalculatePhase(local_time: f64, delay: f64, active_duration: f64) -> Phase {
    let end_time = (delay + active_duration).max(0.0);
    let before_active_boundary = delay.min(end_time).max(0.0);
    let active_after_boundary = (delay + active_duration).min(end_time).max(0.0);
    if local_time < before_active_boundary {
        Phase::Before
    } else if local_time >= active_after_boundary {
        Phase::After
    } else {
        Phase::Active
    }
}
pub fn ApplyEasing(function: &CSSTimingFunction, value: f64) -> f64 {
    let value = value.clamp(0.0, 1.0);
    match function {
        CSSTimingFunction::Linear => value,
        CSSTimingFunction::Steps {
            count,
            jump_at_start,
        } => {
            let count = (*count).max(1) as f64;
            let step = (value * count).floor() + u8::from(*jump_at_start) as f64;
            (step / count).clamp(0.0, 1.0)
        }
        CSSTimingFunction::CubicBezier([x1, y1, x2, y2]) => {
            // cpp: platform/animation/timing_function.cc:132-136.
            // Share gfx::CubicBezier::Solve with compositor sampling.
            scroll_animation::cubic_bezier::CubicBezier::new(*x1, *y1, *x2, *y2).Solve(value)
        }
    }
}

/// The interpolation of one property's two values at `progress` through the
/// interpolation type CSSInterpolationTypesMap::Get selects for it
/// (core/animation/css_interpolation_types_map.cc): visibility
/// (CSSVisibilityInterpolationType), colours (CSSColorInterpolationType),
/// a transform list against `none` (CSSTransformInterpolationType's
/// identity-padded list) and the numeric template of the other types.
/// `None` when the pair has no smooth interpolation (MaybeMergeSingles
/// fails); the caller then flips at 0.5.
pub fn InterpolateValue(property: &str, start: &str, end: &str, progress: f64) -> Option<String> {
    let (start, end) = (start.trim(), end.trim());
    if start == end {
        return Some(start.to_owned());
    }
    let individual = match property {
        "scale" => crate::individual_transforms::InterpolateScale(start, end, progress),
        "rotate" => crate::individual_transforms::InterpolateRotation(start, end, progress),
        "translate" => crate::individual_transforms::InterpolateTranslation(start, end, progress),
        _ => None,
    };
    if individual.is_some() {
        return individual;
    }
    match property {
        "visibility" => return InterpolateVisibility(start, end, progress),
        "transform" if start == "none" || end == "none" => {
            let (identity, other) = if start == "none" {
                (IdentityTransformList(end)?, end)
            } else {
                (IdentityTransformList(start)?, start)
            };
            return if start == "none" {
                InterpolateCSSValue(property, &identity, other, progress)
            } else {
                InterpolateCSSValue(property, other, &identity, progress)
            };
        }
        _ => {}
    }
    if let (Some(from), Some(to)) = (ParseColor(start), ParseColor(end)) {
        return Some(InterpolateColor(from, to, progress));
    }
    InterpolateCSSValue(property, start, end, progress)
}

/// css_visibility_interpolation_type.cc:29-36, 163-184: one side must be
/// `visible`; strictly between the ends the value is `visible`.
fn InterpolateVisibility(start: &str, end: &str, progress: f64) -> Option<String> {
    if start != "visible" && end != "visible" {
        return None;
    }
    Some(
        if progress <= 0.0 {
            start
        } else if progress >= 1.0 {
            end
        } else {
            "visible"
        }
        .to_owned(),
    )
}

/// The identity transform function list matching `list`'s functions
/// (TransformOperations::Blend with an empty list: each operation blends
/// with its identity, transform_operations.cc BlendRemainingByUsingMatrix-
/// free path). A matrix becomes the identity matrix; `None` for a function
/// without an identity form here.
fn IdentityTransformList(list: &str) -> Option<String> {
    // The list's own text with each function's numbers replaced by their
    // identity values, so the separators match the numeric template.
    let mut output = String::new();
    let mut rest = list.trim();
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = rest[open + 1..].find(')')? + open + 1;
        let name = rest[..open].trim();
        let arguments = &rest[open + 1..close];
        if arguments.contains('(') {
            return None;
        }
        let argument_count = arguments.split(',').count();
        // The identity value of the function's `index`th number; `None`
        // keeps the number (rotate3d's axis).
        let identity = |index: usize| -> Option<Option<&'static str>> {
            Some(match name {
                "scale" | "scaleX" | "scaleY" | "scaleZ" | "scale3d" => Some("1"),
                "translate" | "translateX" | "translateY" | "translateZ" | "translate3d"
                | "rotate" | "rotateX" | "rotateY" | "rotateZ" | "skew" | "skewX" | "skewY" => {
                    Some("0")
                }
                "rotate3d" if argument_count == 4 => (index == 3).then_some("0"),
                "matrix" if argument_count == 6 => {
                    Some(if index == 0 || index == 3 { "1" } else { "0" })
                }
                _ => return None,
            })
        };
        output.push_str(&rest[..open + 1]);
        let bytes = arguments.as_bytes();
        let mut index = 0;
        let mut number = 0;
        while index < bytes.len() {
            let start = index;
            if matches!(bytes[index], b'+' | b'-') {
                index += 1;
            }
            let digits = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            if index == digits {
                output.push(bytes[start] as char);
                index = start + 1;
                continue;
            }
            // An exponent only when digits follow (`1em` is a length).
            if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
                let mut exponent = index + 1;
                if exponent < bytes.len() && matches!(bytes[exponent], b'+' | b'-') {
                    exponent += 1;
                }
                if exponent < bytes.len() && bytes[exponent].is_ascii_digit() {
                    index = exponent;
                    while index < bytes.len() && bytes[index].is_ascii_digit() {
                        index += 1;
                    }
                }
            }
            match identity(number)? {
                Some(value) => output.push_str(value),
                None => output.push_str(&arguments[start..index]),
            }
            number += 1;
        }
        output.push(')');
        rest = &rest[close + 1..];
        let trimmed = rest.trim_start();
        output.push_str(&rest[..rest.len() - trimmed.len()]);
        rest = trimmed;
    }
    (!output.is_empty()).then_some(output)
}

/// A legacy sRGB colour of a computed value: `rgb()` / `rgba()` with
/// comma-separated components, `#rgb[a]` / `#rrggbb[aa]` or `transparent`,
/// as [r, g, b, alpha] with alpha in 0..=1.
fn ParseColor(value: &str) -> Option<[f64; 4]> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("transparent") {
        return Some([0.0, 0.0, 0.0, 0.0]);
    }
    if let Some(hex) = value.strip_prefix('#') {
        let digits = hex
            .chars()
            .map(|c| c.to_digit(16).map(f64::from))
            .collect::<Option<Vec<_>>>()?;
        let channel = |high: f64, low: f64| high * 16.0 + low;
        return match digits.len() {
            3 | 4 => Some([
                channel(digits[0], digits[0]),
                channel(digits[1], digits[1]),
                channel(digits[2], digits[2]),
                digits.get(3).map_or(1.0, |a| channel(*a, *a) / 255.0),
            ]),
            6 | 8 => Some([
                channel(digits[0], digits[1]),
                channel(digits[2], digits[3]),
                channel(digits[4], digits[5]),
                if digits.len() == 8 {
                    channel(digits[6], digits[7]) / 255.0
                } else {
                    1.0
                },
            ]),
            _ => None,
        };
    }
    let lower = value.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts = inner.split(',').map(str::trim).collect::<Vec<_>>();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let channel = |part: &str| -> Option<f64> {
        if let Some(percent) = part.strip_suffix('%') {
            Some(percent.trim().parse::<f64>().ok()? * 255.0 / 100.0)
        } else {
            part.parse::<f64>().ok()
        }
    };
    let alpha = match parts.get(3) {
        Some(part) => {
            if let Some(percent) = part.strip_suffix('%') {
                percent.trim().parse::<f64>().ok()? / 100.0
            } else {
                part.parse::<f64>().ok()?
            }
        }
        None => 1.0,
    };
    Some([
        channel(parts[0])?,
        channel(parts[1])?,
        channel(parts[2])?,
        alpha.clamp(0.0, 1.0),
    ])
}

/// CSSColorInterpolationType for legacy sRGB colours: the components
/// interpolate premultiplied by alpha (InterpolableColor::Interpolate on
/// premultiplied values, then unpremultiplied), serialized as the computed
/// value (`rgb()` when opaque, else `rgba()`).
fn InterpolateColor(from: [f64; 4], to: [f64; 4], progress: f64) -> String {
    let alpha = from[3] + (to[3] - from[3]) * progress;
    let channel = |index: usize| -> f64 {
        let premultiplied =
            from[index] * from[3] + (to[index] * to[3] - from[index] * from[3]) * progress;
        if alpha <= 0.0 {
            0.0
        } else {
            (premultiplied / alpha).round().clamp(0.0, 255.0)
        }
    };
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha >= 1.0 {
        format!("rgb({}, {}, {})", channel(0), channel(1), channel(2))
    } else {
        format!(
            "rgba({}, {}, {}, {})",
            channel(0),
            channel(1),
            channel(2),
            (alpha * 1000.0).round() / 1000.0
        )
    }
}

pub fn InterpolateCSSValue(
    property: &str,
    start: &str,
    end: &str,
    progress: f64,
) -> Option<String> {
    if start == end {
        return Some(start.to_owned());
    }
    // The numeric template splits a value at its <number> / <dimension> /
    // <percentage> tokens only. Digits inside an ident (`--color-pulse-100`,
    // `h1`), a hash (`#0a0`), a string or a url() belong to that token, as
    // CSSTokenizer::ConsumeIdentLikeToken / ConsumeHashToken /
    // ConsumeStringTokenUntil / ConsumeURLToken
    // (core/css/parser/css_tokenizer.cc) consume them: interpolating such a
    // digit run would write a different ident, colour or URL, or text that is
    // no longer a valid declaration.
    fn is_name_byte(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'\\') || byte >= 0x80
    }
    fn is_name_start_byte(byte: u8) -> bool {
        byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'\\') || byte >= 0x80
    }
    fn parts(value: &str) -> Option<(Vec<&str>, Vec<f64>)> {
        let bytes = value.as_bytes();
        let mut literals = Vec::new();
        let mut numbers = Vec::new();
        let mut literal_start = 0;
        let mut index = 0;
        while index < bytes.len() {
            let start = index;
            let byte = bytes[index];
            // <string-token>: copied verbatim.
            if matches!(byte, b'"' | b'\'') {
                index += 1;
                while index < bytes.len() && bytes[index] != byte {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index = (index + 1).min(bytes.len());
                continue;
            }
            // <hash-token>: `#` and its name code points.
            if byte == b'#' {
                index += 1;
                while index < bytes.len() && is_name_byte(bytes[index]) {
                    index += 1;
                }
                continue;
            }
            // <ident-token> / <function-token> (`-` starts one when the
            // next code point would start a name, css_tokenizer.cc
            // NextCharsAreIdentifier). A url( token is copied to its `)`.
            if is_name_start_byte(byte)
                || (byte == b'-'
                    && bytes
                        .get(index + 1)
                        .is_some_and(|&next| next == b'-' || is_name_start_byte(next)))
            {
                while index < bytes.len() && is_name_byte(bytes[index]) {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index = index.min(bytes.len());
                if value[start..index].eq_ignore_ascii_case("url")
                    && bytes.get(index) == Some(&b'(')
                {
                    while index < bytes.len() && bytes[index] != b')' {
                        index += 1;
                    }
                }
                continue;
            }
            if matches!(bytes[index], b'+' | b'-') {
                index += 1;
            }
            let number_start = index;
            while index < bytes.len() && bytes[index].is_ascii_digit() {
                index += 1;
            }
            // A `.` belongs to the number only when a digit follows it
            // (css_tokenizer.cc TwoCharsAreValidEscape / ConsumeNumber).
            if index + 1 < bytes.len() && bytes[index] == b'.' && bytes[index + 1].is_ascii_digit()
            {
                index += 1;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
            }
            if index == number_start {
                index = start + 1;
                continue;
            }
            if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
                let exponent = index;
                index += 1;
                if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
                    index += 1;
                }
                let digits = index;
                while index < bytes.len() && bytes[index].is_ascii_digit() {
                    index += 1;
                }
                if digits == index {
                    index = exponent;
                }
            }
            literals.push(&value[literal_start..start]);
            numbers.push(value[start..index].parse().ok()?);
            literal_start = index;
        }
        literals.push(&value[literal_start..]);
        (!numbers.is_empty()).then_some((literals, numbers))
    }
    let (start_literals, start_numbers) = parts(start)?;
    let (end_literals, end_numbers) = parts(end)?;
    if start_literals != end_literals || start_numbers.len() != end_numbers.len() {
        return None;
    }
    // CSSInterpolationTypesMap::Get (core/animation/css_interpolation_types_map.cc)
    // gives the <integer> properties a CSSNumberInterpolationType with
    // is_integer, whose CreateCSSValue rounds the interpolated number: an
    // <integer> property never receives a fractional sample.
    let round_to_integer = matches!(
        property,
        "orphans" | "widows" | "z-index" | "column-count" | "order"
    );
    let mut output = String::new();
    for index in 0..start_numbers.len() {
        output.push_str(start_literals[index]);
        let mut value =
            start_numbers[index] + (end_numbers[index] - start_numbers[index]) * progress;
        if round_to_integer {
            value = value.round();
        }
        output.push_str(&value.to_string());
    }
    output.push_str(start_literals.last().copied().unwrap_or_default());
    Some(output)
}
