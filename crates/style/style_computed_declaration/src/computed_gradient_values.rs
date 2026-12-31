// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/style/style_generated_image.cc:60-71
// StyleGeneratedImage::ComputedCSSValue; core/css/css_gradient_value.cc
// (GetComputedStopColor 443-465, AddComputedStops 467-479, NeedsResolution
// 944-962, ResolveLength 964-975, ResolveAngle 977-1010,
// ComputedPositionOrigin 1012-1032, ResolvePosition 1034-1069,
// CSSLinearGradientValue::ResolveValuesAndCreateCopyIfNeeded 1510-1545 and
// ComputedCSSValue 1567-1578, CSSRadialGradientValue 2084-2131 and 2152-2163,
// CSSConicGradientValue 2281-2320 and 2339-2348).
//! Computed values of generated (gradient) images.
//!
//! Blink keeps the gradient's CSS value after ResolveValuesIfNeeded in the
//! StyleGeneratedImage and copies it with computed stop colors. Rechrom's
//! StyleGeneratedImage keeps the CSS value as parsed beside the resolved
//! gradient data, so the ResolveValuesIfNeeded substitutions read the
//! resolved numbers from that data here.
use style_parser::css_value::ValueRef;
use crate::{
    computed_style_utils as utils,
    css_values::{
        self as values, CSSConicGradientValue, CSSGradientColorStop, CSSLinearGradientValue,
        CSSRadialGradientValue, Value,
    },
};
use foundation::{CalculationValue, Length, LengthValueRange, PixelsAndPercent};
use layout_style::style::{
    computed_style::ComputedStyle,
    generated_gradient_image::{GeneratedGradientData, GradientLength, GradientStop, ResolvedGradientValue},
    style_image::StyleImage,
};
use style_model::css_primitive_value::UnitType;
use style_parser::css_value::CSSValuePayload;
use style_values::CSSValueID as V;

/// StyleGeneratedImage::ComputedCSSValue for a gradient; `None` when the image
/// is not a gradient or did not record its CSS value.
pub(crate) fn ValueForGeneratedImage(image: &StyleImage, style: &ComputedStyle) -> Option<ValueRef> {
    let gradient = ResolvedGradientValue(image)?;
    let source = gradient.SourceCSSValue()?.downcast_ref::<Value>()?;
    let zoom = style.EffectiveZoom();
    let payload = match (source.Payload(), gradient.Data()) {
        // css_gradient_value.cc:1510-1545, 1567-1578.
        (CSSValuePayload::kLinearGradientClass(source), GeneratedGradientData::Linear(data)) => {
            CSSValuePayload::kLinearGradientClass(CSSLinearGradientValue {
                prefixed: source.prefixed,
                angle: source
                    .angle
                    .as_ref()
                    .map(|angle| ResolveAngle(angle, data.angle_degrees.unwrap_or(180.0))),
                end_x: source.end_x,
                end_y: source.end_y,
                repeating: source.repeating,
                color_interpolation_space: source.color_interpolation_space,
                hue_interpolation_method: source.hue_interpolation_method,
                stops: ComputedStops(&source.stops, &data.stops, style, StopUnit::Length)?,
            })
        }
        // css_gradient_value.cc:2084-2131, 2152-2163.
        (CSSValuePayload::kRadialGradientClass(source), GeneratedGradientData::Radial(data)) => {
            CSSValuePayload::kRadialGradientClass(CSSRadialGradientValue {
                shape: source.shape,
                extent: source.extent,
                size_x: source.size_x.as_ref().map(|size| ResolveLength(size, data.radius_x, zoom)),
                size_y: source.size_y.as_ref().map(|size| ResolveLength(size, data.radius_y, zoom)),
                position_x: ResolvePosition(&source.position_x, data.center_x, zoom),
                position_y: ResolvePosition(&source.position_y, data.center_y, zoom),
                repeating: source.repeating,
                color_interpolation_space: source.color_interpolation_space,
                hue_interpolation_method: source.hue_interpolation_method,
                stops: ComputedStops(&source.stops, &data.stops, style, StopUnit::Length)?,
            })
        }
        // css_gradient_value.cc:2281-2320, 2339-2348.
        (CSSValuePayload::kConicGradientClass(source), GeneratedGradientData::Conic(data)) => {
            CSSValuePayload::kConicGradientClass(CSSConicGradientValue {
                angle: source.angle.as_ref().map(|angle| ResolveAngle(angle, data.angle_degrees)),
                position_x: ResolvePosition(&source.position_x, data.center_x, zoom),
                position_y: ResolvePosition(&source.position_y, data.center_y, zoom),
                repeating: source.repeating,
                color_interpolation_space: source.color_interpolation_space,
                hue_interpolation_method: source.hue_interpolation_method,
                stops: ComputedStops(&source.stops, &data.stops, style, StopUnit::Angle)?,
            })
        }
        _ => return None,
    };
    Some(Value::Shared(payload))
}

#[derive(Clone, Copy, PartialEq)]
enum StopUnit {
    Length,
    Angle,
}

// css_gradient_value.cc:467-479 AddComputedStops over the resolved stops
// (ResolveLength / ResolveAngle of each offset); GetComputedStopColor
// 443-465 serializes each color through ComputedStyleUtils::ValueForColor.
fn ComputedStops(
    source: &[CSSGradientColorStop],
    data: &[GradientStop],
    style: &ComputedStyle,
    unit: StopUnit,
) -> Option<Vec<CSSGradientColorStop>> {
    if source.len() != data.len() {
        return None;
    }
    let zoom = style.EffectiveZoom();
    Some(
        source
            .iter()
            .zip(data)
            .map(|(stop, resolved)| CSSGradientColorStop {
                color: stop
                    .color
                    .as_ref()
                    .map(|_| utils::CurrentColorOrValidColor(style, &resolved.color)),
                offset: stop.offset.as_ref().map(|offset| match unit {
                    StopUnit::Length => ResolveLength(
                        offset,
                        GradientLength {
                            percent: resolved.offset,
                            pixels: resolved.offset_length,
                        },
                        zoom,
                    ),
                    // Conic stop positions are fractions of a turn.
                    StopUnit::Angle => ResolveAngle(offset, resolved.offset * 360.0),
                }),
            })
            .collect(),
    )
}

// css_primitive_value.cc IsComputationallyIndependent for a numeric literal:
// non-lengths and viewport lengths are independent, as are absolute lengths.
fn IsComputationallyIndependent(unit: UnitType) -> bool {
    use UnitType::*;
    if (kViewportWidth as u8..=kDynamicViewportMax as u8).contains(&(unit as u8)) {
        return true;
    }
    match unit {
        kPixels | kCentimeters | kMillimeters | kInches | kPoints | kPicas
        | kQuarterMillimeters => true,
        kEms | kQuirkyEms | kExs | kRems | kRexs | kRchs | kRics | kChs | kIcs | kLhs | kRlhs | kCaps
        | kRcaps | kContainerWidth | kContainerHeight | kContainerInlineSize
        | kContainerBlockSize | kContainerMin | kContainerMax => false,
        _ => true,
    }
}

fn IsAngle(unit: UnitType) -> bool {
    matches!(
        unit,
        UnitType::kDegrees | UnitType::kRadians | UnitType::kGradians | UnitType::kTurns
    )
}

// css_gradient_value.cc:944-962 NeedsResolution.
fn NeedsResolution(value: &Value) -> bool {
    match value.Payload() {
        // In order to get rid of the "calc" prefix in expressions like
        // calc(50px) we need to consider math functions as needing resolution
        // unconditionally.
        CSSValuePayload::kMathFunctionClass(_) => true,
        // Computed values must be serialized in their canonical form.
        CSSValuePayload::kNumericLiteralClass(literal) => {
            IsAngle(literal.GetType()) || !IsComputationallyIndependent(literal.GetType())
        }
        _ => false,
    }
}

/// The resolved gradient length as the Length ConvertToLength produced
/// (zoomed pixels plus a percentage).
fn ToLength(resolved: GradientLength) -> Length {
    if resolved.percent == 0.0 {
        Length::Fixed(resolved.pixels)
    } else if resolved.pixels == 0.0 {
        Length::Percent(resolved.percent * 100.0)
    } else {
        Length::from_calculation_value(CalculationValue::new(
            PixelsAndPercent::new(
                resolved.pixels as f32,
                (resolved.percent * 100.0) as f32,
                true,
                true,
            ),
            LengthValueRange::kAll,
        ))
    }
}

// css_gradient_value.cc:964-975 ResolveLength.
fn ResolveLength(value: &ValueRef, resolved: GradientLength, zoom: f32) -> ValueRef {
    if !NeedsResolution(value) {
        return value.clone();
    }
    values::CreatePrimitiveFromLength(&ToLength(resolved), zoom)
}

// css_gradient_value.cc:977-1010 ResolveAngle. A percentage keeps its own
// value; every other angle is canonicalized to degrees.
fn ResolveAngle(value: &ValueRef, degrees: f64) -> ValueRef {
    if !NeedsResolution(value) {
        return value.clone();
    }
    values::numeric(degrees, UnitType::kDegrees)
}

// css_gradient_value.cc:1012-1069 ComputedPositionOrigin / ResolvePosition.
// `resolved` is the position the style builder already resolved from the
// same value (keywords and edge offsets included).
fn ResolvePosition(value: &ValueRef, resolved: GradientLength, zoom: f32) -> ValueRef {
    match value.Payload() {
        CSSValuePayload::kIdentifierClass(keyword) => match keyword.0 {
            V::kCenter | V::kLeft | V::kTop | V::kRight | V::kBottom => {
                values::numeric(resolved.percent * 100.0, UnitType::kPercentage)
            }
            _ => value.clone(),
        },
        CSSValuePayload::kValuePairClass(pair) => {
            let CSSValuePayload::kIdentifierClass(origin) = pair.first.Payload() else {
                return value.clone();
            };
            if !matches!(
                pair.second.Payload(),
                CSSValuePayload::kNumericLiteralClass(_) | CSSValuePayload::kMathFunctionClass(_)
            ) {
                return value.clone();
            }
            match origin.0 {
                V::kTop | V::kLeft => ResolveLength(&pair.second, resolved, zoom),
                V::kBottom | V::kRight => {
                    values::CreatePrimitiveFromLength(&ToLength(resolved), zoom)
                }
                _ => value.clone(),
            }
        }
        _ => ResolveLength(value, resolved, zoom),
    }
}
