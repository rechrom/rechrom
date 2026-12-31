// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Canonical auto/caret/visited colors and color-scheme application.
#![allow(non_snake_case)]
use super::*;
use foundation::{AtomicString, MakeGarbageCollected, Vector};
use layout_style::css::{
    color_scheme_flags::{ColorSchemeFlag as F, ColorSchemeFlags},
    style_auto_color::StyleAutoColor,
    style_caret_color::StyleCaretColor,
    style_color::{UnresolvedColorFunction, UnresolvedColorMix, UnresolvedRelativeColor},
};
use layout_style::style::color_scheme::mojom::blink::{ColorScheme, PreferredColorScheme};
use CSSPropertyID::*;
/// Real page/style-engine settings. The defaults are Chromium's initial page
/// flags and force-dark setting; media supplies the preferred scheme separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorSchemeSettings {
    pub page_color_schemes: ColorSchemeFlags,
    pub force_dark: bool,
}
pub(super) fn IsColorUIProperty(id: CSSPropertyID) -> bool {
    matches!(
        id,
        kAccentColor
            | kCaretColor
            | kColorScheme
            | kInternalVisitedCaretColor
            | kInternalVisitedOutlineColor
            | kInternalVisitedBorderTopColor
            | kInternalVisitedBorderRightColor
            | kInternalVisitedBorderBottomColor
            | kInternalVisitedBorderLeftColor
    )
}
// style_builder_converter.cc:3012-3019,3026-3069. Resolve light-dark()
// at every nesting level using the element's computed color scheme. Only
// the outer color function converts a legacy result to sRGB.
fn ResolveLightDark(mut value: &Value, scheme: ColorScheme) -> &Value {
    while let CSSValuePayload::kLightDarkValuePairClass(pair) = value.Payload() {
        let pair = pair.AsValuePair();
        value = if scheme == ColorScheme::kLight {
            pair.first.as_ref()
        } else {
            pair.second.as_ref()
        };
    }
    value
}

pub(super) fn ConvertStyleColorValue(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    value: &Value,
) -> std::result::Result<StyleColor, LonghandApplicationError> {
    let scheme = b.UsedColorScheme();
    let value = ResolveLightDark(value, scheme);
    let result = ResolveColorValueImpl(id, value, scheme)?;
    if (value.IsRelativeColorValue() || value.IsColorMixValue()) && result.IsAbsoluteColor() {
        let color = result.GetColor();
        if Color::IsLegacyColorSpace(color.GetColorSpace()) {
            return Ok(StyleColor::from_color(color.ConvertToColorSpace(foundation::ColorSpace::kSRGB)));
        }
    }
    Ok(result)
}

// core/css/style_color.cc:57-93. The parser has already restricted a
// channel to numbers, percentages, hue angles or the origin's identifiers.
// Keep calc() as an expression for the converted origin's EvaluationInput.
fn ResolveColorChannel(
    id: CSSPropertyID,
    value: &Value,
) -> std::result::Result<
    Option<std::sync::Arc<foundation::CalculationValue>>,
    LonghandApplicationError,
> {
    use foundation::{
        CalculationExpressionNode, CalculationValue, LengthValueRange, PixelsAndPercent,
    };
    use layout_style::css::{
        css_math_expression_node::MathError,
        css_primitive_value::ConversionToCanonicalUnitsScaleFactor,
    };
    use style_model::css_color_channel_keywords::CSSValueIDToColorChannelKeyword;
    let range = LengthValueRange::kAll;
    let expression = match value.Payload() {
        CSSValuePayload::kIdentifierClass(keyword) if keyword.0 == CSSValueID::kNone => {
            return Ok(None)
        }
        CSSValuePayload::kIdentifierClass(keyword) => {
            std::sync::Arc::new(CalculationExpressionNode::ColorChannelKeyword(
                CSSValueIDToColorChannelKeyword(keyword.0),
            ))
        }
        CSSValuePayload::kNumericLiteralClass(literal) => {
            let number = literal.DoubleValue();
            let components = match literal.GetType() {
                UnitType::kPercentage => PixelsAndPercent::new(0., number as f32, false, true),
                UnitType::kNumber => PixelsAndPercent::from_pixels(number as f32),
                angle => PixelsAndPercent::from_pixels(
                    (number * ConversionToCanonicalUnitsScaleFactor(angle)) as f32,
                ),
            };
            return Ok(Some(CalculationValue::new(components, range)));
        }
        CSSValuePayload::kMathFunctionClass(math) => math
            .expression
            .ToCalculationExpression(&mut |_, _| Err(MathError::MissingLengthContext))
            .map_err(|_| LonghandApplicationError::InvalidValue(id))?,
        _ => return Err(LonghandApplicationError::InvalidValue(id)),
    };
    Ok(Some(CalculationValue::CreateSimplified(expression, range)))
}

fn ResolveColorValueImpl(
    id: CSSPropertyID,
    value: &Value,
    scheme: ColorScheme,
) -> std::result::Result<StyleColor, LonghandApplicationError> {
    match value.Payload() {
        CSSValuePayload::kColorClass(color) => Ok(StyleColor::from_color(color.0)),
        CSSValuePayload::kIdentifierClass(i) if i.0 == CSSValueID::kCurrentcolor => {
            Ok(StyleColor::CurrentColor())
        }
        CSSValuePayload::kIdentifierClass(i) => crate::css_values::NamedColor(i.0)
            .map(StyleColor::from_color)
            .ok_or(LonghandApplicationError::Unsupported(id)),
        CSSValuePayload::kRelativeColorClass(relative) => {
            // style_builder_converter.cc:2954-2974. Resolve absolute
            // origins now and retain currentColor dependencies for use.
            let origin = ResolveColorValueImpl(
                id,
                ResolveLightDark(&relative.origin_color, scheme),
                scheme,
            )?;
            let [a, b, c] = &relative.channels;
            let unresolved = UnresolvedRelativeColor::new(
                &origin,
                relative.color_interpolation_space,
                [
                    ResolveColorChannel(id, a)?,
                    ResolveColorChannel(id, b)?,
                    ResolveColorChannel(id, c)?,
                ],
                relative
                    .alpha
                    .as_ref()
                    .map(|a| ResolveColorChannel(id, a))
                    .transpose()?,
            );
            if origin.IsAbsoluteColor() {
                return Ok(StyleColor::from_color(
                    unresolved.Resolve(&Color::default()),
                ));
            }
            Ok(StyleColor::from_function(MakeGarbageCollected(
                UnresolvedColorFunction::RelativeColor(unresolved),
            )))
        }
        CSSValuePayload::kColorMixClass(mix) => {
            // style_builder_converter.cc:2927-2951. Resolve absolute operands
            // once at computed-value time. Preserve currentColor dependencies.
            let first = ResolveColorValueImpl(id, ResolveLightDark(&mix.color1, scheme), scheme)?;
            let second = ResolveColorValueImpl(id, ResolveLightDark(&mix.color2, scheme), scheme)?;
            let (amount, alpha) = mix
                .NormalizePercentages()
                .ok_or(LonghandApplicationError::InvalidValue(id))?;
            let unresolved = UnresolvedColorMix::new(
                mix.color_interpolation_space,
                mix.hue_interpolation_method,
                &first,
                &second,
                amount,
                alpha,
            );
            if first.IsAbsoluteColor() && second.IsAbsoluteColor() {
                return Ok(StyleColor::from_color(unresolved.Resolve(&Color::default())));
            }
            Ok(StyleColor::from_function(MakeGarbageCollected(
                UnresolvedColorFunction::ColorMix(unresolved),
            )))
        }
        _ => Err(LonghandApplicationError::Unsupported(id)),
    }
}
// cpp: style_builder_converter.cc:3072-3082.
fn AutoColor(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
) -> std::result::Result<StyleAutoColor, LonghandApplicationError> {
    if matches!(v.Payload(), CSSValuePayload::kIdentifierClass(i) if i.0 == CSSValueID::kAuto) {
        Ok(StyleAutoColor::AutoColor())
    } else {
        Ok(StyleAutoColor::new(ConvertStyleColorValue(id, b, v)?))
    }
}
// cpp: style_builder_converter.cc:3084-3096. The stable single value sets the
// caret fill; its separate text color stays AutoColor.
fn CaretColor(
    id: CSSPropertyID,
    b: &ComputedStyleBuilder,
    v: &Value,
) -> std::result::Result<StyleCaretColor, LonghandApplicationError> {
    if let CSSValuePayload::kValueListClass(list) = v.Payload() {
        if list.values.len() != 2 {
            return Err(LonghandApplicationError::InvalidValue(id));
        }
        return Ok(StyleCaretColor::new(
            AutoColor(id, b, &list.values[0])?,
            AutoColor(id, b, &list.values[1])?,
        ));
    }
    Ok(StyleCaretColor::new(
        AutoColor(id, b, v)?,
        StyleAutoColor::AutoColor(),
    ))
}
// cpp: style_builder_converter.cc:3856-3889 ExtractColorSchemes.
fn ExtractColorSchemes(
    id: CSSPropertyID,
    v: &Value,
) -> std::result::Result<(ColorSchemeFlags, Vector<AtomicString>), LonghandApplicationError> {
    let CSSValuePayload::kValueListClass(list) = v.Payload() else {
        return Err(LonghandApplicationError::InvalidValue(id));
    };
    let mut flags = F::kNormal as u8;
    let mut schemes = Vector::new();
    for item in &list.values {
        match item.Payload() {
            CSSValuePayload::kCustomIdentClass(value) => schemes.push(value.name.clone()),
            CSSValuePayload::kIdentifierClass(value) => {
                schemes.push(AtomicString::from_str(
                    crate::css_value_keywords::GetCSSValueName(value.0),
                ));
                flags |= match value.0 {
                    CSSValueID::kDark => F::kDark as u8,
                    CSSValueID::kLight => F::kLight as u8,
                    CSSValueID::kOnly => F::kOnly as u8,
                    _ => 0,
                };
            }
            _ => return Err(LonghandApplicationError::InvalidValue(id)),
        }
    }
    Ok((flags, schemes))
}
// cpp: generated longhands.cc Apply*; custom ColorScheme:2526-2575.
pub(super) fn Apply(
    id: CSSPropertyID,
    b: &mut ComputedStyleBuilder,
    parent: Option<&ComputedStyle>,
    v: &Value,
    media: &MediaValuesCachedData,
    settings: ColorSchemeSettings,
) -> Result {
    let inherit = v.IsInheritedValue() || v.IsUnsetValue() && CSSProperty::Get(id).IsInherited();
    let initial = v.IsInitialValue()
        || v.IsUnsetValue() && !CSSProperty::Get(id).IsInherited()
        || inherit && parent.is_none();
    let inherited = inherit && !initial;
    if inherited && v.IsInheritedValue() {
        b.SetHasExplicitInheritance();
        parent.unwrap().SetChildHasExplicitInheritance();
    }
    match id {
        kAccentColor => {
            let color = if initial {
                StyleAutoColor::AutoColor()
            } else if inherited {
                parent.unwrap().AccentColor().clone()
            } else {
                AutoColor(id, b, v)?
            };
            b.SetAccentColorOwned(color);
        }
        kCaretColor | kInternalVisitedCaretColor => {
            let color = if initial {
                StyleCaretColor::default()
            } else if inherited {
                parent.unwrap().CaretColor().clone()
            } else {
                CaretColor(id, b, v)?
            };
            if id == kCaretColor {
                b.SetCaretColorOwned(color);
            } else {
                b.SetInternalVisitedCaretColorOwned(color);
            }
        }
        kColorScheme => {
            if inherited {
                let p = parent.unwrap();
                b.SetColorScheme(p.ColorScheme());
                b.SetDarkColorScheme(p.DarkColorScheme());
                b.SetColorSchemeForced(p.ColorSchemeForced());
            } else {
                let normal = initial
                    || matches!(v.Payload(), CSSValuePayload::kIdentifierClass(i) if i.0 == CSSValueID::kNormal);
                let (flags, schemes) = if normal {
                    (settings.page_color_schemes, Vector::new())
                } else {
                    ExtractColorSchemes(id, v)?
                };
                b.SetColorSchemeOwned(schemes);
                let preferred = match media.preferred_color_scheme {
                    crate::media_queries::PreferredColorScheme::kDark => {
                        PreferredColorScheme::kDark
                    }
                    crate::media_queries::PreferredColorScheme::kLight => {
                        PreferredColorScheme::kLight
                    }
                };
                b.SetUsedColorScheme(flags, preferred, settings.force_dark);
            }
        }
        kInternalVisitedOutlineColor
        | kInternalVisitedBorderTopColor
        | kInternalVisitedBorderRightColor
        | kInternalVisitedBorderBottomColor
        | kInternalVisitedBorderLeftColor => {
            let color = if initial {
                StyleColor::CurrentColor()
            } else if inherited {
                let p = parent.unwrap();
                match id {
                    kInternalVisitedOutlineColor => p.OutlineColor(),
                    kInternalVisitedBorderTopColor => p.BorderTopColor(),
                    kInternalVisitedBorderRightColor => p.BorderRightColor(),
                    kInternalVisitedBorderBottomColor => p.BorderBottomColor(),
                    _ => p.BorderLeftColor(),
                }
                .clone()
            } else {
                ConvertStyleColorValue(id, b, v)?
            };
            match id {
                kInternalVisitedOutlineColor => b.SetInternalVisitedOutlineColorOwned(color),
                kInternalVisitedBorderTopColor => b.SetInternalVisitedBorderTopColorOwned(color),
                kInternalVisitedBorderRightColor => {
                    b.SetInternalVisitedBorderRightColorOwned(color)
                }
                kInternalVisitedBorderBottomColor => {
                    b.SetInternalVisitedBorderBottomColorOwned(color)
                }
                _ => b.SetInternalVisitedBorderLeftColorOwned(color),
            }
        }
        _ => return Err(LonghandApplicationError::Unsupported(id)),
    }
    Ok(())
}
