// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/longhands/longhands_custom.cc
// CSSValueFromComputedStyleInternal of BackdropFilter 917-923,
// BackgroundImage 1133-1141, BackgroundPositionX 1180-1188,
// BackgroundPositionY 1200-1208, BorderImageOutset 1452-1459,
// BorderImageRepeat 1477-1483, BorderImageSlice 1502-1509, BorderImageSource
// 1523-1533, BorderImageWidth 1552-1559, BoxShadow 2018-2025, Clip
// 2256-2274, ClipPath 2313-2341, ColorScheme 2505-2518, ContainIntrinsicWidth
// 2925-2932, ContainIntrinsicHeight 2934-2941, Content 3149-3156,
// CounterIncrement 3337-3344, CounterReset 3358-3365, CounterSet 3377-3384,
// Filter 4162-4168, ListStyleImage 6577-6587, ListStyleType 6632-6652,
// ObjectPosition 7261-7272,
// OffsetAnchor 7319-7325, OffsetDistance 7335-7342, OffsetPath 7344-7383,
// OffsetPosition 7407-7413, OffsetRotate 7415-7427, Quotes 8417-8436, Rotate
// 8592-8624 (CanonicalizeAxis 139-151), Scale 8721-8747, ScrollbarColor
// 8832-8848, ScrollbarGutter 8893-8920, TextShadow 10180-10187, Translate
// 10724-10750, WebkitBorderImage 11051-11058, WebkitBoxReflect 11192-11199,
// WebkitMaskBoxImageOutset/Repeat/Slice/Source/Width 11377-11450, MaskClip
// 11465-11477, MaskComposite 11495-11507, MaskImage 11524-11532, MaskMode
// 11546-11552, MaskOrigin 11571-11583, WebkitMaskPositionX/Y 11599-11632,
// MaskRepeat 11646-11652, MaskSize 11659-11666;
// shorthands/shorthands_custom.cc (BackgroundPosition 545-552, BorderImage
// 819-826, ContainIntrinsicSize 2054-2068, Offset 4476-4483,
// WebkitMaskBoxImage 6007-6014, Mask 6025-6032, MaskPosition 6048-6055);
// core/css/properties/computed_style_utils.cc (ValueForPosition 144-157,
// ValueForOffset 159-194, BackgroundImageOrMaskImage 242-258,
// AppendValuesForMaskClipAndOrigin 397-417, ValuesForMaskShorthand 456-524,
// BackgroundSizeOrMaskSize 285-294, BackgroundPositionOrMaskPosition 526-536,
// BackgroundPositionX/YOrWebkitMaskPositionX/Y 538-568, ValueForImageSlice
// 570-581, ValueForNinePieceImageSlice 583-620, ValueForBorderImageLength
// 622-630, ValueForNinePieceImageQuad 632-666, ValueForRepeatRule 668-679,
// ValueForNinePieceImageRepeat 681-696, ValueForNinePieceImage 698-730,
// ValueForReflection 732-748, ValueForQuoteType 3475-3487,
// CounterValueFromCounterData 3491-3505, ValueForContentData 3509-3555,
// ValueForCounterDirectives 3557-3588, ValueForShadowData 3856-3873,
// ValueForShadowList 3875-3890, ValueForFilter 3892-3997,
// ValueForIntrinsicLength 5000-5023); computed_style_utils.h
// ZoomAdjustedPixelValueOrAuto; core/css/css_border_image.cc
// CreateBorderImageValue 24-56; core/css/basic_shape_functions.cc
// (RaySizeToKeyword 75-89, ValueForLengthSize 386-392,
// BasicShapeRadiusToCSSValue 394-410, ValueForBasicShape 439-549).
//! Computed values of the visual-effect, image, transform-individual,
//! offset, generated-content, list and scrollbar longhands (and the
//! shorthands that read the same owners).
use style_parser::css_value::ValueRef;
use crate::{
    computed_animation_values::CustomIdent,
    computed_shorthand_values::{
        CreatePositionListForLayer, FillBoxIdent, ValueForFillRepeat, ValueForFillSize,
    },
    computed_style_utils as utils,
    css_value_from_computed_style::{
        CSSValueFromComputedStyleWithLayoutObject, ComputedStyleLayoutObject,
        ComputedStyleValueError, ComputedStyleValueOptions,
    },
    css_values::{self as values, Value},
};
use foundation::{AtomicString, Length, LengthPoint};
use layout_style::{
    css::css_reflection_direction::CSSReflectionDirection,
    style::{
        basic_shapes::{
            BasicShape, BasicShapeCircle, BasicShapeEllipse, BasicShapeInset,
            BasicShapePolygon, BasicShapeRadius, BasicShapeWithCenterAndRadii, RadiusType,
            ShapeType,
        },
        border_image_length::BorderImageLength,
        border_image_length_box::BorderImageLengthBox,
        clip_path_operation::{ClipPathOperation, OperationType as ClipPathType},
        computed_style::ComputedStyle,
        computed_style_constants::{
            BackgroundEdgeOrigin, CompositingOperator, CoordBox, EFillBox, EFillLayerType,
            EFillMaskMode, GeometryBox,
            OffsetRotationType, QuoteType,
        },
        content_data::{
            AltCounterContentData, AltTextContentData, ContentData, CounterContentData,
            ImageContentData, QuoteContentData, TextContentData,
        },
        fill_layer::FillLayer,
        filter_operation::{
            BasicColorMatrixFilterOperation, BasicComponentTransferFilterOperation,
            BlurFilterOperation, DropShadowFilterOperation, OperationType as FilterType,
            ReferenceFilterOperation,
        },
        filter_operations::FilterOperations,
        geometry_box_clip_path_operation::GeometryBoxClipPathOperation,
        nine_piece_image::{ENinePieceImageRule, NinePieceImage},
        offset_path_operation::{OffsetPathOperation, OperationType as OffsetPathType, ShapeOffsetPathOperation},
        reference_clip_path_operation::ReferenceClipPathOperation,
        shadow_data::{ShadowData, ShadowStyle},
        shadow_list::ShadowList,
        shape_clip_path_operation::ShapeClipPathOperation,
        style_image::StyleImage,
        style_intrinsic_length::StyleIntrinsicLength,
        style_path::StylePath,
        style_shape::StyleShape,
        style_ray::{RaySize, StyleRay},
    },
};
use style_model::{css_primitive_value::UnitType, properties::css_property::CSSValuePhase};
use style_parser::{
    css_basic_shape_values::{
        CSSBasicShapeCircleValue, CSSBasicShapeEllipseValue, CSSBasicShapeInsetValue,
        CSSBasicShapePolygonValue,
    },
    css_border_image_slice_value::{self as border_image_slice, CSSQuadValue, TypeForSerialization},
    css_ray_value::CSSRayValue,
    css_reflect_value,
    css_value::CSSValuePayload,
};
use style_values::{CSSPropertyID as P, CSSValueID as V};

type Computed = Result<ValueRef, ComputedStyleValueError>;

fn Ident(id: V) -> ValueRef {
    values::identifier(id)
}
fn SpaceList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Space)
}
fn CommaList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Comma)
}
fn SlashList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Slash)
}
fn Pair(first: ValueRef, second: ValueRef, drop_identical: bool) -> ValueRef {
    Value::Shared(CSSValuePayload::kValuePairClass(values::CSSValuePair {
        first,
        second,
        drop_identical,
    }))
}
fn Number(value: f64) -> ValueRef {
    values::numeric(value, UnitType::kNumber)
}
fn Degrees(value: f64) -> ValueRef {
    values::numeric(value, UnitType::kDegrees)
}
fn AtomicToString(value: &AtomicString) -> foundation::String {
    foundation::String::from_utf16(value.utf16_units().unwrap_or_default())
}
fn Unsupported(property: P) -> Computed {
    Err(ComputedStyleValueError::UnsupportedProperty(property))
}

/// The longhands (and same-owner shorthands) this module serializes; `None`
/// for any other property.
pub(crate) fn EffectValue(
    property: P,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Option<Computed> {
    let zoom = style.EffectiveZoom();
    Some(style_model::match_css_property!(property, {
        // longhands_custom.cc:2018-2025, 10180-10187.
        P::kBoxShadow => Ok(ValueForShadowList(unsafe { style.BoxShadow().as_ref() }, style, true)),
        P::kTextShadow => {
            Ok(ValueForShadowList(unsafe { style.TextShadow().as_ref() }, style, false))
        },
        // longhands_custom.cc:4162-4168, 917-923.
        P::kFilter => ValueForFilter(style, style.Filter(), property),
        P::kBackdropFilter => ValueForFilter(style, style.BackdropFilter(), property),
        // longhands_custom.cc:1133-1141, 11524-11532.
        P::kBackgroundImage => {
            BackgroundImageOrMaskImage(style, options, style.BackgroundLayers(), property)
        },
        P::kMaskImage => BackgroundImageOrMaskImage(style, options, style.MaskLayers(), property),
        // longhands_custom.cc:1180-1208, 11599-11632.
        P::kBackgroundPositionX => Ok(PositionXOrY(style, style.BackgroundLayers(), true)),
        P::kBackgroundPositionY => Ok(PositionXOrY(style, style.BackgroundLayers(), false)),
        P::kWebkitMaskPositionX => Ok(PositionXOrY(style, style.MaskLayers(), true)),
        P::kWebkitMaskPositionY => Ok(PositionXOrY(style, style.MaskLayers(), false)),
        // shorthands_custom.cc:545-552, 6048-6055;
        // computed_style_utils.cc:526-536 BackgroundPositionOrMaskPosition.
        P::kBackgroundPosition | P::kMaskPosition => {
            let layers = if property == P::kBackgroundPosition {
                style.BackgroundLayers()
            } else {
                style.MaskLayers()
            };
            Ok(CommaList(
                Layers(layers).map(|layer| CreatePositionListForLayer(layer, style)).collect(),
            ))
        },
        // longhands_custom.cc:11465-11477, 11571-11583.
        P::kMaskClip | P::kMaskOrigin => {
            let mut list = Vec::new();
            for layer in Layers(style.MaskLayers()) {
                let fill_box = if property == P::kMaskClip {
                    layer.Clip()
                } else {
                    layer.Origin()
                };
                match FillBoxIdent(fill_box) {
                    Ok(value) => list.push(value),
                    Err(_) => return Some(Unsupported(property)),
                }
            }
            Ok(CommaList(list))
        },
        // longhands_custom.cc:11495-11507.
        P::kMaskComposite => Ok(CommaList(
            Layers(style.MaskLayers())
                .map(|layer| Ident(CompositingOperatorID(layer.CompositingOperator())))
                .collect(),
        )),
        // longhands_custom.cc:11546-11552; computed_style_utils.cc:343-349.
        P::kMaskMode => Ok(CommaList(
            Layers(style.MaskLayers())
                .map(|layer| {
                    Ident(match layer.MaskMode() {
                        EFillMaskMode::kAlpha => V::kAlpha,
                        EFillMaskMode::kLuminance => V::kLuminance,
                        EFillMaskMode::kMatchSource => V::kMatchSource,
                    })
                })
                .collect(),
        )),
        // longhands_custom.cc:11646-11652; computed_style_utils.cc:333-341.
        P::kMaskRepeat => Ok(CommaList(Layers(style.MaskLayers()).map(ValueForFillRepeat).collect())),
        // longhands_custom.cc:11659-11666; computed_style_utils.cc:285-294.
        P::kMaskSize => Ok(CommaList(
            Layers(style.MaskLayers())
                .map(|layer| ValueForFillSize(&layer.Size(), style))
                .collect(),
        )),
        // shorthands_custom.cc:6025-6032 (Mask).
        P::kMask => ValuesForMaskShorthand(style, options),
        // longhands_custom.cc:1452-1559.
        P::kBorderImageOutset => Ok(ValueForNinePieceImageQuad(style.BorderImage().Outset(), style)),
        P::kBorderImageRepeat => Ok(ValueForNinePieceImageRepeat(style.BorderImage())),
        P::kBorderImageSlice => Ok(ValueForNinePieceImageSlice(style.BorderImage(), zoom)),
        P::kBorderImageSource => ComputedImage(style.BorderImageSource(), style, options, property),
        P::kBorderImageWidth => {
            Ok(ValueForNinePieceImageQuad(style.BorderImage().BorderSlices(), style))
        },
        // longhands_custom.cc:11051-11058; shorthands_custom.cc:819-826.
        P::kWebkitBorderImage | P::kBorderImage => {
            ValueForNinePieceImage(style.BorderImage(), style, options, property)
        },
        // longhands_custom.cc:11377-11450.
        P::kWebkitMaskBoxImageOutset => {
            Ok(ValueForNinePieceImageQuad(style.MaskBoxImage().Outset(), style))
        },
        P::kWebkitMaskBoxImageRepeat => Ok(ValueForNinePieceImageRepeat(style.MaskBoxImage())),
        P::kWebkitMaskBoxImageSlice => Ok(ValueForNinePieceImageSlice(style.MaskBoxImage(), zoom)),
        P::kWebkitMaskBoxImageSource => {
            ComputedImage(style.MaskBoxImageSource(), style, options, property)
        },
        P::kWebkitMaskBoxImageWidth => {
            Ok(ValueForNinePieceImageQuad(style.MaskBoxImage().BorderSlices(), style))
        },
        // shorthands_custom.cc:6007-6014.
        P::kWebkitMaskBoxImage => {
            ValueForNinePieceImage(style.MaskBoxImage(), style, options, property)
        },
        // longhands_custom.cc:11192-11199; computed_style_utils.cc:732-748.
        P::kWebkitBoxReflect => match unsafe { style.BoxReflect().as_ref() } {
            None => Ok(Ident(V::kNone)),
            Some(reflection) => {
                let direction = Ident(match reflection.Direction() {
                    CSSReflectionDirection::kReflectionBelow => V::kBelow,
                    CSSReflectionDirection::kReflectionAbove => V::kAbove,
                    CSSReflectionDirection::kReflectionLeft => V::kLeft,
                    CSSReflectionDirection::kReflectionRight => V::kRight,
                });
                let offset = values::CreatePrimitiveFromLength(reflection.Offset(), zoom);
                match ValueForNinePieceImage(reflection.Mask(), style, options, property) {
                    Ok(mask) => Ok(css_reflect_value::reflect(direction, offset, Some(mask))),
                    Err(error) => Err(error),
                }
            }
        },
        // longhands_custom.cc:2256-2274; computed_style_utils.h
        // ZoomAdjustedPixelValueOrAuto.
        P::kClip => {
            if style.HasAutoClip() {
                Ok(Ident(V::kAuto))
            } else {
                let clip = style.Clip();
                let side = |length: &Length| {
                    if length.IsAuto() {
                        Ident(V::kAuto)
                    } else {
                        utils::ZoomAdjustedPixelValue(length.Pixels(), style)
                    }
                };
                Ok(Value::Shared(CSSValuePayload::kQuadClass(CSSQuadValue {
                    sides: [
                        side(clip.Top()),
                        side(clip.Right()),
                        side(clip.Bottom()),
                        side(clip.Left()),
                    ],
                    serialization_type: TypeForSerialization::kSerializeAsRect,
                })))
            }
        },
        // longhands_custom.cc:2313-2341.
        P::kClipPath => ValueForClipPath(style, property),
        // longhands_custom.cc:10724-10750.
        P::kTranslate => Ok(match unsafe { style.Translate().as_ref() } {
            None => Ident(V::kNone),
            Some(translate) => {
                let x = translate.XLength();
                let y = translate.YLength();
                let z = translate.Z();
                let mut list = vec![utils::ZoomAdjustedPixelValueForLength(x, style)];
                if !y.IsZero() || y.HasPercent() || z != 0.0 {
                    list.push(utils::ZoomAdjustedPixelValueForLength(y, style));
                }
                if z != 0.0 {
                    list.push(utils::ZoomAdjustedPixelValue(z, style));
                }
                SpaceList(list)
            }
        }),
        // longhands_custom.cc:8592-8624, CanonicalizeAxis 139-151.
        P::kRotate => Ok(match unsafe { style.Rotate().as_ref() } {
            None => Ident(V::kNone),
            Some(rotate) => {
                let (mut x, mut y, mut z) = (rotate.X(), rotate.Y(), rotate.Z());
                let mut angle = rotate.Angle();
                let canonicalized = if x < 0.0 && y == 0.0 && z == 0.0 {
                    x = 1.0;
                    true
                } else if x == 0.0 && y < 0.0 && z == 0.0 {
                    y = 1.0;
                    true
                } else if x == 0.0 && y == 0.0 && z < 0.0 {
                    z = 1.0;
                    true
                } else {
                    false
                };
                if canonicalized {
                    angle = -angle;
                }
                let mut list = Vec::new();
                if x != 0.0 || y != 0.0 || z != 1.0 {
                    list.push(Value::Shared(CSSValuePayload::kAxisClass(
                        values::CSSAxisValue::new(vec![Number(x), Number(y), Number(z)]),
                    )));
                }
                list.push(Degrees(angle));
                SpaceList(list)
            }
        }),
        // longhands_custom.cc:8721-8747.
        P::kScale => Ok(match unsafe { style.Scale().as_ref() } {
            None => Ident(V::kNone),
            Some(scale) => {
                let mut list = vec![Number(scale.X())];
                if scale.Z() == 1.0 {
                    if scale.X() != scale.Y() {
                        list.push(Number(scale.Y()));
                    }
                } else {
                    list.push(Number(scale.Y()));
                    list.push(Number(scale.Z()));
                }
                SpaceList(list)
            }
        }),
        // longhands_custom.cc:7261-7272. ObjectPosition always has two coordinates.
        P::kObjectPosition => Ok(PositionPair(style.ObjectPosition(), style)),
        // longhands_custom.cc:7319-7325, 7407-7413.
        P::kOffsetAnchor => Ok(ValueForPosition(style.OffsetAnchor(), style)),
        P::kOffsetPosition => Ok(ValueForPosition(style.OffsetPosition(), style)),
        // longhands_custom.cc:7335-7342.
        P::kOffsetDistance => Ok(utils::ZoomAdjustedPixelValueForLength(style.OffsetDistance(), style)),
        // longhands_custom.cc:7344-7383.
        P::kOffsetPath => ValueForOffsetPath(style, property),
        // longhands_custom.cc:7415-7427.
        P::kOffsetRotate => {
            let rotation = style.OffsetRotate();
            let mut list = Vec::new();
            if rotation.r#type == OffsetRotationType::kAuto {
                list.push(Ident(V::kAuto));
            }
            list.push(Degrees(rotation.angle as f64));
            Ok(SpaceList(list))
        },
        // shorthands_custom.cc:4476-4483; computed_style_utils.cc:159-194.
        P::kOffset => ValueForOffset(style, layout_object, options),
        // longhands_custom.cc:3149-3156; computed_style_utils.cc:3509-3555.
        P::kContent => ValueForContentData(style, options, property),
        // longhands_custom.cc:8417-8436.
        P::kQuotes => Ok({
            let quotes = style.Quotes();
            if quotes.IsNull() {
                Ident(V::kAuto)
            } else if quotes.size() != 0 {
                let mut list = Vec::new();
                for index in 0..quotes.size() {
                    list.push(values::string(quotes.GetOpenQuote(index)));
                    list.push(values::string(quotes.GetCloseQuote(index)));
                }
                SpaceList(list)
            } else {
                Ident(V::kNone)
            }
        }),
        // longhands_custom.cc:3337-3384; computed_style_utils.cc:3557-3588.
        P::kCounterIncrement => Ok(ValueForCounterDirectives(style.CounterIncrementList())),
        P::kCounterReset => Ok(ValueForCounterDirectives(style.CounterResetList())),
        P::kCounterSet => Ok(ValueForCounterDirectives(style.CounterSetList())),
        // longhands_custom.cc:6632-6652. symbols() needs CSSSymbolsValue,
        // which has no translated value class yet.
        P::kListStyleType => match unsafe { style.ListStyleType().Get().as_ref() } {
            None => Ok(Ident(V::kNone)),
            Some(list_style_type) if list_style_type.IsString() => {
                Ok(values::string(AtomicToString(list_style_type.GetStringValue())))
            }
            Some(list_style_type) if list_style_type.IsSymbolsFunction() => Unsupported(property),
            Some(list_style_type) => Ok(CustomIdent(list_style_type.GetCounterStyleName())),
        },
        // longhands_custom.cc:6577-6587.
        P::kListStyleImage => ComputedImage(style.ListStyleImage().Get(), style, options, property),
        // longhands_custom.cc:2505-2518.
        P::kColorScheme => Ok({
            let schemes = style.ColorScheme();
            if schemes.is_empty() {
                Ident(V::kNormal)
            } else {
                SpaceList(schemes.iter().map(CustomIdent).collect())
            }
        }),
        // longhands_custom.cc:8832-8848.
        P::kScrollbarColor => Ok(match unsafe { style.UsedScrollbarColor().as_ref() } {
            None => Ident(V::kAuto),
            Some(color) => SpaceList(vec![
                utils::CurrentColorOrValidColor(style, &color.GetThumbColor()),
                utils::CurrentColorOrValidColor(style, &color.GetTrackColor()),
            ]),
        }),
        // longhands_custom.cc:8893-8920 (kScrollbarGutterAuto = 0,
        // kScrollbarGutterStable = 1, kScrollbarGutterBothEdges = 2).
        P::kScrollbarGutter => Ok({
            let gutter = style.ScrollbarGutter();
            if gutter == 0 {
                Ident(V::kAuto)
            } else {
                debug_assert!(gutter & 1 != 0);
                let stable = Ident(V::kStable);
                if gutter & 2 == 0 {
                    stable
                } else {
                    SpaceList(vec![stable, Ident(V::kBothEdges)])
                }
            }
        }),
        // longhands_custom.cc:2925-2941.
        P::kContainIntrinsicWidth => Ok(ValueForIntrinsicLength(style, style.ContainIntrinsicWidth())),
        P::kContainIntrinsicHeight => {
            Ok(ValueForIntrinsicLength(style, style.ContainIntrinsicHeight()))
        },
        // shorthands_custom.cc:2054-2068.
        P::kContainIntrinsicSize => {
            let width = ValueForIntrinsicLength(style, style.ContainIntrinsicWidth());
            if style.ContainIntrinsicWidth() != style.ContainIntrinsicHeight() {
                Ok(SpaceList(vec![
                    width,
                    ValueForIntrinsicLength(style, style.ContainIntrinsicHeight()),
                ]))
            } else {
                Ok(width)
            }
        },
        _ => return None,
    }))
}

/// The FillLayer chain from its first layer (`for (; curr_layer; curr_layer =
/// curr_layer->Next())`).
fn Layers(first: &FillLayer) -> impl Iterator<Item = &FillLayer> {
    let mut current: *const FillLayer = first;
    std::iter::from_fn(move || {
        let layer = unsafe { current.as_ref() }?;
        current = layer.Next();
        Some(layer)
    })
}

/// StyleImage::ComputedCSSValue, or `none` for a null image: url() images
/// and gradients (StyleGeneratedImage::ComputedCSSValue,
/// style_generated_image.cc:60-71).
pub(crate) fn ComputedImage(
    image: *mut StyleImage,
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    property: P,
) -> Computed {
    let Some(image) = (unsafe { image.as_ref() }) else {
        return Ok(Ident(V::kNone));
    };
    if image.IsGeneratedImage() {
        return crate::computed_gradient_values::ValueForGeneratedImage(image, style)
            .ok_or(ComputedStyleValueError::UnsupportedProperty(property));
    }
    use layout_style::style::forward::CSSValuePhase as ImagePhase;
    let phase = if options.value_phase == CSSValuePhase::kResolvedValue {
        ImagePhase::kResolvedValue
    } else {
        ImagePhase::kComputedValue
    };
    let computed = image.ComputedCSSValue(style, options.allow_visited_style, phase);
    match unsafe { computed.as_ref() }.and_then(|value| value.AsImageValue()) {
        Some(value) => Ok(values::image_from_url_data(value.UrlData().clone())),
        None => Unsupported(property),
    }
}

// computed_style_utils.cc:242-258 BackgroundImageOrMaskImage.
fn BackgroundImageOrMaskImage(
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    layers: &FillLayer,
    property: P,
) -> Computed {
    let mut list = Vec::new();
    for layer in Layers(layers) {
        list.push(ComputedImage(layer.GetImage(), style, options, property)?);
    }
    Ok(CommaList(list))
}

// computed_style_utils.cc:538-568
// BackgroundPositionXOrWebkitMaskPositionX / ...YOrWebkitMaskPositionY.
fn PositionXOrY(style: &ComputedStyle, layers: &FillLayer, x: bool) -> ValueRef {
    CommaList(
        Layers(layers)
            .map(|layer| {
                let (from_edge, far_edge) = if x {
                    (layer.PositionX(), layer.BackgroundXOrigin() == BackgroundEdgeOrigin::kRight)
                } else {
                    (layer.PositionY(), layer.BackgroundYOrigin() == BackgroundEdgeOrigin::kBottom)
                };
                if far_edge {
                    utils::ZoomAdjustedPixelValueForLength(
                        &from_edge.SubtractFromOneHundredPercent(),
                        style,
                    )
                } else {
                    utils::ZoomAdjustedPixelValueForLength(from_edge, style)
                }
            })
            .collect(),
    )
}

// computed_style_utils.cc:397-417 AppendValuesForMaskClipAndOrigin.
fn AppendValuesForMaskClipAndOrigin(
    result_list: &mut Vec<ValueRef>,
    origin: EFillBox,
    clip: EFillBox,
) -> Result<(), ComputedStyleValueError> {
    if origin == clip {
        // If both values are border-box, omit everything as it is the
        // default.
        if origin == EFillBox::kBorder {
            return Ok(());
        }
        // If the values are the same, only emit one value. Note that
        // mask-origin does not support no-clip.
        result_list.push(FillBoxIdent(origin)?);
    } else if origin == EFillBox::kBorder && clip == EFillBox::kNoClip {
        // Mask-origin does not support no-clip, so mask-origin can be
        // omitted if it is the default.
        result_list.push(FillBoxIdent(clip)?);
    } else {
        result_list.push(FillBoxIdent(origin)?);
        result_list.push(FillBoxIdent(clip)?);
    }
    Ok(())
}

// computed_style_utils.cc:456-524 ValuesForMaskShorthand: per layer, the
// non-initial components in canonical <mask-layer> order, or `none`.
fn ValuesForMaskShorthand(style: &ComputedStyle, options: ComputedStyleValueOptions) -> Computed {
    let mask = EFillLayerType::kMask;
    let initial_size = FillLayer::InitialFillSize(mask);
    let mut result = Vec::new();
    for layer in Layers(style.MaskLayers()) {
        let mut list = Vec::new();
        // <mask-reference>
        if !layer.GetImage().is_null() {
            list.push(ComputedImage(layer.GetImage(), style, options, P::kMask)?);
        }
        // <position> [ / <bg-size> ]?
        let size = layer.Size();
        if *layer.PositionX() != FillLayer::InitialFillPositionX(mask)
            || *layer.PositionY() != FillLayer::InitialFillPositionY(mask)
            || size != initial_size
        {
            let mut position_size_list = vec![CreatePositionListForLayer(layer, style)];
            if size != initial_size {
                position_size_list.push(ValueForFillSize(&size, style));
            }
            list.push(SlashList(position_size_list));
        }
        // <repeat-style>
        if *layer.Repeat() != FillLayer::InitialFillRepeat(mask) {
            list.push(ValueForFillRepeat(layer));
        }
        // <geometry-box> [ <geometry-box> | no-clip ]
        AppendValuesForMaskClipAndOrigin(&mut list, layer.Origin(), layer.Clip())
            .map_err(|_| ComputedStyleValueError::UnsupportedProperty(P::kMask))?;
        // <compositing-operator>
        if layer.CompositingOperator() != FillLayer::InitialFillCompositingOperator(mask) {
            list.push(Ident(CompositingOperatorID(layer.CompositingOperator())));
        }
        // <masking-mode>
        if layer.MaskMode() != FillLayer::InitialFillMaskMode(mask) {
            list.push(Ident(match layer.MaskMode() {
                EFillMaskMode::kAlpha => V::kAlpha,
                EFillMaskMode::kLuminance => V::kLuminance,
                EFillMaskMode::kMatchSource => V::kMatchSource,
            }));
        }
        result.push(if list.is_empty() {
            Ident(V::kNone)
        } else {
            SpaceList(list)
        });
    }
    Ok(CommaList(result))
}

// css_identifier_value_mappings.h CSSIdentifierValue(CompositingOperator).
fn CompositingOperatorID(operator: CompositingOperator) -> V {
    use CompositingOperator as C;
    match operator {
        C::kAdd => V::kAdd,
        C::kSubtract => V::kSubtract,
        C::kIntersect => V::kIntersect,
        C::kExclude => V::kExclude,
        C::kClear => V::kClear,
        C::kCopy => V::kCopy,
        C::kSourceOver => V::kSourceOver,
        C::kSourceIn => V::kSourceIn,
        C::kSourceOut => V::kSourceOut,
        C::kSourceAtop => V::kSourceAtop,
        C::kDestinationOver => V::kDestinationOver,
        C::kDestinationIn => V::kDestinationIn,
        C::kDestinationOut => V::kDestinationOut,
        C::kDestinationAtop => V::kDestinationAtop,
        C::kXOR => V::kXor,
        C::kPlusLighter => V::kPlusLighter,
    }
}

// computed_style_utils.cc:3856-3873 ValueForShadowData.
fn ValueForShadowData(shadow: &ShadowData, style: &ComputedStyle, use_spread: bool) -> ValueRef {
    Value::Shared(CSSValuePayload::kShadowClass(values::CSSShadowValue {
        x: utils::ZoomAdjustedPixelValue(shadow.X(), style),
        y: utils::ZoomAdjustedPixelValue(shadow.Y(), style),
        blur: Some(utils::ZoomAdjustedPixelValue(shadow.BlurValue(), style)),
        spread: use_spread.then(|| utils::ZoomAdjustedPixelValue(shadow.Spread(), style)),
        style: (shadow.Style() != ShadowStyle::kNormal).then(|| Ident(V::kInset)),
        color: Some(utils::CurrentColorOrValidColor(style, shadow.GetColor())),
    }))
}

// computed_style_utils.cc:3875-3890 ValueForShadowList.
fn ValueForShadowList(list: Option<&ShadowList>, style: &ComputedStyle, use_spread: bool) -> ValueRef {
    match list {
        None => Ident(V::kNone),
        Some(list) => CommaList(
            list.Shadows()
                .iter()
                .map(|shadow| ValueForShadowData(shadow, style, use_spread))
                .collect(),
        ),
    }
}

// computed_style_utils.cc:3892-3997 ValueForFilter. Each arm casts to the
// class GetType() names (the source's To<...FilterOperation>).
fn ValueForFilter(style: &ComputedStyle, filters: &FilterOperations, property: P) -> Computed {
    if filters.size() == 0 {
        return Ok(Ident(V::kNone));
    }
    let mut list = Vec::new();
    for index in 0..filters.size() {
        let Some(operation) = (unsafe { filters.at(index).as_ref() }) else {
            continue;
        };
        let pointer = operation as *const _ as *const u8;
        let color_matrix = || unsafe { &*(pointer as *const BasicColorMatrixFilterOperation) }.Amount();
        let component = || unsafe { &*(pointer as *const BasicComponentTransferFilterOperation) }.Amount();
        let function = |id: V, argument: ValueRef| values::function(id, vec![argument]);
        list.push(match operation.GetType() {
            FilterType::kReference => {
                let reference = unsafe { &*(pointer as *const ReferenceFilterOperation) };
                values::uri(reference.Url().clone())
            }
            FilterType::kGrayscale => function(V::kGrayscale, Number(color_matrix())),
            FilterType::kSepia => function(V::kSepia, Number(color_matrix())),
            FilterType::kSaturate => function(V::kSaturate, Number(color_matrix())),
            FilterType::kHueRotate => function(V::kHueRotate, Degrees(color_matrix())),
            FilterType::kInvert => function(V::kInvert, Number(component())),
            FilterType::kOpacity => function(V::kOpacity, Number(component())),
            FilterType::kBrightness => function(V::kBrightness, Number(component())),
            FilterType::kContrast => function(V::kContrast, Number(component())),
            FilterType::kBlur => {
                let blur = unsafe { &*(pointer as *const BlurFilterOperation) };
                function(
                    V::kBlur,
                    utils::ZoomAdjustedPixelValue(blur.StdDeviation().Pixels(), style),
                )
            }
            // The computed style looks like a text shadow (no spread or
            // inset style).
            FilterType::kDropShadow => {
                let drop_shadow = unsafe { &*(pointer as *const DropShadowFilterOperation) };
                function(V::kDropShadow, ValueForShadowData(drop_shadow.Shadow(), style, false))
            }
            // NOTREACHED for the SVG-only operation types.
            _ => return Unsupported(property),
        });
    }
    Ok(SpaceList(list))
}

// computed_style_utils.cc:570-581 ValueForImageSlice.
fn ValueForImageSlice(slice: &Length, zoom: f32) -> ValueRef {
    if slice.IsCalculated() {
        values::CreatePrimitiveFromLength(slice, zoom)
    } else if slice.IsPercent() {
        values::numeric(slice.PercentValue() as f64, UnitType::kPercentage)
    } else {
        Number(slice.Pixels() as f64)
    }
}

/// The four sides with Blink's shared-pointer de-duplication (top, right,
/// bottom, left), from computed_style_utils.cc:589-614 / 641-663.
fn DeduplicatedQuad<T: PartialEq>(
    top: &T,
    right: &T,
    bottom: &T,
    left: &T,
    value: impl Fn(&T) -> ValueRef,
) -> [ValueRef; 4] {
    let top_value = value(top);
    if right == top && bottom == top && left == top {
        return [top_value.clone(), top_value.clone(), top_value.clone(), top_value];
    }
    let right_value = value(right);
    if bottom == top && right == left {
        return [top_value.clone(), right_value.clone(), top_value, right_value];
    }
    let bottom_value = value(bottom);
    let left_value = if left == right {
        right_value.clone()
    } else {
        value(left)
    };
    [top_value, right_value, bottom_value, left_value]
}

// computed_style_utils.cc:583-620 ValueForNinePieceImageSlice.
fn ValueForNinePieceImageSlice(image: &NinePieceImage, zoom: f32) -> ValueRef {
    let slices = image.ImageSlices();
    let sides = DeduplicatedQuad(slices.Top(), slices.Right(), slices.Bottom(), slices.Left(), |side| {
        ValueForImageSlice(side, zoom)
    });
    border_image_slice::slice(border_image_slice::quad(sides), image.Fill())
}

// computed_style_utils.cc:622-630 ValueForBorderImageLength.
fn ValueForBorderImageLength(length: &BorderImageLength, style: &ComputedStyle) -> ValueRef {
    if length.IsNumber() {
        Number(length.Number())
    } else {
        Value::Create(length.length(), style.EffectiveZoom())
    }
}

// computed_style_utils.cc:632-666 ValueForNinePieceImageQuad.
fn ValueForNinePieceImageQuad(quad: &BorderImageLengthBox, style: &ComputedStyle) -> ValueRef {
    border_image_slice::quad(DeduplicatedQuad(
        quad.Top(),
        quad.Right(),
        quad.Bottom(),
        quad.Left(),
        |side| ValueForBorderImageLength(side, style),
    ))
}

// computed_style_utils.cc:668-696 ValueForRepeatRule /
// ValueForNinePieceImageRepeat.
fn ValueForNinePieceImageRepeat(image: &NinePieceImage) -> ValueRef {
    let rule = |rule: ENinePieceImageRule| {
        Ident(match rule {
            ENinePieceImageRule::kRepeatImageRule => V::kRepeat,
            ENinePieceImageRule::kRoundImageRule => V::kRound,
            ENinePieceImageRule::kSpaceImageRule => V::kSpace,
            ENinePieceImageRule::kStretchImageRule => V::kStretch,
        })
    };
    Pair(rule(image.HorizontalRule()), rule(image.VerticalRule()), true)
}

// computed_style_utils.cc:698-730 ValueForNinePieceImage over
// css_border_image.cc:24-56 CreateBorderImageValue.
fn ValueForNinePieceImage(
    image: &NinePieceImage,
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    property: P,
) -> Computed {
    if !image.HasImage() {
        return Ok(Ident(V::kNone));
    }
    let mut list = Vec::new();
    if !image.GetImage().is_null() {
        list.push(ComputedImage(image.GetImage(), style, options, property)?);
    }
    // Border slices and outset are always present, so the slice, width and
    // outset serialize slash-separated.
    list.push(SlashList(vec![
        ValueForNinePieceImageSlice(image, style.EffectiveZoom()),
        ValueForNinePieceImageQuad(image.BorderSlices(), style),
        ValueForNinePieceImageQuad(image.Outset(), style),
    ]));
    list.push(ValueForNinePieceImageRepeat(image));
    Ok(SpaceList(list))
}

// computed_style_utils.cc:144-157 ValueForPosition.
fn ValueForPosition(position: &LengthPoint, style: &ComputedStyle) -> ValueRef {
    if position.X().IsAuto() {
        return Ident(V::kAuto);
    }
    if position.X().IsNone() {
        return Ident(V::kNormal);
    }
    PositionPair(position, style)
}

// CSSValuePair::kKeepIdenticalValues, including the initial 50% 50%.
fn PositionPair(position: &LengthPoint, style: &ComputedStyle) -> ValueRef {
    Pair(
        utils::ZoomAdjustedPixelValueForLength(position.X(), style),
        utils::ZoomAdjustedPixelValueForLength(position.Y(), style),
        false,
    )
}

// computed_style_utils.cc:159-194 ValueForOffset.
fn ValueForOffset(
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Computed {
    let mut list = Vec::new();
    let position = ValueForPosition(style.OffsetPosition(), style);
    let position_id = match position.Payload() {
        CSSValuePayload::kIdentifierClass(id) => Some(id.0),
        _ => None,
    };
    if position_id.is_none_or(|id| id == V::kAuto) {
        list.push(position);
    } else {
        debug_assert_eq!(position_id, Some(V::kNormal));
    }
    for longhand in [P::kOffsetPath, P::kOffsetDistance, P::kOffsetRotate] {
        list.push(CSSValueFromComputedStyleWithLayoutObject(longhand, style, layout_object, options)?);
    }
    let anchor = ValueForPosition(style.OffsetAnchor(), style);
    if matches!(anchor.Payload(), CSSValuePayload::kIdentifierClass(_)) {
        Ok(SpaceList(list))
    } else {
        // A slash before the anchor.
        Ok(SlashList(vec![SpaceList(list), anchor]))
    }
}

// css_identifier_value_mappings.h CSSIdentifierValue(GeometryBox).
fn GeometryBoxID(geometry_box: GeometryBox) -> Option<V> {
    Some(match geometry_box {
        GeometryBox::kBorderBox => V::kBorderBox,
        GeometryBox::kPaddingBox => V::kPaddingBox,
        GeometryBox::kContentBox => V::kContentBox,
        GeometryBox::kMarginBox => V::kMarginBox,
        GeometryBox::kFillBox => V::kFillBox,
        GeometryBox::kStrokeBox => V::kStrokeBox,
        GeometryBox::kViewBox => V::kViewBox,
        // Internal (-webkit-mask) box with no keyword.
        GeometryBox::kHalfBorderBox => return None,
    })
}

// css_identifier_value_mappings.h CSSIdentifierValue(CoordBox).
fn CoordBoxID(coord_box: CoordBox) -> V {
    match coord_box {
        CoordBox::kContentBox => V::kContentBox,
        CoordBox::kPaddingBox => V::kPaddingBox,
        CoordBox::kBorderBox => V::kBorderBox,
        CoordBox::kFillBox => V::kFillBox,
        CoordBox::kStrokeBox => V::kStrokeBox,
        CoordBox::kViewBox => V::kViewBox,
    }
}

// longhands_custom.cc:2313-2341 ClipPath::CSSValueFromComputedStyleInternal.
fn ValueForClipPath(style: &ComputedStyle, property: P) -> Computed {
    let Some(operation) = style.ClipPath() else {
        return Ok(Ident(V::kNone));
    };
    let operation: &dyn ClipPathOperation = unsafe { &*operation };
    let pointer = operation as *const dyn ClipPathOperation as *const u8;
    match operation.GetType() {
        ClipPathType::kGeometryBox => {
            let operation = unsafe { &*(pointer as *const GeometryBoxClipPathOperation) };
            match GeometryBoxID(operation.GetGeometryBox()) {
                Some(id) => Ok(SpaceList(vec![Ident(id)])),
                None => Unsupported(property),
            }
        }
        ClipPathType::kShape => {
            let operation = unsafe { &*(pointer as *const ShapeClipPathOperation) };
            let mut list = vec![ValueForBasicShape(style, operation.GetBasicShape(), property)?];
            let geometry_box = operation.GetGeometryBox();
            if geometry_box != GeometryBox::kBorderBox {
                match GeometryBoxID(geometry_box) {
                    Some(id) => list.push(Ident(id)),
                    None => return Unsupported(property),
                }
            }
            Ok(SpaceList(list))
        }
        ClipPathType::kReference => {
            let operation = unsafe { &*(pointer as *const ReferenceClipPathOperation) };
            Ok(values::uri(operation.Url().clone()))
        }
    }
}

// longhands_custom.cc:7344-7383 OffsetPath::CSSValueFromComputedStyleInternal.
// ReferenceOffsetPathOperation (url()) has no translated class yet.
fn ValueForOffsetPath(style: &ComputedStyle, property: P) -> Computed {
    let Some(operation) = style.OffsetPath().GetNonNull() else {
        return Ok(Ident(V::kNone));
    };
    let operation: &dyn OffsetPathOperation = unsafe { operation.as_ref() };
    match operation.GetType() {
        OffsetPathType::kShape => {
            let shape = unsafe {
                &*(operation as *const dyn OffsetPathOperation as *const ShapeOffsetPathOperation)
            };
            let mut list = vec![ValueForBasicShape(style, shape.GetBasicShape(), property)?];
            let coord_box = operation.GetCoordBox();
            if coord_box != CoordBox::kBorderBox {
                list.push(Ident(CoordBoxID(coord_box)));
            }
            Ok(SpaceList(list))
        }
        OffsetPathType::kCoordBox => Ok(SpaceList(vec![Ident(CoordBoxID(operation.GetCoordBox()))])),
        OffsetPathType::kReference => Unsupported(property),
    }
}

// basic_shape_functions.cc:386-392 ValueForLengthSize.
fn ValueForLengthSize(size: &foundation::LengthSize, zoom: f32) -> [ValueRef; 2] {
    [Value::Create(size.Width(), zoom), Value::Create(size.Height(), zoom)]
}

// basic_shape_functions.cc:394-410 BasicShapeRadiusToCSSValue.
fn BasicShapeRadiusToCSSValue(radius: &BasicShapeRadius, zoom: f32) -> ValueRef {
    match radius.GetType() {
        RadiusType::kValue => Value::Create(radius.Value(), zoom),
        RadiusType::kClosestSide => Ident(V::kClosestSide),
        RadiusType::kFarthestSide => Ident(V::kFarthestSide),
        RadiusType::kClosestCorner => Ident(V::kClosestCorner),
        RadiusType::kFarthestCorner => Ident(V::kFarthestCorner),
    }
}

// basic_shape_functions.cc:439-549 ValueForBasicShape.
fn ValueForBasicShape(style: &ComputedStyle, shape: &dyn BasicShape, _property: P) -> Computed {
    let zoom = style.EffectiveZoom();
    let pointer = shape as *const dyn BasicShape as *const u8;
    let center = |center: &LengthPoint| {
        (Value::Create(center.X(), zoom), Value::Create(center.Y(), zoom))
    };
    Ok(Value::Shared(match shape.GetType() {
        ShapeType::kStyleRayType => {
            use style_model::css_registry::{CSSValueFamily, CSS_REGISTRY};
            if !const { CSS_REGISTRY.HasValueFamily(CSSValueFamily::Ray) } {
                return Unsupported(_property);
            }
            let ray = unsafe { &*(pointer as *const StyleRay) };
            // basic_shape_functions.cc:75-89 RaySizeToKeyword.
            let size = Ident(match ray.Size() {
                RaySize::kClosestSide => V::kClosestSide,
                RaySize::kClosestCorner => V::kClosestCorner,
                RaySize::kFarthestSide => V::kFarthestSide,
                RaySize::kFarthestCorner => V::kFarthestCorner,
                RaySize::kSides => V::kSides,
            });
            CSSValuePayload::kRayClass(CSSRayValue {
                angle: Degrees(ray.Angle() as f64),
                size,
                contain: ray.Contain().then(|| Ident(V::kContain)),
                center: ray.HasExplicitCenter().then(|| center(ray.Center())),
            }.into())
        }
        ShapeType::kBasicShapeCircleType => {
            let circle = unsafe { &*(pointer as *const BasicShapeCircle) };
            let (center_x, center_y) = if circle.HasExplicitCenter() {
                let (x, y) = center(circle.Center());
                (Some(x), Some(y))
            } else {
                (None, None)
            };
            CSSValuePayload::kBasicShapeCircleClass(CSSBasicShapeCircleValue {
                center_x,
                center_y,
                radius: Some(BasicShapeRadiusToCSSValue(circle.Radius(), zoom)),
            }.into())
        }
        ShapeType::kBasicShapeEllipseType => {
            let ellipse = unsafe { &*(pointer as *const BasicShapeEllipse) };
            let (center_x, center_y) = if ellipse.HasExplicitCenter() {
                let (x, y) = center(ellipse.Center());
                (Some(x), Some(y))
            } else {
                (None, None)
            };
            CSSValuePayload::kBasicShapeEllipseClass(CSSBasicShapeEllipseValue {
                center_x,
                center_y,
                radius_x: Some(BasicShapeRadiusToCSSValue(ellipse.RadiusX(), zoom)),
                radius_y: Some(BasicShapeRadiusToCSSValue(ellipse.RadiusY(), zoom)),
            }.into())
        }
        ShapeType::kBasicShapePolygonType => {
            let polygon = unsafe { &*(pointer as *const BasicShapePolygon) };
            CSSValuePayload::kBasicShapePolygonClass(CSSBasicShapePolygonValue {
                wind_rule: polygon.GetWindRule(),
                rounding_radius: polygon
                    .HasRoundingRadius()
                    .then(|| values::CreatePrimitiveFromLength(polygon.RoundingRadius(), zoom)),
                coordinates: polygon
                    .Values()
                    .iter()
                    .map(|value| values::CreatePrimitiveFromLength(value, zoom))
                    .collect(),
            }.into())
        }
        ShapeType::kBasicShapeInsetType => {
            let inset = unsafe { &*(pointer as *const BasicShapeInset) };
            let [tl, tr, br, bl] = [
                inset.TopLeftRadius(),
                inset.TopRightRadius(),
                inset.BottomRightRadius(),
                inset.BottomLeftRadius(),
            ]
            .map(|radius| ValueForLengthSize(radius, zoom));
            CSSValuePayload::kBasicShapeInsetClass(CSSBasicShapeInsetValue {
                sides: [inset.Top(), inset.Right(), inset.Bottom(), inset.Left()]
                    .map(|side| values::CreatePrimitiveFromLength(side, zoom)),
                radii: Some(Box::new_in([tl, tr, br, bl], Default::default())),
            }.into())
        }
        // basic_shape_functions.cc:461-476.
        ShapeType::kStylePathType => {
            let path = unsafe { &*(pointer as *const StylePath) };
            return Ok(crate::computed_path_values::ValueForStylePath(path));
        }
        ShapeType::kStyleShapeType => {
            let shape = unsafe { &*(pointer as *const StyleShape) };
            return Ok(crate::computed_path_values::ValueForStyleShape(shape, style));
        }
    }))
}

// computed_style_utils.cc:3475-3487 ValueForQuoteType.
fn ValueForQuoteType(quote: QuoteType) -> V {
    match quote {
        QuoteType::kNoOpen => V::kNoOpenQuote,
        QuoteType::kNoClose => V::kNoCloseQuote,
        QuoteType::kClose => V::kCloseQuote,
        QuoteType::kOpen => V::kOpenQuote,
    }
}

// computed_style_utils.cc:3491-3505 CounterValueFromCounterData. A
// symbols() counter style needs CSSSymbolsValue (not translated).
fn CounterValueFromCounterData(counter: &CounterContentData, property: P) -> Computed {
    if !counter.GetSymbolsCounterStyle().is_null() {
        return Unsupported(property);
    }
    Ok(Value::Shared(CSSValuePayload::kCounterContentClass(
        values::CSSCounterContentValue {
            identifier: CustomIdent(counter.Identifier()),
            list_style: CustomIdent(counter.ListStyle()),
            separator: AtomicToString(counter.Separator()),
        },
    )))
}

// computed_style_utils.cc:3509-3555 ValueForContentData. Each arm casts to
// the ContentData class its Is*() names (the source's To<...ContentData>).
fn ValueForContentData(
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    property: P,
) -> Computed {
    if style.ContentPreventsBoxGeneration() {
        return Ok(Ident(V::kNone));
    }
    if style.ContentBehavesAsNormal() {
        return Ok(Ident(V::kNormal));
    }
    let mut list = Vec::new();
    // Alternative text after a forward slash following the last item.
    let mut alt_list = Vec::new();
    let mut current = style.GetContentData();
    while let Some(pointer) = current {
        let data: &dyn ContentData = unsafe { &*pointer };
        let thin = pointer as *const u8;
        if data.IsAltCounter() {
            let counter = unsafe { &*(thin as *const AltCounterContentData) }.Counter();
            alt_list.push(CounterValueFromCounterData(counter, property)?);
        } else if data.IsCounter() {
            let counter = unsafe { &*(thin as *const CounterContentData) };
            list.push(CounterValueFromCounterData(counter, property)?);
        } else if data.IsImage() {
            let image = unsafe { &*(thin as *const ImageContentData) }.GetImage();
            debug_assert!(!image.is_null());
            list.push(ComputedImage(image, style, options, property)?);
        } else if data.IsText() {
            let text = unsafe { &*(thin as *const TextContentData) }.GetText();
            list.push(values::string(text.clone()));
        } else if data.IsQuote() {
            let quote = unsafe { &*(thin as *const QuoteContentData) }.Quote();
            list.push(Ident(ValueForQuoteType(quote)));
        } else if data.IsAltText() {
            let text = unsafe { &*(thin as *const AltTextContentData) }.GetText();
            alt_list.push(values::string(text));
        } else {
            unreachable!("NOTREACHED: content data class");
        }
        current = data.Next();
    }
    debug_assert!(!list.is_empty());
    let mut outer = vec![SpaceList(list)];
    if !alt_list.is_empty() {
        outer.push(SpaceList(alt_list));
    }
    Ok(SlashList(outer))
}

// computed_style_utils.cc:3557-3588 ValueForCounterDirectives.
fn ValueForCounterDirectives(
    list: *mut layout_style::style::counter_directives::CounterPropertyList,
) -> ValueRef {
    match unsafe { list.as_ref() } {
        Some(list) if !list.is_empty() => SpaceList(
            list.iter()
                .map(|entry| {
                    values::counter(
                        CustomIdent(&entry.name),
                        entry.value.map(|value| values::numeric(value as f64, UnitType::kInteger)),
                        entry.is_reversed,
                    )
                })
                .collect(),
        ),
        _ => Ident(V::kNone),
    }
}

// computed_style_utils.cc:5000-5023 ValueForIntrinsicLength.
fn ValueForIntrinsicLength(style: &ComputedStyle, intrinsic_length: &StyleIntrinsicLength) -> ValueRef {
    if intrinsic_length.IsNoOp() {
        return Ident(V::kNone);
    }
    let length_value = match intrinsic_length.GetLength() {
        Some(length) => utils::ZoomAdjustedPixelValueForLength(length, style),
        None => Ident(V::kNone),
    };
    if !intrinsic_length.HasAuto() {
        return length_value;
    }
    SpaceList(vec![Ident(V::kAuto), length_value])
}
