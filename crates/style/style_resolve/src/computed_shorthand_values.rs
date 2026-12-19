// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/shorthands/shorthands_custom.cc
// (Background 525-532, Border 752-769, BorderBottom/Left/Right/Top,
// Font 3292-3298, FontVariant 3464-3471, FontSynthesis 3567-3574
// CSSValueFromComputedStyleInternal); core/css/properties/
// computed_style_utils.cc (ValuesForBackgroundShorthand 351-385 and its
// fill-layer helpers 260-331, ValueForFontStretchAsKeyword 1376-1414,
// ValueForFont 1523-1633, ValuesForShorthandProperty 4091-4104,
// ValuesForFontVariantProperty 4808-4865, ExpandNoneLigaturesValue,
// ValuesForFontSynthesisProperty 4867-4916).
//! The resolved values of the font, font-variant, font-synthesis, border,
//! border-<side> and background shorthands. Chromium's `nullptr` (a
//! shorthand that cannot represent its longhands) is
//! `ComputedStyleValueError::NoValue`, which getComputedStyle serializes as "".
use crate::{
    computed_style_utils as utils,
    css_value_from_computed_style::{
        CSSValueFromComputedStyleWithLayoutObject, ComputedStyleLayoutObject,
        ComputedStyleValueError, ComputedStyleValueOptions,
    },
    css_values::{self as values, Value},
};
use layout_style::style::{
    computed_style::ComputedStyle,
    computed_style_constants::{
        BackgroundEdgeOrigin, EFillAttachment, EFillBox, EFillRepeat, EFillSizeType,
    },
    fill_layer::{FillLayer, FillSize},
};
use std::rc::Rc;
use style_model::{css_primitive_value::UnitType, properties::css_property::CSSValuePhase};
use style_parser::css_value::CSSValuePayload;
use style_values::{CSSPropertyID as P, CSSValueID as V};

fn Ident(id: V) -> Rc<Value> {
    values::identifier(id)
}
fn SpaceList(items: Vec<Rc<Value>>) -> Rc<Value> {
    values::list(items, values::ListSeparator::Space)
}
fn IdentifierID(value: &Value) -> Option<V> {
    match value.Payload() {
        CSSValuePayload::kIdentifierClass(value) => Some(value.0),
        _ => None,
    }
}
fn IsIdentifier(value: &Value, id: V) -> bool {
    IdentifierID(value) == Some(id)
}

/// The shorthands this module serializes; `Ok(None)` for any other.
pub(crate) fn ShorthandValue(
    property: P,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Result<Option<Rc<Value>>, ComputedStyleValueError> {
    let longhand = |id: P| CSSValueFromComputedStyleWithLayoutObject(id, style, layout_object, options);
    Ok(Some(match property {
        P::kFont => ValueForFont(style, options, property)?,
        P::kFontVariant => ValuesForFontVariantProperty(property, &longhand)?,
        P::kFontSynthesis => ValuesForFontSynthesisProperty(property, &longhand)?,
        // BorderTop/Right/Bottom/Left: ValuesForShorthandProperty over
        // width, style, color.
        P::kBorderTop | P::kBorderRight | P::kBorderBottom | P::kBorderLeft => {
            let mut list = Vec::with_capacity(3);
            for &id in style_model::property_metadata::ShorthandFor(property) {
                list.push(longhand(id)?);
            }
            SpaceList(list)
        }
        // Border: border-top's value when every side's value is equivalent,
        // else nullptr.
        P::kBorder => {
            let top = ShorthandValue(P::kBorderTop, style, layout_object, options)?
                .expect("border-top shorthand");
            for side in [P::kBorderRight, P::kBorderBottom, P::kBorderLeft] {
                let value = ShorthandValue(side, style, layout_object, options)?
                    .expect("border side shorthand");
                if *value != *top {
                    return Err(ComputedStyleValueError::NoValue(property));
                }
            }
            top
        }
        P::kBackground => ValuesForBackgroundShorthand(style, options, &longhand)?,
        _ => return Ok(None),
    }))
}

// computed_style_utils.cc:1376-1414.
fn ValueForFontStretchAsKeyword(style: &ComputedStyle) -> Option<V> {
    // font_selection_types.h k*WidthValue.
    const KEYWORDS: [(f64, V); 9] = [
        (50.0, V::kUltraCondensed),
        (62.5, V::kExtraCondensed),
        (75.0, V::kCondensed),
        (87.5, V::kSemiCondensed),
        (100.0, V::kNormal),
        (112.5, V::kSemiExpanded),
        (125.0, V::kExpanded),
        (150.0, V::kExtraExpanded),
        (200.0, V::kUltraExpanded),
    ];
    let stretch = style.GetFontDescription().Stretch().ToFloat() as f64;
    KEYWORDS
        .iter()
        .find(|(value, _)| *value == stretch)
        .map(|&(_, id)| id)
}

fn AppendIfNotNormal(list: &mut Vec<Rc<Value>>, value: Rc<Value>) {
    if !IsIdentifier(&value, V::kNormal) {
        list.push(value);
    }
}

// computed_style_utils.cc:1523-1633 ValueForFont.
fn ValueForFont(
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    property: P,
) -> Result<Rc<Value>, ComputedStyleValueError> {
    let no_value = Err(ComputedStyleValueError::NoValue(property));
    let mut list = Vec::new();
    AppendIfNotNormal(&mut list, utils::ValueForFontStyle(style));

    // Non-initial font-variant subproperties (and the other font longhands
    // the shorthand resets) conflict with this serialization (cc:1538-1592;
    // FontLanguageOverride and CSSFontSizeAdjust are stable).
    let computed = |id: P| CSSValueFromComputedStyleWithLayoutObject(id, style, None, options);
    for id in [
        P::kFontVariantLigatures,
        P::kFontVariantNumeric,
        P::kFontVariantEastAsian,
        P::kFontFeatureSettings,
        P::kFontVariationSettings,
        P::kFontVariantAlternates,
        P::kFontLanguageOverride,
    ] {
        if !IsIdentifier(&*computed(id)?, V::kNormal) {
            return no_value;
        }
    }
    use font_engine::description::{FontVariantEmoji, FontVariantPosition, Kerning, OpticalSizing};
    let font = style.GetFontDescription();
    if font.GetKerning() != Kerning::kAutoKerning
        || font.FontOpticalSizing() != OpticalSizing::kAutoOpticalSizing
        || font.HasSizeAdjust()
        || font.VariantPosition() != FontVariantPosition::kNormalVariantPosition
        || font.VariantEmoji() != FontVariantEmoji::kNormalVariantEmoji
    {
        return no_value;
    }
    let Some(stretch) = ValueForFontStretchAsKeyword(style) else {
        return no_value;
    };

    let caps = utils::ValueForFontVariantCaps(style);
    if !IsIdentifier(&caps, V::kNormal) && !IsIdentifier(&caps, V::kSmallCaps) {
        return no_value;
    }
    AppendIfNotNormal(&mut list, caps);

    // kNormalWeightValue (font_selection_types.h).
    let weight = font.Weight().ToFloat() as f64;
    if weight != 400.0 {
        list.push(values::numeric(weight, UnitType::kNumber));
    }

    AppendIfNotNormal(&mut list, Ident(stretch));

    // ValueForLineHeight (cc:988-997) and ValueForFontSize (cc:1069-1073).
    let font_size = utils::ZoomAdjustedPixelValue(font.ComputedSize(), style);
    let line_height = style.LineHeight();
    if line_height.IsAuto() {
        list.push(font_size);
    } else {
        let line_height = utils::ZoomAdjustedPixelValue(
            foundation::FloatValueForLength(line_height, font.ComputedSize() as f32) as f64,
            style,
        );
        list.push(values::list(
            vec![font_size, line_height],
            values::ListSeparator::Slash,
        ));
    }

    list.push(utils::ValueForFontFamily(style));
    Ok(SpaceList(list))
}

// computed_style_utils.cc ExpandNoneLigaturesValue.
fn ExpandNoneLigaturesValue() -> Rc<Value> {
    SpaceList(vec![
        Ident(V::kNoCommonLigatures),
        Ident(V::kNoDiscretionaryLigatures),
        Ident(V::kNoHistoricalLigatures),
        Ident(V::kNoContextual),
    ])
}

// computed_style_utils.cc:4808-4865 ValuesForFontVariantProperty.
fn ValuesForFontVariantProperty(
    property: P,
    longhand: &dyn Fn(P) -> Result<Rc<Value>, ComputedStyleValueError>,
) -> Result<Rc<Value>, ComputedStyleValueError> {
    #[derive(PartialEq)]
    enum Case {
        AllNormal,
        NoneLigatures,
        ConcatenateNonNormal,
        EmptyString,
    }
    let longhands = style_model::property_metadata::ShorthandFor(property);
    let mut shorthand_case = Case::AllNormal;
    for &id in longhands {
        let value = longhand(id)?;
        if shorthand_case == Case::AllNormal
            && IsIdentifier(&value, V::kNone)
            && id == P::kFontVariantLigatures
        {
            shorthand_case = Case::NoneLigatures;
        } else if !IsIdentifier(&value, V::kNormal) {
            shorthand_case = if shorthand_case == Case::NoneLigatures {
                Case::EmptyString
            } else {
                Case::ConcatenateNonNormal
            };
            break;
        }
    }
    Ok(match shorthand_case {
        Case::AllNormal => Ident(V::kNormal),
        Case::NoneLigatures => Ident(V::kNone),
        Case::ConcatenateNonNormal => {
            let mut list = Vec::new();
            for &id in longhands {
                let value = longhand(id)?;
                if IsIdentifier(&value, V::kNone) {
                    list.push(ExpandNoneLigaturesValue());
                } else if !IsIdentifier(&value, V::kNormal) {
                    list.push(value);
                }
            }
            SpaceList(list)
        }
        Case::EmptyString => return Err(ComputedStyleValueError::NoValue(property)),
    })
}

// computed_style_utils.cc:4867-4916 ValuesForFontSynthesisProperty.
fn ValuesForFontSynthesisProperty(
    property: P,
    longhand: &dyn Fn(P) -> Result<Rc<Value>, ComputedStyleValueError>,
) -> Result<Rc<Value>, ComputedStyleValueError> {
    let mut list = Vec::new();
    for &id in style_model::property_metadata::ShorthandFor(property) {
        if !IsIdentifier(&*longhand(id)?, V::kAuto) {
            continue;
        }
        list.push(Ident(match id {
            P::kFontSynthesisWeight => V::kWeight,
            P::kFontSynthesisStyle => V::kStyle,
            P::kFontSynthesisSmallCaps => V::kSmallCaps,
            _ => continue,
        }));
    }
    Ok(if list.is_empty() {
        Ident(V::kNone)
    } else {
        SpaceList(list)
    })
}

// computed_style_utils.cc:351-385 ValuesForBackgroundShorthand.
fn ValuesForBackgroundShorthand(
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    longhand: &dyn Fn(P) -> Result<Rc<Value>, ComputedStyleValueError>,
) -> Result<Rc<Value>, ComputedStyleValueError> {
    let mut result = Vec::new();
    let mut current: *const FillLayer = style.BackgroundLayers();
    while let Some(layer) = unsafe { current.as_ref() } {
        let mut before_slash = Vec::new();
        if layer.Next().is_null() {
            // Color only for the final layer.
            before_slash.push(longhand(P::kBackgroundColor)?);
        }
        before_slash.push(FillImageValue(layer, style, options)?);
        before_slash.push(ValueForFillRepeat(layer));
        before_slash.push(Ident(match layer.Attachment() {
            EFillAttachment::kScroll => V::kScroll,
            EFillAttachment::kLocal => V::kLocal,
            EFillAttachment::kFixed => V::kFixed,
        }));
        before_slash.push(CreatePositionListForLayer(layer, style));
        let after_slash = SpaceList(vec![
            ValueForFillSize(&layer.Size(), style),
            FillBoxIdent(layer.Origin())?,
            FillBoxIdent(layer.Clip())?,
        ]);
        result.push(values::list(
            vec![SpaceList(before_slash), after_slash],
            values::ListSeparator::Slash,
        ));
        current = layer.Next();
    }
    Ok(values::list(result, values::ListSeparator::Comma))
}

/// The layer image's StyleImage::ComputedCSSValue, or `none`. Only url()
/// images cross into this value vocabulary; a generated image (gradient)
/// has no translated serialization here yet.
fn FillImageValue(
    layer: &FillLayer,
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
) -> Result<Rc<Value>, ComputedStyleValueError> {
    let Some(image) = (unsafe { layer.GetImage().as_ref() }) else {
        return Ok(Ident(V::kNone));
    };
    use layout_style::style::forward::CSSValuePhase as ImagePhase;
    let phase = if options.value_phase == CSSValuePhase::kResolvedValue {
        ImagePhase::kResolvedValue
    } else {
        ImagePhase::kComputedValue
    };
    let computed = image.ComputedCSSValue(style, options.allow_visited_style, phase);
    match unsafe { computed.as_ref() }.and_then(|value| value.AsImageValue()) {
        Some(value) => Ok(values::image_from_url_data(value.UrlData().clone())),
        None => Err(ComputedStyleValueError::UnsupportedProperty(P::kBackground)),
    }
}

// computed_style_utils.cc:324-331 ValueForFillRepeat.
pub(crate) fn ValueForFillRepeat(layer: &FillLayer) -> Rc<Value> {
    let axis = |repeat: EFillRepeat| {
        Ident(match repeat {
            EFillRepeat::kRepeatFill => V::kRepeat,
            EFillRepeat::kNoRepeatFill => V::kNoRepeat,
            EFillRepeat::kRoundFill => V::kRound,
            EFillRepeat::kSpaceFill => V::kSpace,
        })
    };
    let repeat = layer.Repeat();
    Rc::new(Value::new(CSSValuePayload::kRepeatStyleClass(
        values::CSSRepeatStyleValue {
            x: axis(repeat.x),
            y: axis(repeat.y),
        },
    )))
}

// computed_style_utils.cc:296-322 CreatePositionListForLayer for
// background-position.
pub(crate) fn CreatePositionListForLayer(layer: &FillLayer, style: &ComputedStyle) -> Rc<Value> {
    let x = if layer.IsBackgroundXOriginSet()
        && layer.BackgroundXOrigin() == BackgroundEdgeOrigin::kRight
    {
        layer.PositionX().SubtractFromOneHundredPercent()
    } else {
        layer.PositionX().clone()
    };
    let y = if layer.IsBackgroundYOriginSet()
        && layer.BackgroundYOrigin() == BackgroundEdgeOrigin::kBottom
    {
        layer.PositionY().SubtractFromOneHundredPercent()
    } else {
        layer.PositionY().clone()
    };
    SpaceList(vec![
        utils::ZoomAdjustedPixelValueForLength(&x, style),
        utils::ZoomAdjustedPixelValueForLength(&y, style),
    ])
}

// computed_style_utils.cc:260-283 ValueForFillSize.
pub(crate) fn ValueForFillSize(fill_size: &FillSize, style: &ComputedStyle) -> Rc<Value> {
    match fill_size.type_ {
        EFillSizeType::kContain => return Ident(V::kContain),
        EFillSizeType::kCover => return Ident(V::kCover),
        _ => {}
    }
    let width = fill_size.size.Width();
    let height = fill_size.size.Height();
    if width.IsAuto() && height.IsAuto() {
        return utils::ZoomAdjustedPixelValueForLength(width, style);
    }
    Rc::new(Value::new(CSSValuePayload::kValuePairClass(values::CSSValuePair {
        first: utils::ZoomAdjustedPixelValueForLength(width, style),
        second: utils::ZoomAdjustedPixelValueForLength(height, style),
        drop_identical: false,
    })))
}

// css_identifier_value_mappings.h CSSIdentifierValue(EFillBox).
pub(crate) fn FillBoxIdent(fill_box: EFillBox) -> Result<Rc<Value>, ComputedStyleValueError> {
    Ok(Ident(match fill_box {
        EFillBox::kBorder => V::kBorderBox,
        EFillBox::kPadding => V::kPaddingBox,
        EFillBox::kContent => V::kContentBox,
        EFillBox::kText => V::kText,
        EFillBox::kBorderArea => V::kBorderArea,
        EFillBox::kFillBox => V::kFillBox,
        EFillBox::kStrokeBox => V::kStrokeBox,
        EFillBox::kViewBox => V::kViewBox,
        EFillBox::kNoClip => V::kNoClip,
        // `border-area text` has no single keyword.
        EFillBox::kBorderAreaText => {
            return Err(ComputedStyleValueError::UnsupportedProperty(P::kBackground))
        }
    }))
}
