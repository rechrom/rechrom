// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSS individual transforms over the animation boundary's serialized
//! keyframe values. Main-thread and compositor conversion share scalar inputs.
use foundation::{Length, LengthValueRange};

pub fn ParseNumber(value: &str) -> Option<f64> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|value: &f64| value.is_finite())
}

pub fn ParseLengthPx(value: &str) -> Option<f64> {
    let value = value.trim();
    if value == "0" {
        return Some(0.0);
    }
    ParseNumber(value.strip_suffix("px")?)
}

pub fn ParseAngleDegrees(value: &str) -> Option<f64> {
    let value = value.trim();
    if let Some(value) = value.strip_suffix("deg") {
        ParseNumber(value)
    } else if let Some(value) = value.strip_suffix("turn") {
        Some(ParseNumber(value)? * 360.0)
    } else if let Some(value) = value.strip_suffix("grad") {
        Some(ParseNumber(value)? * 0.9)
    } else if let Some(value) = value.strip_suffix("rad") {
        Some(ParseNumber(value)?.to_degrees())
    } else if value == "0" {
        Some(0.0)
    } else {
        None
    }
}

pub fn ParseTranslationLength(value: &str) -> Option<Length> {
    if let Some(percent) = value.strip_suffix('%') {
        return ParseNumber(percent).map(Length::Percent);
    }
    ParseLengthPx(value).map(Length::Fixed)
}

// cpp: css_scale_interpolation_type.cc:27-44,195-241,259-275.
// A one-component scale affects both planar axes, leaving Z at 1.
fn Scale(value: &str) -> Option<[f64; 3]> {
    if value == "none" {
        return Some([1.0; 3]);
    }
    let number = |part: &str| match part.strip_suffix('%') {
        Some(percent) => Some(ParseNumber(percent)? / 100.0),
        None => ParseNumber(part),
    };
    let mut parts = value.split_ascii_whitespace();
    let x = number(parts.next()?)?;
    let y = parts.next().map_or(Some(x), number)?;
    let z = parts.next().map_or(Some(1.0), number)?;
    parts.next().is_none().then_some([x, y, z])
}

pub(crate) fn InterpolateScale(start: &str, end: &str, progress: f64) -> Option<String> {
    let from = Scale(start)?;
    let to = Scale(end)?;
    let [x, y, z] = [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * progress);
    Some(format!("{x} {y} {z}"))
}

// cpp: css_rotate_interpolation_type.cc:43-52,262-272,296-311 and
// platform/transforms/rotation.cc:59-121. A missing rotation has a zero
// axis. Preserve the opposite axis even at zero degrees. Only this branch
// and equal axes use angle interpolation. Different nonzero axes need
// quaternion interpolation, outside this conversion.
fn Rotation(value: &str) -> Option<(&str, f64)> {
    if value == "none" {
        return Some(("", 0.0));
    }
    if let Some(angle) = ParseAngleDegrees(value) {
        return Some(("z", angle));
    }
    let (first, rest) = value.split_once(' ')?;
    if let Some(angle) = ParseAngleDegrees(first).filter(|_| first != "0") {
        return Some((rest, angle));
    }
    let (axis, angle) = value.rsplit_once(' ')?;
    Some((axis, ParseAngleDegrees(angle)?))
}

pub(crate) fn InterpolateRotation(start: &str, end: &str, progress: f64) -> Option<String> {
    let (a, from) = Rotation(start)?;
    let (b, to) = Rotation(end)?;
    let axis = if a.is_empty() {
        b
    } else if b.is_empty() || a == b {
        a
    } else {
        return None;
    };
    let angle = from + (to - from) * progress;
    Some(format!("{axis} {angle}deg"))
}

// cpp: css_translate_interpolation_type.cc:64-72,119-163. Missing
// components are neutral lengths. Preserve percentage units for the
// reference box that is only known when applying the transform.
fn Translation(value: &str) -> Option<[Option<Length>; 3]> {
    let mut result = [None, None, None];
    if value != "none" {
        for (i, part) in value.split_ascii_whitespace().enumerate() {
            *result.get_mut(i)? = Some(ParseTranslationLength(part)?);
        }
    }
    Some(result)
}

pub(crate) fn InterpolateTranslation(start: &str, end: &str, progress: f64) -> Option<String> {
    let from = Translation(start)?;
    let to = Translation(end)?;
    let mut components = Vec::with_capacity(3);
    for (from, to) in from.iter().zip(to.iter()) {
        let neutral = if from.as_ref().or(to.as_ref()).is_some_and(Length::IsPercent) {
            Length::Percent(0.0)
        } else {
            Length::Fixed(0.0)
        };
        let length = to.as_ref().unwrap_or(&neutral).Blend(
            from.as_ref().unwrap_or(&neutral),
            progress,
            LengthValueRange::kAll,
        );
        let component = if length.IsFixed() {
            format!("{}px", length.Pixels())
        } else if length.IsPercent() {
            format!("{}%", length.PercentValue())
        } else {
            let value = length.GetPixelsAndPercent();
            let sign = if value.pixels < 0.0 { '-' } else { '+' };
            format!("calc({}% {sign} {}px)", value.percent, value.pixels.abs())
        };
        components.push(component);
    }
    Some(components.join(" "))
}
