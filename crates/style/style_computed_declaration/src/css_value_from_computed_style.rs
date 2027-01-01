// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/longhands/longhands_custom.cc (editing subset;
// individual method ranges below); shorthands/shorthands_custom.cc:5245-5300.
//! CSSProperty's typed resolved-value dispatch for editing. Unsupported
//! properties remain explicit rather than producing a partial style snapshot.
use style_model::properties::css_direction_aware_resolver::ResolvePhysical;
use style_parser::css_value::ValueRef;
use crate::{
    computed_style_utils as utils,
    css_values::{self as values, Value},
};
use foundation::{IsLtr, UnicodeBidi};
use style_values::{ETextTransform};
use style_values::{CSSPropertyID as P, CSSValueID as V, EDisplay, EFloat, ETextAlign, ETextDecorationStyle, TextWrapMode};
use layout_style::{
    css::{style_color::StyleColor, white_space::WhiteSpaceCollapse},
    style::{computed_style::ComputedStyle, computed_style_constants::EVerticalAlign},
};
use style_model::{css_primitive_value::UnitType, properties::css_property::CSSValuePhase};
use style_parser::css_value::CSSValuePayload;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputedStyleValueError {
    UnsupportedProperty(P),
    ContextDependentExposure(P),
    VisitedColor(P),
    /// CSSValueFromComputedStyleInternal returned nullptr: a shorthand whose
    /// longhands it cannot represent (ComputedStyleUtils::ValueForFont,
    /// ValuesForFontVariantProperty, Border). getComputedStyle serializes "".
    NoValue(P),
}
#[derive(Clone, Copy, Debug)]
pub struct ComputedStyleValueOptions {
    pub allow_visited_style: bool,
    pub value_phase: CSSValuePhase,
    pub letter_and_word_spacing_percentage: bool,
}
impl Default for ComputedStyleValueOptions {
    fn default() -> Self {
        Self {
            allow_visited_style: false,
            value_phase: CSSValuePhase::kResolvedValue,
            // runtime_enabled_features.json5:1707-1709 (stable).
            letter_and_word_spacing_percentage: true,
        }
    }
}
fn Resolved(options: ComputedStyleValueOptions) -> bool {
    options.value_phase == CSSValuePhase::kResolvedValue
}
fn Ident(id: V) -> ValueRef {
    values::identifier(id)
}
fn List(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Space)
}

/// Used track sizes are supplied only when a registered grid property
/// requests the corresponding axis. An absent axis has no layout result.
#[derive(Clone, Debug, Default)]
pub struct GridTracks {
    pub columns: Option<Vec<f64>>,
    pub rows: Option<Vec<f64>>,
}

impl ComputedStyleLayoutObject {
    pub(crate) fn GridTrackSizes(&self, columns: bool) -> Option<&[f64]> {
        let tracks = self.grid_tracks.first()?;
        if columns { tracks.columns.as_deref() } else { tracks.rows.as_deref() }
    }
}

/// The LayoutObject facts the layout-dependent properties read: Blink's
/// CSSProperty::CSSValueFromComputedStyle takes the element's
/// `layout_object` (css_computed_style_declaration.cc:340-390); this value
/// carries what those longhands read from it, in CSS px already divided by
/// EffectiveZoom. `None` / an absent field is Blink's null layout object
/// (or a non-box one).
#[derive(Clone, Debug, Default)]
pub struct ComputedStyleLayoutObject {
    /// Used sizes from a laid-out Grid or Grid Lanes
    /// container: columns, rows.
    pub grid_tracks: style_model::css_module_storage!(Grid, GridTracks),
    /// ComputedStyleUtils::UsedBoxSize, computed_style_utils.cc:2360-2391:
    /// width, height.
    pub used_size: Option<[f64; 2]>,
    /// LayoutBox::MarginOutsets: top, right, bottom, left.
    pub margin_outsets: Option<[f64; 4]>,
    /// LayoutBox::ComputedPaddingOutsets: top, right, bottom, left.
    pub padding_outsets: Option<[f64; 4]>,
    /// ComputedStyleUtils::ValueForPositionOffset's used inset of a
    /// positioned layout object (computed_style_utils.cc:758-893): top,
    /// right, bottom, left; `None` for a side whose resolved value is the
    /// computed value (no positioned object, no layout result, an
    /// unconstrained sticky side).
    pub position_offsets: [Option<f64>; 4],
    /// LayoutBox::PhysicalBorderBoxRect size: width, height (`None` for a
    /// layout object that is not a LayoutBox, Blink's empty rect).
    /// TransformOrigin / PerspectiveOrigin resolve against it
    /// (longhands_custom.cc:8300-8327,10515-10542).
    pub border_box_size: Option<[f64; 2]>,
    /// Zoomed ReferenceBoxForTransform size. The resolved transform
    /// excludes the transform origin and motion path, so it uses only size.
    pub transform_reference_size: Option<[f32; 2]>,
    /// Element::IsInTopLayer of the layout object's element
    /// (Overlay, longhands_custom.cc:12279-12294).
    pub in_top_layer: bool,
}

fn UnzoomedPixels(value: f64) -> ValueRef {
    values::numeric(value, UnitType::kPixels)
}

pub fn CSSValueFromComputedStyle(
    property: P,
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
) -> Result<ValueRef, ComputedStyleValueError> {
    CSSValueFromComputedStyleWithLayoutObject(property, style, None, options)
}

/// CSSProperty::CSSValueFromComputedStyle with the element's layout object
/// facts (longhands_custom.cc / shorthands_custom.cc
/// CSSValueFromComputedStyleInternal).
pub fn CSSValueFromComputedStyleWithLayoutObject(
    property: P,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Result<ValueRef, ComputedStyleValueError> {
    if !style_model::css_registry::CSS_REGISTRY.HasBuiltin(property) {
        return Err(ComputedStyleValueError::UnsupportedProperty(property));
    }
    // CSSProperty::CSSValueFromComputedStyle cc60-67 resolves logical and
    // surrogate properties against this exact style's writing direction.
    let property = ResolvePhysical(property, style.GetWritingDirection());
    // Grid, SVG paint, anchor, timeline, gap-rule and text longhands, and the
    // layout-box origins (computed_layout_values.rs).
    if let Some(value) =
        crate::computed_layout_values::LayoutValue(property, style, layout_object, options)
    {
        return value;
    }
    if let Some(value) = BoxModelValue(property, style, layout_object, options)? {
        return Ok(value);
    }
    if let Some(value) = crate::computed_shorthand_values::ShorthandValue(
        property,
        style,
        layout_object,
        options,
    )? {
        return Ok(value);
    }
    // The animation-* / transition-* lists and the single-field longhands
    // (computed_animation_values.rs, computed_misc_values.rs), then the
    // visual-effect, image, offset, content and list values
    // (computed_effect_values.rs).
    if let Some(value) =
        crate::computed_animation_values::AnimationValue(property, style, options.value_phase)
            .or_else(|| crate::computed_misc_values::MiscValue(property, style, layout_object, options))
            .or_else(|| {
                crate::computed_effect_values::EffectValue(property, style, layout_object, options)
            })
    {
        return value;
    }
    Ok(style_model::match_css_property!(property, {
        P::kBackfaceVisibility => Ident(
            if style.BackfaceVisibility() == style_values::EBackfaceVisibility::kHidden {
                V::kHidden
            } else {
                V::kVisible
            },
        ),
        P::kBorderCollapse => Ident(
            if style.BorderCollapse() == style_values::EBorderCollapse::kCollapse {
                V::kCollapse
            } else {
                V::kSeparate
            },
        ),
        P::kBoxSizing => Ident(
            if style.BoxSizing() == style_values::EBoxSizing::kContentBox {
                V::kContentBox
            } else {
                V::kBorderBox
            },
        ),
        // longhands_custom.cc:2576-2587.
        P::kColumnCount => {
            if style.HasAutoColumnCount() {
                Ident(V::kAuto)
            } else {
                values::numeric(style.ColumnCount() as f64, UnitType::kNumber)
            }
        },
        // longhands_custom.cc:6566-6578; computed_style_utils.cc:989-1014.
        P::kLineHeight => {
            let length = style.LineHeight();
            if length.IsAuto() {
                Ident(V::kNormal)
            } else if !Resolved(options) && length.IsPercent() {
                values::numeric(length.PercentValue() as f64 / 100.0, UnitType::kNumber)
            } else {
                utils::ZoomAdjustedPixelValue(
                    foundation::FloatValueForLength(
                        length,
                        style.GetFontDescription().ComputedSize() as f32,
                    ) as f64,
                    style,
                )
            }
        },
        P::kBorderTopColor
        | P::kBorderRightColor
        | P::kBorderBottomColor
        | P::kBorderLeftColor
        | P::kOutlineColor => {
            if options.allow_visited_style {
                return Err(ComputedStyleValueError::VisitedColor(property));
            }
            let color = match property {
                P::kBorderTopColor => style.BorderTopColor(),
                P::kBorderRightColor => style.BorderRightColor(),
                P::kBorderBottomColor => style.BorderBottomColor(),
                P::kBorderLeftColor => style.BorderLeftColor(),
                P::kOutlineColor => style.OutlineColor(),
                _ => unreachable!(),
            };
            if Resolved(options) && style.ShouldForceColor(color) {
                let forced = if property == P::kOutlineColor {
                    style.InternalForcedOutlineColor()
                } else {
                    style.InternalForcedBorderColor()
                };
                values::color(forced.Resolve(
                    style.GetInternalForcedCurrentColor(None),
                    style.UsedColorScheme(),
                    None,
                ))
            } else {
                utils::CurrentColorOrValidColor(style, color)
            }
        },
        // longhands_custom.cc:1425-1436,1664-1675,1751-1762,1838-1849.
        P::kBorderTopWidth | P::kBorderRightWidth | P::kBorderBottomWidth | P::kBorderLeftWidth => {
            let width = match (property, Resolved(options)) {
                (P::kBorderTopWidth, true) => style.BorderTopWidth(),
                (P::kBorderTopWidth, false) => *style.SpecifiedBorderTopWidth(),
                (P::kBorderRightWidth, true) => style.BorderRightWidth(),
                (P::kBorderRightWidth, false) => *style.SpecifiedBorderRightWidth(),
                (P::kBorderBottomWidth, true) => style.BorderBottomWidth(),
                (P::kBorderBottomWidth, false) => *style.SpecifiedBorderBottomWidth(),
                (P::kBorderLeftWidth, true) => style.BorderLeftWidth(),
                (P::kBorderLeftWidth, false) => *style.SpecifiedBorderLeftWidth(),
                _ => unreachable!(),
            };
            utils::ZoomAdjustedPixelValue(width as f64, style)
        },
        P::kBorderTopLeftRadius
        | P::kBorderTopRightRadius
        | P::kBorderBottomLeftRadius
        | P::kBorderBottomRightRadius => {
            let radius = match property {
                P::kBorderTopLeftRadius => style.BorderTopLeftRadius(),
                P::kBorderTopRightRadius => style.BorderTopRightRadius(),
                P::kBorderBottomLeftRadius => style.BorderBottomLeftRadius(),
                P::kBorderBottomRightRadius => style.BorderBottomRightRadius(),
                _ => unreachable!(),
            };
            Value::Shared(CSSValuePayload::kValuePairClass(
                values::CSSValuePair {
                    first: utils::ZoomAdjustedPixelValueForLength(radius.Width(), style),
                    second: utils::ZoomAdjustedPixelValueForLength(radius.Height(), style),
                    drop_identical: true,
                },
            ))
        },
        // longhands_custom.cc:164-220,337-362,7475-7497; identical
        // helpers serve the justify family (cc:6126-6168).
        P::kPosition => Ident(match style.PositionForComputedValue() {
            style_values::EPosition::kStatic => V::kStatic,
            style_values::EPosition::kRelative => V::kRelative,
            style_values::EPosition::kAbsolute => V::kAbsolute,
            style_values::EPosition::kFixed => V::kFixed,
            style_values::EPosition::kSticky => V::kSticky,
        }),
        P::kScrollbarWidth => Ident(match style.UsedScrollbarWidth() {
            style_values::EScrollbarWidth::kAuto => V::kAuto,
            style_values::EScrollbarWidth::kThin => V::kThin,
            style_values::EScrollbarWidth::kNone => V::kNone,
        }),
        P::kScrollBehavior => {
            use layout_style::style::scroll_enums::mojom::ScrollBehavior as S;
            Ident(match style.GetScrollBehavior() {
                S::kAuto => V::kAuto,
                S::kSmooth => V::kSmooth,
                _ => unreachable!("canonical ScrollBehavior"),
            })
        },
        P::kAccentColor => {
            if style.AccentColor().IsAutoColor() {
                Ident(V::kAuto)
            } else {
                utils::ValueForStyleAutoColor(style, style.AccentColor())
            }
        },
        P::kAlignContent => {
            crate::computed_alignment_values::ContentAlignment(style.AlignContent())
        },
        P::kJustifyContent => {
            crate::computed_alignment_values::ContentAlignment(style.JustifyContent())
        },
        P::kAlignItems => crate::computed_alignment_values::SelfAlignment(style.AlignItems()),
        P::kAlignSelf => crate::computed_alignment_values::SelfAlignment(style.AlignSelf()),
        P::kJustifyItems => crate::computed_alignment_values::SelfAlignment(style.JustifyItems()),
        P::kJustifySelf => crate::computed_alignment_values::SelfAlignment(style.JustifySelf()),
        P::kAnchorName => crate::computed_alignment_values::NameList(style.AnchorName()),
        P::kAnchorScope => crate::computed_alignment_values::NameScope(style.AnchorScope()),
        // longhands_custom.cc:1097-1118,2151-2189,2362-2376.
        P::kBackgroundColor | P::kColor | P::kCaretColor => {
            if options.allow_visited_style {
                return Err(ComputedStyleValueError::VisitedColor(property));
            }
            match property {
                P::kBackgroundColor
                    if Resolved(options) && style.ShouldForceColor(style.BackgroundColor()) =>
                {
                    let mut color = style.InternalForcedBackgroundColor().Resolve(
                        style.GetInternalForcedCurrentColor(None),
                        style.UsedColorScheme(),
                        None,
                    );
                    let alpha = style
                        .BackgroundColor()
                        .Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), None)
                        .Alpha();
                    color.SetAlpha(alpha);
                    values::color(color)
                }
                P::kBackgroundColor => {
                    utils::CurrentColorOrValidColor(style, style.BackgroundColor())
                }
                P::kColor => values::color(
                    if Resolved(options) && style.ShouldForceColor(style.Color()) {
                        style.GetInternalForcedCurrentColor(None)
                    } else {
                        style.GetCurrentColor(None)
                    },
                ),
                _ => {
                    let caret = style.CaretColor();
                    let current = StyleColor::CurrentColor();
                    let fill = if caret.FillColor().IsAutoColor() {
                        &current
                    } else {
                        caret.FillColor().ToStyleColor()
                    };
                    if Resolved(options) && style.ShouldForceColor(fill) {
                        values::color(style.GetInternalForcedCurrentColor(None))
                    } else {
                        let first = utils::ValueForStyleAutoColor(style, caret.FillColor());
                        if caret.TextColor().IsAutoColor() {
                            first
                        } else {
                            List(vec![
                                first,
                                utils::ValueForStyleAutoColor(style, caret.TextColor()),
                            ])
                        }
                    }
                }
            }
        },
        // longhands_custom.cc:4409-4416,4489-4512,4553-4560,4622-4629,4779-4786.
        P::kFontFamily => utils::ValueForFontFamily(style),
        P::kFontSize => {
            utils::ZoomAdjustedPixelValue(style.GetFontDescription().ComputedSize(), style)
        },
        P::kFontStyle => utils::ValueForFontStyle(style),
        P::kFontVariantCaps => utils::ValueForFontVariantCaps(style),
        P::kFontVariantLigatures => utils::ValueForFontVariantLigatures(style),
        P::kFontWeight => values::numeric(
            style.GetFontDescription().Weight().ToFloat() as f64,
            UnitType::kNumber,
        ),
        // longhands_custom.cc:6276-6297,12612-12626.
        P::kLetterSpacing | P::kWordSpacing => {
            let letter = property == P::kLetterSpacing;
            if options.letter_and_word_spacing_percentage {
                let length = if letter {
                    style.ComputedLetterSpacing()
                } else {
                    style.ComputedWordSpacing()
                };
                if length.IsFixed() {
                    if letter && length.IsZero() {
                        Ident(V::kNormal)
                    } else {
                        utils::ZoomAdjustedPixelValue(length.Pixels(), style)
                    }
                } else {
                    Value::Create(length, style.Zoom())
                }
            } else {
                let spacing = if letter {
                    style.LetterSpacing()
                } else {
                    style.WordSpacing()
                };
                if letter && spacing == 0.0 {
                    Ident(V::kNormal)
                } else {
                    utils::ZoomAdjustedPixelValue(spacing, style)
                }
            }
        },
        // longhands_custom.cc:7455-7462,12395-12402.
        P::kOrphans => values::numeric(style.Orphans() as f64, UnitType::kNumber),
        P::kWidows => values::numeric(style.Widows() as f64, UnitType::kNumber),
        // longhands_custom.cc:9733-9740.
        P::kTextAlign => Ident(match style.GetTextAlign() {
            ETextAlign::kLeft => V::kLeft,
            ETextAlign::kRight => V::kRight,
            ETextAlign::kCenter => V::kCenter,
            ETextAlign::kJustify => V::kJustify,
            ETextAlign::kMatchParent => V::kMatchParent,
            ETextAlign::kWebkitLeft => V::kWebkitLeft,
            ETextAlign::kWebkitRight => V::kWebkitRight,
            ETextAlign::kWebkitCenter => V::kWebkitCenter,
            ETextAlign::kStart => V::kStart,
            ETextAlign::kEnd => V::kEnd,
        }),
        // longhands_custom.cc:9876-9884,11861-11869.
        P::kTextDecorationLine => {
            utils::RenderTextDecorationFlagsToCSSValue(style.GetTextDecorationLine())
        },
        P::kWebkitTextDecorationsInEffect => {
            utils::RenderTextDecorationFlagsToCSSValue(style.TextDecorationsInEffect())
        },
        // longhands_custom.cc:10051-10073.
        P::kTextIndent => {
            let length = utils::ZoomAdjustedPixelValueForLength(style.TextIndent(), style);
            if !style.IsTextIndentHanging() && !style.IsTextIndentEachLine() {
                length
            } else {
                let mut list = vec![length];
                if style.IsTextIndentHanging() {
                    list.push(Ident(V::kHanging));
                }
                if style.IsTextIndentEachLine() {
                    list.push(Ident(V::kEachLine));
                }
                List(list)
            }
        },
        // longhands_custom.cc:10240-10273.
        P::kTextTransform => {
            let flags = style.TextTransform();
            if flags == ETextTransform::kNone {
                Ident(V::kNone)
            } else if flags == ETextTransform::kMathAuto {
                Ident(V::kMathAuto)
            } else {
                let has = |flag: ETextTransform| flags.bits() & flag.bits() != 0;
                let mut list = Vec::new();
                if has(ETextTransform::kCapitalize) {
                    list.push(Ident(V::kCapitalize));
                } else if has(ETextTransform::kUppercase) {
                    list.push(Ident(V::kUppercase));
                } else if has(ETextTransform::kLowercase) {
                    list.push(Ident(V::kLowercase));
                }
                if has(ETextTransform::kFullWidth) {
                    list.push(Ident(V::kFullWidth));
                }
                if has(ETextTransform::kFullSizeKana) {
                    list.push(Ident(V::kFullSizeKana));
                }
                List(list)
            }
        },
        // longhands_custom.cc:12138-12146,12179-12187,12203-12210.
        P::kWebkitTextFillColor => utils::CurrentColorOrValidColor(style, style.TextFillColor()),
        P::kWebkitTextStrokeColor => {
            utils::CurrentColorOrValidColor(style, style.TextStrokeColor())
        },
        P::kWebkitTextStrokeWidth => utils::ZoomAdjustedPixelValue(style.TextStrokeWidth(), style),
        // longhands_custom.cc:12371-12385.
        P::kWhiteSpaceCollapse => Ident(match style.GetWhiteSpaceCollapse() {
            WhiteSpaceCollapse::kCollapse => V::kCollapse,
            WhiteSpaceCollapse::kPreserve => V::kPreserve,
            WhiteSpaceCollapse::kPreserveBreaks => V::kPreserveBreaks,
            WhiteSpaceCollapse::kBreakSpaces => V::kBreakSpaces,
            _ => unreachable!("canonical white-space-collapse"),
        }),
        P::kTextWrapMode => Ident(match style.GetTextWrapMode() {
            TextWrapMode::kNowrap => V::kNowrap,
            TextWrapMode::kWrap => V::kWrap,
        }),
        // longhands_custom.cc:3602-3609,10752-10759.
        P::kDirection => Ident(if IsLtr(style.Direction()) {
            V::kLtr
        } else {
            V::kRtl
        }),
        P::kUnicodeBidi => Ident(match style.GetUnicodeBidi() {
            UnicodeBidi::kNormal => V::kNormal,
            UnicodeBidi::kEmbed => V::kEmbed,
            UnicodeBidi::kBidiOverride => V::kBidiOverride,
            UnicodeBidi::kIsolate => V::kIsolate,
            UnicodeBidi::kPlaintext => V::kPlaintext,
            UnicodeBidi::kIsolateOverride => V::kIsolateOverride,
        }),
        // longhands_custom.cc:9845-9853,9954-9962,9976-9993.
        P::kTextDecorationColor => {
            utils::CurrentColorOrValidColor(style, style.TextDecorationColor())
        },
        P::kTextDecorationStyle => Ident(match style.TextDecorationStyle() {
            ETextDecorationStyle::kSolid => V::kSolid,
            ETextDecorationStyle::kDouble => V::kDouble,
            ETextDecorationStyle::kDotted => V::kDotted,
            ETextDecorationStyle::kDashed => V::kDashed,
            ETextDecorationStyle::kWavy => V::kWavy,
        }),
        P::kTextDecorationThickness => {
            let thickness = style.GetTextDecorationThickness();
            if thickness.IsFromFont() {
                Ident(V::kFromFont)
            } else if thickness.IsAuto() {
                Ident(V::kAuto)
            } else {
                utils::ZoomAdjustedPixelValueForLength(thickness.Thickness(), style)
            }
        },
        // shorthands_custom.cc:5245-5300. Keep generated longhand order and
        // actual typed values, including nested CSSValueList identity.
        P::kTextDecoration => {
            let mut list = Vec::new();
            for &id in style_model::property_metadata::ShorthandFor(P::kTextDecoration) {
                let value =
                    CSSValueFromComputedStyleWithLayoutObject(id, style, layout_object, options)?;
                let keyword = if let CSSValuePayload::kIdentifierClass(value) = value.Payload() {
                    Some(value.0)
                } else {
                    None
                };
                if (id == P::kTextDecorationThickness && keyword == Some(V::kAuto))
                    || (id == P::kTextDecorationLine && keyword == Some(V::kNone))
                    || (id == P::kTextDecorationStyle && keyword == Some(V::kSolid))
                    || (id == P::kTextDecorationColor
                        && style.TextDecorationColor().IsCurrentColor())
                {
                    continue;
                }
                list.push(value);
            }
            if list.is_empty() {
                list.push(Ident(V::kNone));
            }
            List(list)
        },
        // longhands_custom.cc:4354-4364,10790-10818.
        P::kFloat => Ident(if style.HasOutOfFlowPosition() {
            V::kNone
        } else {
            match style.Floating() {
                EFloat::kNone => V::kNone,
                EFloat::kLeft => V::kLeft,
                EFloat::kRight => V::kRight,
                EFloat::kInlineStart => V::kInlineStart,
                EFloat::kInlineEnd => V::kInlineEnd,
            }
        }),
        P::kVerticalAlign => match style.VerticalAlign() {
            EVerticalAlign::kLength => {
                utils::ZoomAdjustedPixelValueForLength(style.GetVerticalAlignLength(), style)
            }
            value => Ident(match value {
                EVerticalAlign::kBaseline => V::kBaseline,
                EVerticalAlign::kMiddle => V::kMiddle,
                EVerticalAlign::kSub => V::kSub,
                EVerticalAlign::kSuper => V::kSuper,
                EVerticalAlign::kTextTop => V::kTextTop,
                EVerticalAlign::kTextBottom => V::kTextBottom,
                EVerticalAlign::kTop => V::kTop,
                EVerticalAlign::kBottom => V::kBottom,
                EVerticalAlign::kBaselineMiddle => V::kWebkitBaselineMiddle,
                EVerticalAlign::kLength => unreachable!(),
            }),
        },
        P::kDisplay => return DisplayValue(style),
        // Transform::CSSValueFromComputedStyleInternal (longhands_custom.cc:10476-10485).
        P::kTransform if !Resolved(options) => ComputedTransformList(style, layout_object),
        P::kTransform => ResolvedTransform(style, layout_object),
        // InternalFontSizeDelta is an editing PropertySet value, never a
        // fabricated computed property. Full computable copying stays explicit.
        _ => match crate::computed_keyword_values::KeywordValue(property, style)
            .or_else(|| crate::computed_scalar_values::ScalarValue(property, style))
            .or_else(|| crate::computed_font_values::FontValue(property, style))
        {
            Some(value) => value,
            None => return Err(ComputedStyleValueError::UnsupportedProperty(property)),
        },
    }))
}

fn ReferenceBoxForTransform(object: Option<&ComputedStyleLayoutObject>) -> gfx::RectF {
    let [width, height] = object.and_then(|o| o.transform_reference_size).unwrap_or_default();
    gfx::RectF::new(gfx::PointF::default(), gfx::SizeF::new(width, height))
}

// cpp: computed_style_utils.cc:3393-3420. Only transform operations
// contribute to this matrix. Its components are unzoomed on serialization.
fn ResolvedTransform(style: &ComputedStyle, object: Option<&ComputedStyleLayoutObject>) -> ValueRef {
    use layout_style::style::style_transform::{
        ApplyIndependentTransformProperties, ApplyMotionPath, ApplyTransformOperations,
        ApplyTransformOrigin,
    };
    if object.is_none() || !style.HasTransformOperations() {
        return Ident(V::kNone);
    }
    let mut matrix = gfx::Transform::default();
    style.ApplyTransformRectF::<()>(
        &mut matrix,
        None,
        &ReferenceBoxForTransform(object),
        ApplyTransformOperations::kIncludeTransformOperations,
        ApplyTransformOrigin::kExcludeTransformOrigin,
        ApplyMotionPath::kExcludeMotionPath,
        ApplyIndependentTransformProperties::kExcludeIndependentTransformProperties,
    );
    List(vec![ValueForTransform(&matrix, style.EffectiveZoom(), false)])
}

// cpp: computed_style_utils.cc:3381-3391 and ValueForTransformList (3347-3361).
fn ComputedTransformList(style: &ComputedStyle, object: Option<&ComputedStyleLayoutObject>) -> ValueRef {
    let size = ReferenceBoxForTransform(object).size();
    let operations = style.Transform();
    if operations.size() == 0 {
        return Ident(V::kNone);
    }
    let zoom = style.EffectiveZoom();
    let mut components = Vec::new();
    for index in 0..operations.size() {
        let Some(operation) = operations.at(index) else {
            continue;
        };
        components.push(ValueForTransformOperation(operation, zoom, &size));
    }
    List(components)
}

// computed_style_utils.cc:3117-3143 ValueForTransform.
fn ValueForTransform(matrix: &gfx::Transform, zoom: f32, force_matrix3d: bool) -> ValueRef {
    let number = |value: f64| values::numeric(value, UnitType::kNumber);
    let mut unzoomed = matrix.clone();
    unzoomed.Zoom(1.0 / zoom);
    if matrix.Is2dTransform() && !force_matrix3d {
        // AffineTransform::FromTransform: a b c d e f in column-major order.
        let arguments = [
            unzoomed.rc(0, 0),
            unzoomed.rc(1, 0),
            unzoomed.rc(0, 1),
            unzoomed.rc(1, 1),
            unzoomed.rc(0, 3),
            unzoomed.rc(1, 3),
        ];
        values::function(V::kMatrix, arguments.into_iter().map(number).collect())
    } else {
        let mut arguments = Vec::with_capacity(16);
        for column in 0..4 {
            for row in 0..4 {
                arguments.push(number(unzoomed.rc(row, column)));
            }
        }
        values::function(V::kMatrix3d, arguments)
    }
}

// computed_style_utils.cc:3197-3345 ValueForTransformOperation.
// The operation's concrete class follows its GetType(), as Blink's
// To<...TransformOperation> downcasts do.
fn ValueForTransformOperation(
    operation: &dyn foundation::TransformOperation,
    zoom: f32,
    size: &gfx::SizeF,
) -> ValueRef {
    use foundation::TransformOperationType as T;
    let number = |value: f64| values::numeric(value, UnitType::kNumber);
    let degrees = |value: f64| values::numeric(value, UnitType::kDegrees);
    let pixels = |value: f64| values::numeric(value, UnitType::kPixels);
    // SAFETY: each arm casts to the class GetType() names (the source's
    // To<> downcast); IsEqualAssumingSameType casts the same way.
    let downcast = |operation: &dyn foundation::TransformOperation| {
        operation as *const dyn foundation::TransformOperation as *const u8
    };
    match operation.GetType() {
        kind @ (T::kScaleX | T::kScaleY | T::kScaleZ | T::kScale | T::kScale3D) => {
            let scale = unsafe { &*(downcast(operation) as *const foundation::ScaleTransformOperation) };
            let id = match kind {
                T::kScaleX => V::kScaleX,
                T::kScaleY => V::kScaleY,
                T::kScaleZ => V::kScaleZ,
                T::kScale3D => V::kScale3d,
                _ => V::kScale,
            };
            let mut arguments = Vec::new();
            if matches!(id, V::kScaleX | V::kScale | V::kScale3d) {
                arguments.push(number(scale.X()));
            }
            if id == V::kScaleY || (id == V::kScale && scale.Y() != scale.X()) || id == V::kScale3d {
                arguments.push(number(scale.Y()));
            }
            if matches!(id, V::kScale3d | V::kScaleZ) {
                arguments.push(number(scale.Z()));
            }
            values::function(id, arguments)
        }
        kind @ (T::kTranslateX | T::kTranslateY | T::kTranslateZ | T::kTranslate | T::kTranslate3D) => {
            let translate =
                unsafe { &*(downcast(operation) as *const foundation::TranslateTransformOperation) };
            let id = match kind {
                T::kTranslateX => V::kTranslateX,
                T::kTranslateY => V::kTranslateY,
                T::kTranslateZ => V::kTranslateZ,
                T::kTranslate3D => V::kTranslate3d,
                _ => V::kTranslate,
            };
            let mut arguments = Vec::new();
            if matches!(id, V::kTranslateX | V::kTranslate | V::kTranslate3d) {
                arguments.push(values::CreatePrimitiveFromLength(translate.XLength(), zoom));
            }
            if id == V::kTranslateY
                || (id == V::kTranslate && !translate.YLength().IsZero())
                || id == V::kTranslate3d
            {
                arguments.push(values::CreatePrimitiveFromLength(translate.YLength(), zoom));
            }
            if matches!(id, V::kTranslate3d | V::kTranslateZ) {
                arguments.push(pixels(translate.Z() / zoom as f64));
            }
            values::function(id, arguments)
        }
        kind @ (T::kRotateX | T::kRotateY | T::kRotateZ | T::kRotate3D | T::kRotate) => {
            let rotate = unsafe { &*(downcast(operation) as *const foundation::RotateTransformOperation) };
            let id = match kind {
                T::kRotateX => V::kRotateX,
                T::kRotateY => V::kRotateY,
                T::kRotateZ => V::kRotateZ,
                T::kRotate3D => V::kRotate3d,
                _ => V::kRotate,
            };
            let mut arguments = Vec::new();
            if id == V::kRotate3d {
                arguments.push(number(rotate.X()));
                arguments.push(number(rotate.Y()));
                arguments.push(number(rotate.Z()));
            }
            arguments.push(degrees(rotate.Angle()));
            values::function(id, arguments)
        }
        T::kSkewX | T::kSkewY | T::kSkew => {
            let skew = unsafe { &*(downcast(operation) as *const foundation::SkewTransformOperation) };
            match operation.GetType() {
                T::kSkewX => values::function(V::kSkewX, vec![degrees(skew.AngleX())]),
                T::kSkewY => values::function(V::kSkewY, vec![degrees(skew.AngleY())]),
                _ => values::function(V::kSkew, vec![degrees(skew.AngleX()), degrees(skew.AngleY())]),
            }
        }
        T::kPerspective => {
            let perspective =
                unsafe { &*(downcast(operation) as *const foundation::PerspectiveTransformOperation) };
            values::function(
                V::kPerspective,
                vec![match perspective.Perspective() {
                    Some(length) => pixels(length / zoom as f64),
                    None => Ident(V::kNone),
                }],
            )
        }
        T::kMatrix => {
            let matrix = unsafe { &*(downcast(operation) as *const foundation::MatrixTransformOperation) };
            ValueForTransform(matrix.Matrix(), zoom, false)
        }
        T::kMatrix3D => {
            let matrix = unsafe { &*(downcast(operation) as *const foundation::Matrix3DTransformOperation) };
            ValueForTransform(&matrix.Matrix(), zoom, true)
        }
        // kRotateAroundOrigin / kInterpolated: the operation applied to a
        // 0x0 box, as a matrix.
        T::kRotateAroundOrigin | T::kInterpolated => {
            let mut matrix = gfx::Transform::default();
            operation.Apply(&mut matrix, size);
            ValueForTransform(&matrix, zoom, false)
        }
    }
}

// longhands_custom.cc:3849-3894; css_value_id_mappings.h (EDisplay).
fn DisplayValue(style: &ComputedStyle) -> Result<ValueRef, ComputedStyleValueError> {
    use EDisplay as D;
    let ids: &[V] = match style.Display() {
        D::kLayoutCustom | D::kInlineLayoutCustom => {
            return Err(ComputedStyleValueError::UnsupportedProperty(P::kDisplay))
        }
        D::kBlockMath => &[V::kBlock, V::kMath],
        D::kBlockRuby => &[V::kBlock, V::kRuby],
        D::kInlineListItem => &[V::kInline, V::kListItem],
        D::kFlowRootListItem => &[V::kFlowRoot, V::kListItem],
        D::kInlineFlowRootListItem => &[V::kInline, V::kFlowRoot, V::kListItem],
        value => {
            return Ok(Ident(match value {
                D::kInline => V::kInline,
                D::kBlock => V::kBlock,
                D::kListItem => V::kListItem,
                D::kInlineBlock => V::kInlineBlock,
                D::kTable => V::kTable,
                D::kInlineTable => V::kInlineTable,
                D::kTableRowGroup => V::kTableRowGroup,
                D::kTableHeaderGroup => V::kTableHeaderGroup,
                D::kTableFooterGroup => V::kTableFooterGroup,
                D::kTableRow => V::kTableRow,
                D::kTableColumnGroup => V::kTableColumnGroup,
                D::kTableColumn => V::kTableColumn,
                D::kTableCell => V::kTableCell,
                D::kTableCaption => V::kTableCaption,
                D::kWebkitBox => V::kWebkitBox,
                D::kWebkitInlineBox => V::kWebkitInlineBox,
                D::kFlex => V::kFlex,
                D::kInlineFlex => V::kInlineFlex,
                D::kGrid => V::kGrid,
                D::kInlineGrid => V::kInlineGrid,
                D::kContents => V::kContents,
                D::kFlowRoot => V::kFlowRoot,
                D::kNone => V::kNone,
                D::kMath => V::kMath,
                D::kRuby => V::kRuby,
                D::kRubyText => V::kRubyText,
                D::kGridLanes => V::kGridLanes,
                D::kInlineGridLanes => V::kInlineGridLanes,
                _ => unreachable!(),
            }))
        }
    };
    Ok(List(ids.iter().copied().map(Ident).collect()))
}

/// The box-model, flex and sides-shorthand properties (Blink
/// longhands_custom.cc / shorthands_custom.cc CSSValueFromComputedStyleInternal,
/// line ranges per arm). `Ok(None)` leaves the property to the main dispatch.
fn BoxModelValue(
    property: P,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Result<Option<ValueRef>, ComputedStyleValueError> {
    use foundation::Length;
    let side = |property: P| match property {
        P::kMarginTop | P::kPaddingTop | P::kTop => 0,
        P::kMarginRight | P::kPaddingRight | P::kRight => 1,
        P::kMarginBottom | P::kPaddingBottom | P::kBottom => 2,
        _ => 3,
    };
    Ok(Some(style_model::match_css_property!(property, {
        // longhands_custom.cc:12417-12430 (Width), 5232-5245 (Height):
        // the resolved value is the layout object's UsedBoxSize.
        P::kWidth | P::kHeight => {
            let width = property == P::kWidth;
            match layout_object.and_then(|object| object.used_size) {
                Some(size) if Resolved(options) => UnzoomedPixels(size[!width as usize]),
                _ => utils::ZoomAdjustedPixelValueForLength(
                    if width { style.Width() } else { style.Height() },
                    style,
                ),
            }
        },
        // longhands_custom.cc:7189-7234 (MinHeight, MinWidth);
        // computed_style_utils.cc:750-756 MinWidthOrMinHeightAuto.
        P::kMinWidth | P::kMinHeight => {
            let length: &Length = if property == P::kMinWidth {
                style.MinWidth()
            } else {
                style.MinHeight()
            };
            if length.IsAuto() {
                if !Resolved(options)
                    || (style.IsFlexOrGridOrCustomItem() && !style.IsEnsuredInDisplayNone())
                {
                    Ident(V::kAuto)
                } else {
                    utils::ZoomAdjustedPixelValue(0.0, style)
                }
            } else {
                utils::ZoomAdjustedPixelValueForLength(length, style)
            }
        },
        // longhands_custom.cc:7140-7170 (MaxHeight, MaxWidth).
        P::kMaxWidth | P::kMaxHeight => {
            let length: &Length = if property == P::kMaxWidth {
                style.MaxWidth()
            } else {
                style.MaxHeight()
            };
            if length.IsNone() {
                Ident(V::kNone)
            } else {
                utils::ZoomAdjustedPixelValueForLength(length, style)
            }
        },
        // longhands_custom.cc:6796-6866 (MarginLeft..MarginTop): a box's
        // non-fixed margin resolves to LayoutBox::MarginOutsets.
        P::kMarginTop | P::kMarginRight | P::kMarginBottom | P::kMarginLeft => {
            let length: &Length = match property {
                P::kMarginTop => style.MarginTop(),
                P::kMarginRight => style.MarginRight(),
                P::kMarginBottom => style.MarginBottom(),
                _ => style.MarginLeft(),
            };
            match layout_object.and_then(|object| object.margin_outsets) {
                Some(outsets) if !length.IsFixed() => UnzoomedPixels(outsets[side(property)]),
                _ => utils::ZoomAdjustedPixelValueForLength(length, style),
            }
        },
        // longhands_custom.cc:7964-8038 (PaddingLeft..PaddingTop): a box's
        // non-fixed padding resolves to LayoutBox::ComputedPaddingOutsets.
        P::kPaddingTop | P::kPaddingRight | P::kPaddingBottom | P::kPaddingLeft => {
            let length: &Length = match property {
                P::kPaddingTop => style.PaddingTop(),
                P::kPaddingRight => style.PaddingRight(),
                P::kPaddingBottom => style.PaddingBottom(),
                _ => style.PaddingLeft(),
            };
            match layout_object.and_then(|object| object.padding_outsets) {
                Some(outsets) if !length.IsFixed() => UnzoomedPixels(outsets[side(property)]),
                _ => utils::ZoomAdjustedPixelValueForLength(length, style),
            }
        },
        // longhands_custom.cc:10387-10394 (Top, and Left/Right/Bottom);
        // computed_style_utils.cc:758-893 ValueForPositionOffset: the
        // computed value without a (positioned) layout object, for the
        // computed phase and for fixed offsets; otherwise the used inset
        // Layout resolved for the positioned object (out-of-flow insets,
        // sticky constraints, relative offsets).
        P::kTop | P::kRight | P::kBottom | P::kLeft => {
            let length: &Length = match property {
                P::kTop => style.Top(),
                P::kRight => style.Right(),
                P::kBottom => style.Bottom(),
                _ => style.Left(),
            };
            let used = layout_object
                .filter(|_| Resolved(options) && !length.IsFixed())
                .and_then(|object| object.position_offsets[side(property)]);
            match used {
                Some(inset) => UnzoomedPixels(inset),
                None => utils::ZoomAdjustedPixelValueForLength(length, style),
            }
        },
        // GridTemplateColumns/Rows::CSSValueFromComputedStyleInternal;
        // computed_style_utils.cc:2121-2246 ValueForGridTrackList. A grid
        // container's resolved value is its used track sizes in px. The
        // named-line collectors, subgrid listing and the computed-value
        // serialization are not translated yet: those stay unsupported.
        P::kGridTemplateColumns | P::kGridTemplateRows => {
            let columns = property == P::kGridTemplateColumns;
            let computed = if columns {
                style.GridTemplateColumns()
            } else {
                style.GridTemplateRows()
            };
            let container_tracks = layout_object.and_then(|object| object.GridTrackSizes(columns));
            let track_list = computed.GetTrackList();
            if computed.IsSubgriddedAxis() {
                return Err(ComputedStyleValueError::UnsupportedProperty(property));
            }
            // Blink computed_style_utils.cc:2131-2140,2175-2179. An
            // empty grid axis has one grid line. The stacking axis has
            // no grid lines and serializes as an empty list.
            use layout_style::style::grid_enums::GridTrackSizingDirection::{kForColumns, kForRows};
            let direction = if columns { kForColumns } else { kForRows };
            let is_track_list_empty = track_list.RepeaterCount() == 0
                && container_tracks.is_none_or(|tracks| tracks.is_empty())
                && (!style.IsDisplayGridLanes() || style.HasGridTrackAxis(direction));
            if is_track_list_empty
                || (!style.IsDisplayGridLanes() && track_list.HasIntrinsicSizedRepeater())
            {
                Ident(V::kNone)
            } else {
                match container_tracks {
                    Some(tracks)
                        if computed.GetOrderedNamedGridLines().empty()
                            && computed.GetOrderedAutoRepeatNamedGridLines().empty() =>
                    {
                        List(tracks.iter().map(|&size| UnzoomedPixels(size)).collect())
                    }
                    _ => return Err(ComputedStyleValueError::UnsupportedProperty(property)),
                }
            }
        },
        // longhands_custom.cc:12710-12720.
        P::kZIndex => {
            if style.HasAutoZIndex() {
                Ident(V::kAuto)
            } else {
                values::numeric(style.ZIndex() as f64, UnitType::kInteger)
            }
        },
        // longhands_custom.cc:11025-11031; css_identifier_value_mappings.h
        // CSSIdentifierValue(AppearanceValue).
        P::kAppearance => {
            use layout_style::style::appearance::AppearanceValue as A;
            Ident(match style.Appearance() {
                A::kNone => V::kNone,
                A::kAuto => V::kAuto,
                A::kCheckbox => V::kCheckbox,
                A::kRadio => V::kRadio,
                A::kButton => V::kButton,
                A::kListbox => V::kListbox,
                A::kMediaControl => V::kInternalMediaControl,
                A::kMenulist => V::kMenulist,
                A::kMenulistButton => V::kMenulistButton,
                A::kMeter => V::kMeter,
                A::kProgressBar => V::kProgressBar,
                A::kSliderVertical => V::kSliderVertical,
                A::kSearchField => V::kSearchfield,
                A::kTextField => V::kTextfield,
                A::kTextArea => V::kTextarea,
                A::kBaseSelect => V::kBaseSelect,
                A::kBase => V::kBase,
                // Internal part appearances have no CSS keyword (NOTREACHED).
                _ => return Err(ComputedStyleValueError::UnsupportedProperty(property)),
            })
        },
        // longhands_custom.cc:4276-4300.
        P::kFlexWrap => {
            use layout_style::style::computed_style_constants::FlexWrapMode as W;
            let data = style.FlexWrap();
            match (data.IsBalanced(), data.GetWrapMode()) {
                (false, W::kNowrap) => Ident(V::kNowrap),
                (false, W::kWrap) => Ident(V::kWrap),
                (false, W::kWrapReverse) => Ident(V::kWrapReverse),
                (true, W::kWrapReverse) => List(vec![Ident(V::kWrapReverse), Ident(V::kBalance)]),
                (true, _) => Ident(V::kBalance),
            }
        },
        // longhands_custom.cc:8626-8632 (RowGap), 2605-2611 (ColumnGap);
        // computed_style_utils.cc:4951-4958 ValueForGapLength.
        P::kRowGap | P::kColumnGap => {
            let gap = if property == P::kRowGap {
                style.RowGap()
            } else {
                style.ColumnGap()
            };
            match gap {
                None => Ident(V::kNormal),
                Some(length) => utils::ZoomAdjustedPixelValueForLength(length, style),
            }
        },
        // shorthands_custom.cc:4318 (Margin), 4591 (Padding), 4115 (Inset),
        // 1137 (BorderWidth), 1097 (BorderStyle), 706 (BorderColor), 4973
        // (ScrollMargin), 5033 (ScrollPadding):
        // computed_style_utils.cc:4696-4740 ValuesForSidesShorthand.
        P::kMargin
        | P::kPadding
        | P::kInset
        | P::kBorderWidth
        | P::kBorderStyle
        | P::kBorderColor
        | P::kScrollMargin
        | P::kScrollPadding => {
            let longhands = style_model::property_metadata::ShorthandFor(property);
            let mut sides = Vec::with_capacity(4);
            for &id in &longhands[..4] {
                sides.push(CSSValueFromComputedStyleWithLayoutObject(
                    id,
                    style,
                    layout_object,
                    options,
                )?);
            }
            let (top, right, bottom, left) = (&sides[0], &sides[1], &sides[2], &sides[3]);
            let show_left = **right != **left;
            let show_bottom = **top != **bottom || show_left;
            let show_right = **top != **right || show_bottom;
            let mut list = vec![top.clone()];
            if show_right {
                list.push(right.clone());
            }
            if show_bottom {
                list.push(bottom.clone());
            }
            if show_left {
                list.push(left.clone());
            }
            List(list)
        },
        // shorthands_custom.cc:3043-3050 (Flex):
        // computed_style_utils.cc:4091-4105 ValuesForShorthandProperty.
        P::kFlex => {
            let mut list = Vec::new();
            for &id in style_model::property_metadata::ShorthandFor(property) {
                list.push(CSSValueFromComputedStyleWithLayoutObject(
                    id,
                    style,
                    layout_object,
                    options,
                )?);
            }
            List(list)
        },
        // shorthands_custom.cc:3604-3611 (Gap):
        // computed_style_utils.cc:4356-4370 ValuesForGapShorthand.
        P::kGap => {
            let longhands = style_model::property_metadata::ShorthandFor(property);
            Value::Shared(CSSValuePayload::kValuePairClass(values::CSSValuePair {
                first: CSSValueFromComputedStyleWithLayoutObject(
                    longhands[0],
                    style,
                    layout_object,
                    options,
                )?,
                second: CSSValueFromComputedStyleWithLayoutObject(
                    longhands[1],
                    style,
                    layout_object,
                    options,
                )?,
                drop_identical: true,
            }))
        },
        // shorthands_custom.cc:4515-4527 (Overflow).
        P::kOverflow => {
            let x = CSSValueFromComputedStyleWithLayoutObject(
                P::kOverflowX,
                style,
                layout_object,
                options,
            )?;
            let y = CSSValueFromComputedStyleWithLayoutObject(
                P::kOverflowY,
                style,
                layout_object,
                options,
            )?;
            let mut list = vec![x.clone()];
            if *x != *y {
                list.push(y);
            }
            List(list)
        },
        _ => return Ok(None),
    })))
}