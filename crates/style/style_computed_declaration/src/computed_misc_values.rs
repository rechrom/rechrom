// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/longhands/longhands_custom.cc
// CSSValueFromComputedStyleInternal of AspectRatio 891-915, BackgroundBlendMode
// 978-989, BoxDecorationBreak 1998-2007, ColumnSpan 2801-2809, ColumnWidth
// 2811-2820, ColumnHeight 2822-2831, Contain 2888-2923, ContainerName 2943-2959, ContainerType
// 2967-2992, Cursor 3465-3488, ImageOrientation 5338-5347, OutlineStyle
// 7554-7563, Perspective 8275-8284, PerspectiveOrigin 8300-8327,
// ScrollPaddingBottom/Left/Right/Top 9050-9084, ScrollSnapAlign 9110-9117,
// ScrollSnapType 9161-9168, TabSize 9711-9722, TextDecorationSkipInk
// 9929-9936, TextOverflow 10155-10161, TextRendering 10163-10169,
// TouchAction 10454-10460, TransformOrigin 10515-10542, TransformStyle
// 10544-10553, WebkitFontSmoothing 11216-11222, WebkitRtlOrdering
// 11728-11736, WillChange 12482-12488; core/css/properties/
// computed_style_utils.cc (ValueForTextDecorationSkipInk 2445-2459,
// ValueForTextOverflow 2479-2490, TouchActionFlagsToCSSValue 2492-2524,
// ValueForWillChange 2526-2546, ValueForScrollSnapType 3999-4012,
// ValueForScrollSnapAlign 4014-4021).
//! Computed values of the longhands whose CSSValueFromComputedStyleInternal
//! reads a single ComputedStyle field through a small typed projection.
use style_parser::css_value::ValueRef;
use crate::{
    computed_animation_values::CustomIdent,
    computed_style_utils as utils,
    css_value_from_computed_style::{
        ComputedStyleLayoutObject, ComputedStyleValueError, ComputedStyleValueOptions,
    },
    css_values::{self as values, Value},
};
use foundation::{BlendMode, RespectImageOrientationEnum, TouchAction};
use layout_style::style::{
    computed_style::ComputedStyle,
    computed_style_constants::{Containment, EContainerType},
    fill_layer::FillLayer,
    scroll_snap_data::cc::{SnapAlignment, SnapAxis, SnapStrictness},
    text_overflow_data::TextOverflowType,
};
use style_model::{css_primitive_value::UnitType, properties::css_property::CSSValuePhase};
use style_parser::css_value::CSSValuePayload;
use style_values::{
    CSSPropertyID as P, CSSValueID as V, EAspectRatioType, EBorderStyle, EBoxDecorationBreak,
    ECursor, EColumnSpan, EOrder, ETextDecorationSkipInk, ETransformStyle3D,
};

fn Ident(id: V) -> ValueRef {
    values::identifier(id)
}
fn SpaceList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Space)
}
fn CommaList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Comma)
}
fn Pair(first: ValueRef, second: ValueRef, drop_identical: bool) -> ValueRef {
    Value::Shared(CSSValuePayload::kValuePairClass(values::CSSValuePair {
        first,
        second,
        drop_identical,
    }))
}

/// The longhands this module serializes; `None` for any other property.
pub(crate) fn MiscValue(
    property: P,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Option<Result<ValueRef, ComputedStyleValueError>> {
    let resolved = options.value_phase == CSSValuePhase::kResolvedValue;
    Some(Ok(style_model::match_css_property!(property, {
        // longhands_custom.cc:9050-9084.
        P::kScrollPaddingTop => utils::ZoomAdjustedPixelValueForLength(style.ScrollPaddingTop(), style),
        P::kScrollPaddingRight => {
            utils::ZoomAdjustedPixelValueForLength(style.ScrollPaddingRight(), style)
        },
        P::kScrollPaddingBottom => {
            utils::ZoomAdjustedPixelValueForLength(style.ScrollPaddingBottom(), style)
        },
        P::kScrollPaddingLeft => {
            utils::ZoomAdjustedPixelValueForLength(style.ScrollPaddingLeft(), style)
        },
        // computed_style_utils.cc:3999-4012 ValueForScrollSnapType.
        P::kScrollSnapType => {
            let snap_type = style.GetScrollSnapType();
            if snap_type.is_none {
                Ident(V::kNone)
            } else {
                let axis = Ident(match snap_type.axis {
                    SnapAxis::kBoth => V::kBoth,
                    SnapAxis::kX => V::kX,
                    SnapAxis::kY => V::kY,
                    SnapAxis::kBlock => V::kBlock,
                    SnapAxis::kInline => V::kInline,
                    SnapAxis::kPair => V::kPair,
                });
                match snap_type.strictness {
                    SnapStrictness::kProximity => axis,
                    SnapStrictness::kMandatory => Pair(axis, Ident(V::kMandatory), true),
                }
            }
        },
        // computed_style_utils.cc:4014-4021 ValueForScrollSnapAlign.
        P::kScrollSnapAlign => {
            let align = style.GetScrollSnapAlign();
            let ident = |alignment: SnapAlignment| {
                Ident(match alignment {
                    SnapAlignment::kNone => V::kNone,
                    SnapAlignment::kStart => V::kStart,
                    SnapAlignment::kEnd => V::kEnd,
                    SnapAlignment::kCenter => V::kCenter,
                })
            };
            Pair(ident(align.alignment_block), ident(align.alignment_inline), true)
        },
        // longhands_custom.cc:7554-7563.
        P::kOutlineStyle => {
            if style.OutlineStyleIsAuto() {
                Ident(V::kAuto)
            } else {
                Ident(BorderStyleID(style.OutlineStyle()))
            }
        },
        // computed_style_utils.cc:2479-2490 ValueForTextOverflow.
        P::kTextOverflow => {
            let overflow = style.TextOverflow();
            match overflow.GetType() {
                TextOverflowType::kClip => Ident(V::kClip),
                TextOverflowType::kEllipsis => Ident(V::kEllipsis),
                TextOverflowType::kString => values::string(overflow.StringValue().clone()),
            }
        },
        // longhands_custom.cc:10163-10169; css_value_id_mappings.h
        // (TextRenderingMode).
        P::kTextRendering => {
            use font_contracts::description::TextRenderingMode as M;
            Ident(match style.GetFontDescription().TextRendering() {
                M::kAutoTextRendering => V::kAuto,
                M::kOptimizeSpeed => V::kOptimizespeed,
                M::kOptimizeLegibility => V::kOptimizelegibility,
                M::kGeometricPrecision => V::kGeometricprecision,
            })
        },
        // longhands_custom.cc:11216-11222; css_value_id_mappings.h
        // (FontSmoothingMode).
        P::kWebkitFontSmoothing => {
            use font_contracts::description::FontSmoothingMode as M;
            Ident(match style.GetFontDescription().FontSmoothing() {
                M::kAutoSmoothing => V::kAuto,
                M::kNoSmoothing => V::kNone,
                M::kAntialiased => V::kAntialiased,
                M::kSubpixelAntialiased => V::kSubpixelAntialiased,
            })
        },
        // longhands_custom.cc:10544-10553.
        P::kTransformStyle => Ident(if style.TransformStyle3D() == ETransformStyle3D::kPreserve3d {
            V::kPreserve3d
        } else {
            V::kFlat
        }),
        // longhands_custom.cc:8275-8284.
        P::kPerspective => {
            if !style.HasPerspective() {
                Ident(V::kNone)
            } else {
                utils::ZoomAdjustedPixelValue(style.Perspective(), style)
            }
        },
        // longhands_custom.cc:8300-8327. With a layout object the resolved
        // value is in px against its border box, which this dispatch does
        // not carry: only fixed origins (identical in both forms) or the
        // computed phase serialize here.
        P::kPerspectiveOrigin => {
            let origin = style.PerspectiveOrigin();
            if resolved && layout_object.is_some() && !(origin.X().IsFixed() && origin.Y().IsFixed()) {
                return Some(Err(ComputedStyleValueError::UnsupportedProperty(property)));
            }
            Pair(
                utils::ZoomAdjustedPixelValueForLength(origin.X(), style),
                utils::ZoomAdjustedPixelValueForLength(origin.Y(), style),
                false,
            )
        },
        // longhands_custom.cc:10515-10542; the resolved value needs
        // ComputedStyleUtils::ReferenceBoxForTransform, as above.
        P::kTransformOrigin => {
            let origin = style.GetTransformOrigin();
            if resolved && layout_object.is_some() && !(origin.X().IsFixed() && origin.Y().IsFixed()) {
                return Some(Err(ComputedStyleValueError::UnsupportedProperty(property)));
            }
            let mut list = vec![
                utils::ZoomAdjustedPixelValueForLength(origin.X(), style),
                utils::ZoomAdjustedPixelValueForLength(origin.Y(), style),
            ];
            if origin.Z() != 0.0 {
                list.push(utils::ZoomAdjustedPixelValue(origin.Z(), style));
            }
            SpaceList(list)
        },
        // longhands_custom.cc:2801-2809.
        P::kColumnSpan => Ident(if style.GetColumnSpan() == EColumnSpan::kNone {
            V::kNone
        } else {
            V::kAll
        }),
        // longhands_custom.cc:2811-2820.
        P::kColumnWidth => {
            if style.HasAutoColumnWidth() {
                Ident(V::kAuto)
            } else {
                utils::ZoomAdjustedPixelValue(style.ColumnWidth(), style)
            }
        },
        // longhands_custom.cc:2822-2831.
        P::kColumnHeight => {
            if style.HasAutoColumnHeight() {
                Ident(V::kAuto)
            } else {
                utils::ZoomAdjustedPixelValue(style.ColumnHeight(), style)
            }
        },
        // longhands_custom.cc:1998-2007.
        P::kBoxDecorationBreak => Ident(if style.BoxDecorationBreak() == EBoxDecorationBreak::kSlice {
            V::kSlice
        } else {
            V::kClone
        }),
        // computed_style_utils.cc:2445-2459 (CSSTextDecorationSkipInkAll is
        // stable, runtime_enabled_features.json5).
        P::kTextDecorationSkipInk => Ident(match style.TextDecorationSkipInk() {
            ETextDecorationSkipInk::kNone => V::kNone,
            ETextDecorationSkipInk::kAuto => V::kAuto,
            ETextDecorationSkipInk::kAll => V::kAll,
        }),
        // longhands_custom.cc:11728-11736.
        P::kWebkitRtlOrdering => Ident(if style.RtlOrdering() == EOrder::kVisual {
            V::kVisual
        } else {
            V::kLogical
        }),
        // longhands_custom.cc:5338-5347.
        P::kImageOrientation => Ident(
            if style.ImageOrientation() == RespectImageOrientationEnum::kRespectImageOrientation {
                V::kFromImage
            } else {
                V::kNone
            },
        ),
        // longhands_custom.cc:3465-3488: the url() cursor images, then the
        // keyword.
        P::kCursor => {
            let keyword = Ident(CursorID(style.Cursor()));
            match unsafe { style.Cursors().as_ref() } {
                Some(cursors) if cursors.iter().next().is_some() => {
                    let mut list = Vec::new();
                    for cursor in cursors.iter() {
                        let Some(image) = (unsafe { cursor.GetImage().as_ref() }) else {
                            continue;
                        };
                        use layout_style::style::forward::CSSValuePhase as ImagePhase;
                        let phase = if resolved {
                            ImagePhase::kResolvedValue
                        } else {
                            ImagePhase::kComputedValue
                        };
                        let computed =
                            image.ComputedCSSValue(style, options.allow_visited_style, phase);
                        // Only url() images cross into this value vocabulary.
                        let Some(url) = (unsafe { computed.as_ref() }).and_then(|value| value.AsImageValue())
                        else {
                            return Some(Err(ComputedStyleValueError::UnsupportedProperty(property)));
                        };
                        list.push(values::cursor_image(
                            values::image_from_url_data(url.UrlData().clone()),
                            cursor.HotSpotSpecified(),
                            cursor.HotSpot().clone(),
                        ));
                    }
                    list.push(keyword);
                    CommaList(list)
                }
                _ => keyword,
            }
        },
        // computed_style_utils.cc:2492-2524 TouchActionFlagsToCSSValue.
        P::kTouchAction => {
            let touch_action = style.GetTouchAction();
            let has = |flag: TouchAction| (touch_action & flag) == flag;
            let any = |flag: TouchAction| (touch_action & flag) != TouchAction::kNone;
            let mut list = Vec::new();
            if touch_action == TouchAction::kAuto {
                list.push(Ident(V::kAuto));
            } else if touch_action == TouchAction::kNone {
                list.push(Ident(V::kNone));
            } else if touch_action == TouchAction::kManipulation {
                list.push(Ident(V::kManipulation));
            } else {
                if has(TouchAction::kPanX) {
                    list.push(Ident(V::kPanX));
                } else if any(TouchAction::kPanLeft) {
                    list.push(Ident(V::kPanLeft));
                } else if any(TouchAction::kPanRight) {
                    list.push(Ident(V::kPanRight));
                }
                if has(TouchAction::kPanY) {
                    list.push(Ident(V::kPanY));
                } else if any(TouchAction::kPanUp) {
                    list.push(Ident(V::kPanUp));
                } else if any(TouchAction::kPanDown) {
                    list.push(Ident(V::kPanDown));
                }
                if has(TouchAction::kPinchZoom) {
                    list.push(Ident(V::kPinchZoom));
                }
            }
            SpaceList(list)
        },
        // computed_style_utils.cc:2526-2546 ValueForWillChange.
        P::kWillChange => {
            let mut list = Vec::new();
            if let Some(will_change) = unsafe { style.WillChange().as_ref() } {
                for value in will_change.values().iter() {
                    list.push(if value.EqualsUtf8IgnoringAsciiCase("contents") {
                        Ident(V::kContents)
                    } else if value.EqualsUtf8IgnoringAsciiCase("scroll-position") {
                        Ident(V::kScrollPosition)
                    } else {
                        CustomIdent(value)
                    });
                }
            }
            if list.is_empty() {
                list.push(Ident(V::kAuto));
            }
            CommaList(list)
        },
        // longhands_custom.cc:978-989.
        P::kBackgroundBlendMode => {
            let mut list = Vec::new();
            let mut current: *const FillLayer = style.BackgroundLayers();
            while let Some(layer) = unsafe { current.as_ref() } {
                list.push(Ident(BlendModeID(layer.GetBlendMode())));
                current = layer.Next();
            }
            CommaList(list)
        },
        // longhands_custom.cc:957-968 (BackgroundAttachment), 1004-1022
        // (BackgroundClip), 1156-1168 (BackgroundOrigin), 1210-1217
        // (BackgroundSize: BackgroundSizeOrMaskSize, computed_style_utils.cc
        // 285-294), 1226-1232 (BackgroundRepeat: RepeatStyle, cc:333-341):
        // one comma-separated item per background layer.
        P::kBackgroundAttachment
        | P::kBackgroundClip
        | P::kBackgroundOrigin
        | P::kBackgroundSize
        | P::kBackgroundRepeat => {
            use crate::computed_shorthand_values::{FillBoxIdent, ValueForFillRepeat, ValueForFillSize};
            use layout_style::style::computed_style_constants::{EFillAttachment, EFillBox};
            let mut list = Vec::new();
            let mut current: *const FillLayer = style.BackgroundLayers();
            while let Some(layer) = unsafe { current.as_ref() } {
                list.push(match property {
                    P::kBackgroundAttachment => Ident(match layer.Attachment() {
                        EFillAttachment::kScroll => V::kScroll,
                        EFillAttachment::kLocal => V::kLocal,
                        EFillAttachment::kFixed => V::kFixed,
                    }),
                    P::kBackgroundClip if layer.Clip() == EFillBox::kBorderAreaText => {
                        Pair(Ident(V::kBorderArea), Ident(V::kText), true)
                    }
                    P::kBackgroundClip => match FillBoxIdent(layer.Clip()) {
                        Ok(value) => value,
                        Err(error) => return Some(Err(error)),
                    },
                    P::kBackgroundOrigin => match FillBoxIdent(layer.Origin()) {
                        Ok(value) => value,
                        Err(error) => return Some(Err(error)),
                    },
                    P::kBackgroundSize => ValueForFillSize(&layer.Size(), style),
                    _ => ValueForFillRepeat(layer),
                });
                current = layer.Next();
            }
            CommaList(list)
        },
        // longhands_custom.cc:4380-4387 (FloodColor), 6312-6319
        // (LightingColor), 9509-9516 (StopColor), 11829-11836
        // (WebkitTapHighlightColor): CurrentColorOrValidColor.
        P::kFloodColor => utils::CurrentColorOrValidColor(style, style.FloodColor()),
        P::kLightingColor => utils::CurrentColorOrValidColor(style, style.LightingColor()),
        P::kStopColor => utils::CurrentColorOrValidColor(style, style.StopColor()),
        P::kWebkitTapHighlightColor => {
            utils::CurrentColorOrValidColor(style, style.TapHighlightColor())
        },
        // WebkitBorderHorizontalSpacing (longhands_custom.cc beside
        // WebkitBorderVerticalSpacing 11078-11084).
        P::kWebkitBorderHorizontalSpacing => {
            utils::ZoomAdjustedPixelValue(style.HorizontalBorderSpacing() as f64, style)
        },
        // longhands_custom.cc:2967-2992.
        P::kContainerType => {
            let container_type = style.ContainerType() as i32;
            let bit = |flag: EContainerType| container_type & flag.value();
            if container_type == EContainerType::kContainerTypeNormal.value() {
                Ident(V::kNormal)
            } else {
                let mut list = Vec::new();
                if bit(EContainerType::kContainerTypeBlockSize)
                    == EContainerType::kContainerTypeBlockSize.value()
                {
                    list.push(Ident(V::kSize));
                } else if bit(EContainerType::kContainerTypeInlineSize) != 0 {
                    list.push(Ident(V::kInlineSize));
                }
                if bit(EContainerType::kContainerTypeScrollState) != 0 {
                    list.push(Ident(V::kScrollState));
                }
                if bit(EContainerType::kContainerTypeAnchored) != 0 {
                    list.push(Ident(V::kAnchored));
                }
                SpaceList(list)
            }
        },
        // longhands_custom.cc:2943-2959; ValueForCustomIdentOrNone.
        P::kContainerName => match style.ContainerName().GetNonNull() {
            None => Ident(V::kNone),
            Some(names) => SpaceList(
                unsafe { names.as_ref() }
                    .GetNames()
                    .iter()
                    .map(|name| match unsafe { name.Get().as_ref() } {
                        Some(name) => values::scoped_custom_ident(name),
                        None => Ident(V::kNone),
                    })
                    .collect(),
            ),
        },
        // longhands_custom.cc:2888-2923.
        P::kContain => {
            let contain = style.Contain() as i32;
            if contain == Containment::kContainsNone.value() {
                Ident(V::kNone)
            } else if contain == Containment::kContainsStrict.value() {
                Ident(V::kStrict)
            } else if contain == Containment::kContainsContent.value() {
                Ident(V::kContent)
            } else {
                let bit = |flag: Containment| contain & flag.value() != 0;
                let mut list = Vec::new();
                if contain & Containment::kContainsSize.value() == Containment::kContainsSize.value() {
                    list.push(Ident(V::kSize));
                } else if bit(Containment::kContainsInlineSize) {
                    list.push(Ident(V::kInlineSize));
                }
                if bit(Containment::kContainsLayout) {
                    list.push(Ident(V::kLayout));
                }
                if bit(Containment::kContainsStyle) {
                    list.push(Ident(V::kStyle));
                }
                if bit(Containment::kContainsPaint) {
                    list.push(Ident(V::kPaint));
                }
                SpaceList(list)
            }
        },
        // longhands_custom.cc:891-915.
        P::kAspectRatio => {
            let ratio = style.AspectRatio();
            match ratio.GetTypeForComputedStyle() {
                EAspectRatioType::kAuto => Ident(V::kAuto),
                kind => {
                    let size = ratio.GetRatio();
                    let ratio_value = values::ratio(
                        values::numeric(size.width() as f64, UnitType::kNumber),
                        values::numeric(size.height() as f64, UnitType::kNumber),
                    );
                    let mut list = Vec::new();
                    if kind != EAspectRatioType::kRatio {
                        list.push(Ident(V::kAuto));
                    }
                    list.push(ratio_value);
                    SpaceList(list)
                }
            }
        },
        // longhands_custom.cc:9711-9722: TabSize::GetPixelSize(1.0) is the
        // stored number of spaces, or the stored length.
        P::kTabSize => {
            let tab_size = style.GetTabSize();
            if tab_size.IsSpaces() {
                values::numeric(tab_size.float_value_ as f64, UnitType::kNumber)
            } else {
                values::numeric(
                    tab_size.float_value_ as f64 / style.EffectiveZoom() as f64,
                    UnitType::kPixels,
                )
            }
        },
        _ => return None,
    })))
}

// css_identifier_value_mappings.h CSSIdentifierValue(EBorderStyle).
fn BorderStyleID(style: EBorderStyle) -> V {
    match style {
        EBorderStyle::kNone => V::kNone,
        EBorderStyle::kHidden => V::kHidden,
        EBorderStyle::kInset => V::kInset,
        EBorderStyle::kGroove => V::kGroove,
        EBorderStyle::kOutset => V::kOutset,
        EBorderStyle::kRidge => V::kRidge,
        EBorderStyle::kDotted => V::kDotted,
        EBorderStyle::kDashed => V::kDashed,
        EBorderStyle::kSolid => V::kSolid,
        EBorderStyle::kDouble => V::kDouble,
    }
}

// css_identifier_value_mappings.h CSSIdentifierValue(BlendMode).
fn BlendModeID(mode: BlendMode) -> V {
    match mode {
        BlendMode::kNormal => V::kNormal,
        BlendMode::kMultiply => V::kMultiply,
        BlendMode::kScreen => V::kScreen,
        BlendMode::kOverlay => V::kOverlay,
        BlendMode::kDarken => V::kDarken,
        BlendMode::kLighten => V::kLighten,
        BlendMode::kColorDodge => V::kColorDodge,
        BlendMode::kColorBurn => V::kColorBurn,
        BlendMode::kHardLight => V::kHardLight,
        BlendMode::kSoftLight => V::kSoftLight,
        BlendMode::kDifference => V::kDifference,
        BlendMode::kExclusion => V::kExclusion,
        BlendMode::kHue => V::kHue,
        BlendMode::kSaturation => V::kSaturation,
        BlendMode::kColor => V::kColor,
        BlendMode::kLuminosity => V::kLuminosity,
        BlendMode::kPlusLighter => V::kPlusLighter,
    }
}

// css_value_id_mappings.h CSSIdentifierValue(ECursor).
fn CursorID(cursor: ECursor) -> V {
    match cursor {
        ECursor::kNone => V::kNone,
        ECursor::kCopy => V::kCopy,
        ECursor::kAuto => V::kAuto,
        ECursor::kCrosshair => V::kCrosshair,
        ECursor::kDefault => V::kDefault,
        ECursor::kPointer => V::kPointer,
        ECursor::kMove => V::kMove,
        ECursor::kVerticalText => V::kVerticalText,
        ECursor::kCell => V::kCell,
        ECursor::kContextMenu => V::kContextMenu,
        ECursor::kAlias => V::kAlias,
        ECursor::kProgress => V::kProgress,
        ECursor::kNoDrop => V::kNoDrop,
        ECursor::kNotAllowed => V::kNotAllowed,
        ECursor::kZoomIn => V::kZoomIn,
        ECursor::kZoomOut => V::kZoomOut,
        ECursor::kEResize => V::kEResize,
        ECursor::kNeResize => V::kNeResize,
        ECursor::kNwResize => V::kNwResize,
        ECursor::kNResize => V::kNResize,
        ECursor::kSeResize => V::kSeResize,
        ECursor::kSwResize => V::kSwResize,
        ECursor::kSResize => V::kSResize,
        ECursor::kWResize => V::kWResize,
        ECursor::kEwResize => V::kEwResize,
        ECursor::kNsResize => V::kNsResize,
        ECursor::kNeswResize => V::kNeswResize,
        ECursor::kNwseResize => V::kNwseResize,
        ECursor::kColResize => V::kColResize,
        ECursor::kRowResize => V::kRowResize,
        ECursor::kText => V::kText,
        ECursor::kWait => V::kWait,
        ECursor::kHelp => V::kHelp,
        ECursor::kAllScroll => V::kAllScroll,
        ECursor::kGrab => V::kGrab,
        ECursor::kGrabbing => V::kGrabbing,
    }
}
