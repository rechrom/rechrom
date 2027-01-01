// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/shorthands/shorthands_custom.cc
// (Background 525-532, BorderBlockColor 564-572, BorderBlock 599-614,
// BorderBlockStyle 646-654, BorderBlockWidth 666-674, BorderBottom 686-694,
// Border 752-769, BorderInlineColor 838-846, BorderInline 873-888,
// BorderInlineStyle 920-928, BorderInlineWidth 940-948, BorderLeft 960-968,
// BorderRadius 1015-1021, BorderRight 1033-1041, BorderTop 1117-1125,
// ColumnRule 1175-1183, Columns 1991-2042, Container 2102-2109, CornerShape
// 2781-2786, FlexFlow 3063-3071, Font 3292-3298, FontVariant 3464-3471,
// FontSynthesis 3567-3574, GridArea 3685-3693, GridColumn 3724-3732, Grid
// 3923-3930, GridRow 4021-4029, GridTemplate 4071-4079, InsetBlock 4091-4099,
// InsetInline 4139-4147, ListStyle 4265-4273, MarginBlock 4290-4298,
// MarginInline 4343-4351, Marker 4377-4391, Outline 4495-4503,
// OverscrollBehavior 4539-4551, PaddingBlock 4563-4571, PaddingInline
// 4611-4619, PageBreakAfter 4640-4646, PageBreakBefore 4667-4673,
// PageBreakInside 4693-4699, PlaceContent 4755-4763, PlaceItems 4814-4822,
// PlaceSelf 4873-4881, PositionTry 4925-4941, ScrollMarginBlock 4953-4961,
// ScrollMarginInline 4993-5001, ScrollPaddingBlock 5013-5021,
// ScrollPaddingInline 5053-5061, CSSValueForTimelineShorthand 5172-5206,
// ScrollTimeline 5221-5230, TextWrap 5309-5327, Transition 5598-5669,
// ViewTimeline 5682-5692, WebkitColumnBreakAfter 5712-5719,
// WebkitColumnBreakBefore 5739-5746, WebkitColumnBreakInside 5766-5773,
// TextBox 6301-6336, TextEmphasis 6348-6356, WebkitTextStroke 6468-6476,
// WhiteSpace 6533-6558, Animation 291-298, AnimationRange 497-513
// CSSValueFromComputedStyleInternal); core/css/properties/
// computed_style_utils.cc (ValuesForBackgroundShorthand 351-385 and its
// fill-layer helpers 260-331, GetValueListForGapRule 423-452,
// ValueForFontStretchAsKeyword 1376-1414, ValueForFont 1523-1633,
// SingleValueForTimelineShorthand 2899-2913, ValuesForBorderRadiusCorner
// 3042-3059, ValueForCornerShape 3070-3075, ValueForCornerShapeShorthand
// 3077-3101, ValueForBorderRadiusShorthand 3628-3690, ValueForPageBreakBetween
// 4025-4039, ValueForWebkitColumnBreakBetween 4044-4061,
// ValueForPageBreakInside 4065-4075, ValueForWebkitColumnBreakInside
// 4079-4089, ValuesForShorthandProperty 4091-4104,
// ValueForGapDecorationRuleShorthand 4245-4354, ValuesForGridShorthand
// 4373-4402, ValuesForGridAreaShorthand 4404-4455, ValuesForGridLineShorthand
// 4457-4480, ValuesForGridTemplateShorthand 4482-4531,
// ValuesForInlineBlockShorthand 4742-4761, ValuesForPlaceShorthand 4763-4778,
// ValuesForFontVariantProperty 4808-4865, ExpandNoneLigaturesValue,
// ValuesForFontSynthesisProperty 4867-4916, ValuesForContainerShorthand
// 4918-4949).
//! The resolved values of the shorthands: font, font-variant,
//! font-synthesis, border and its sides (physical and logical), background,
//! the inline/block and place pairs, border-radius, column-rule, columns,
//! container, grid and its placement shorthands, list-style, outline,
//! marker, overscroll-behavior, position-try, text-wrap, white-space,
//! text-box, the legacy break aliases, corner-shape, timelines,
//! transition and animation. Chromium's `nullptr` (a shorthand that cannot
//! represent its longhands) is `ComputedStyleValueError::NoValue`, which
//! getComputedStyle serializes as "".
use style_parser::css_value::ValueRef;
use crate::{
    computed_layout_values::{TimelineAxisID, ValueForCustomIdentOrNone, ValueForTimelineInset},
    computed_style_utils as utils,
    css_value_from_computed_style::{
        CSSValueFromComputedStyleWithLayoutObject, ComputedStyleLayoutObject,
        ComputedStyleValueError, ComputedStyleValueOptions,
    },
    css_values::{self as values, Value},
};
use foundation::{AtomicString, Length};
use layout_style::{
    css::white_space::{EWhiteSpace, IsValidWhiteSpace},
    style::{
        computed_style::ComputedStyle,
        computed_style_constants::{
            BackgroundEdgeOrigin, EFillAttachment, EFillBox, EFillRepeat, EFillSizeType,
            TimelineAxis,
        },
        fill_layer::{FillLayer, FillSize},
        superellipse::Superellipse,
        text_box_edge::TextBoxEdgeType,
        timeline_inset::TimelineInset,
    },
};
use style_model::css_primitive_value::UnitType;
use style_parser::{
    css_repeat_value::{self, CSSRepeatValue},
    css_superellipse_value::CSSSuperellipseValue,
    css_value::CSSValuePayload,
    cssom_utils,
};
use style_values::{CSSPropertyID as P, CSSValueID as V, ETextBoxTrim, TextWrapMode, TextWrapStyle};

type Longhand<'a> = &'a dyn Fn(P) -> Result<ValueRef, ComputedStyleValueError>;

fn Ident(id: V) -> ValueRef {
    values::identifier(id)
}
fn SpaceList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Space)
}
fn SlashList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Slash)
}
fn CommaList(items: Vec<ValueRef>) -> ValueRef {
    values::list(items, values::ListSeparator::Comma)
}
/// CSSValuePair; `drop_identical` is CSSValuePair::kDropIdenticalValues.
fn Pair(first: ValueRef, second: ValueRef, drop_identical: bool) -> ValueRef {
    Value::Shared(CSSValuePayload::kValuePairClass(values::CSSValuePair {
        first,
        second,
        drop_identical,
    }))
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
) -> Result<Option<ValueRef>, ComputedStyleValueError> {
    let longhand = |id: P| CSSValueFromComputedStyleWithLayoutObject(id, style, layout_object, options);
    let longhands = style_model::property_metadata::ShorthandFor(property);
    let no_value = ComputedStyleValueError::NoValue(property);
    Ok(Some(style_model::match_css_property!(property, {
        P::kFont => ValueForFont(style, options, property)?,
        P::kFontVariant => ValuesForFontVariantProperty(property, &longhand)?,
        P::kFontSynthesis => ValuesForFontSynthesisProperty(property, &longhand)?,
        // BorderTop/Right/Bottom/Left, FlexFlow, ListStyle, Outline,
        // TextEmphasis, WebkitTextStroke: ValuesForShorthandProperty.
        P::kBorderTop
        | P::kBorderRight
        | P::kBorderBottom
        | P::kBorderLeft
        | P::kFlexFlow
        | P::kListStyle
        | P::kOutline
        | P::kTextEmphasis
        | P::kWebkitTextStroke => ValuesForShorthandProperty(longhands, &longhand)?,
        // Border: border-top's value when every side's value is equivalent,
        // else nullptr.
        P::kBorder => {
            let top = ShorthandValue(P::kBorderTop, style, layout_object, options)?
                .expect("border-top shorthand");
            for side in [P::kBorderRight, P::kBorderBottom, P::kBorderLeft] {
                let value = ShorthandValue(side, style, layout_object, options)?
                    .expect("border side shorthand");
                if *value != *top {
                    return Err(no_value);
                }
            }
            top
        },
        // border-block-start/-end, border-inline-start/-end are in the
        // `border` logical property group (css_properties.json5): Blink's
        // CSSProperty::CSSValueFromComputedStyle resolves them against the
        // style's writing direction to the physical border side shorthand.
        P::kBorderBlockStart | P::kBorderBlockEnd | P::kBorderInlineStart | P::kBorderInlineEnd => {
            let direction = style.GetWritingDirection();
            let side = match property {
                P::kBorderBlockStart => direction.BlockStart(),
                P::kBorderBlockEnd => direction.BlockEnd(),
                P::kBorderInlineStart => direction.InlineStart(),
                _ => direction.InlineEnd(),
            };
            let physical =
                [P::kBorderTop, P::kBorderRight, P::kBorderBottom, P::kBorderLeft][side as usize];
            return ShorthandValue(physical, style, layout_object, options);
        },
        // BorderBlock / BorderInline: the start side's value when both sides
        // are equivalent, else nullptr.
        P::kBorderBlock | P::kBorderInline => {
            let (start, end) = if property == P::kBorderBlock {
                (P::kBorderBlockStart, P::kBorderBlockEnd)
            } else {
                (P::kBorderInlineStart, P::kBorderInlineEnd)
            };
            let value_start = ShorthandValue(start, style, layout_object, options)?
                .expect("logical border side shorthand");
            let value_end = ShorthandValue(end, style, layout_object, options)?
                .expect("logical border side shorthand");
            if *value_start != *value_end {
                return Err(no_value);
            }
            value_start
        },
        // ValuesForInlineBlockShorthand and ValuesForPlaceShorthand: both
        // longhands as a CSSValuePair dropping identical values.
        P::kBorderBlockColor
        | P::kBorderBlockStyle
        | P::kBorderBlockWidth
        | P::kBorderInlineColor
        | P::kBorderInlineStyle
        | P::kBorderInlineWidth
        | P::kInsetBlock
        | P::kInsetInline
        | P::kMarginBlock
        | P::kMarginInline
        | P::kPaddingBlock
        | P::kPaddingInline
        | P::kScrollMarginBlock
        | P::kScrollMarginInline
        | P::kScrollPaddingBlock
        | P::kScrollPaddingInline
        | P::kPlaceContent
        | P::kPlaceItems
        | P::kPlaceSelf => Pair(longhand(longhands[0])?, longhand(longhands[1])?, true),
        P::kBorderRadius => ValueForBorderRadiusShorthand(style),
        // Blink shorthands_custom.cc:1175-1221,6087-6102,6131-6210.
        P::kColumnRule | P::kRowRule => {
            ValueForGapDecorationRuleShorthand(property, longhands, &longhand)?
        },
        P::kRule | P::kRuleWidth | P::kRuleStyle | P::kRuleColor => {
            let (column, row) = if property == P::kRule {
                (longhand(P::kColumnRule)?, longhand(P::kRowRule)?)
            } else {
                (longhand(longhands[0])?, longhand(longhands[1])?)
            };
            // computed_style_utils.cc:4671-4694. CSSRepeatValue::Equals
            // compares the counts by identity through the numeric pool.
            if column != row {
                return Err(no_value);
            }
            column
        },
        P::kColumns => {
            let width = longhand(P::kColumnWidth)?;
            let count = longhand(P::kColumnCount)?;
            let height = longhand(P::kColumnHeight)?;
            let width_is_auto = IsIdentifier(&width, V::kAuto);
            let count_is_auto = IsIdentifier(&count, V::kAuto);
            let height_is_auto = IsIdentifier(&height, V::kAuto);
            if width_is_auto && count_is_auto && height_is_auto {
                return Ok(Some(Ident(V::kAuto)));
            }
            let pre_slash = if width_is_auto && count_is_auto {
                Ident(V::kAuto)
            } else if width_is_auto {
                count
            } else if count_is_auto {
                width
            } else {
                SpaceList(vec![width, count])
            };
            if height_is_auto {
                pre_slash
            } else {
                SlashList(vec![pre_slash, height])
            }
        },
        // ValuesForContainerShorthand: the name, then the type unless
        // `normal`.
        P::kContainer => {
            let name = longhand(P::kContainerName)?;
            let container_type = longhand(P::kContainerType)?;
            let mut list = vec![name];
            if !IsIdentifier(&container_type, V::kNormal) {
                list.push(container_type);
            }
            SlashList(list)
        },
        // ValuesForGridShorthand: trailing `none` values are dropped.
        P::kGrid => {
            let mut last_index = longhands.len();
            while last_index > 1 {
                let value = longhand(longhands[last_index - 1])?;
                if !IsIdentifier(&value, V::kNone) {
                    break;
                }
                last_index -= 1;
            }
            let mut list = Vec::with_capacity(last_index);
            for &id in &longhands[..last_index] {
                list.push(longhand(id)?);
            }
            SlashList(list)
        },
        // ValuesForGridAreaShorthand.
        P::kGridArea => {
            let grid_row_start = longhand(longhands[0])?;
            let grid_column_start = longhand(longhands[1])?;
            let grid_row_end = longhand(longhands[2])?;
            let grid_column_end = longhand(longhands[3])?;
            // `grid-column-start` depends on `grid-row-start` as the
            // placement shorthands define (css-grid-2 #placement-shorthands).
            let include_column_start =
                cssom_utils::IncludeDependentGridLineEndValue(&grid_row_start, &grid_column_start);
            let include_row_end =
                cssom_utils::IncludeDependentGridLineEndValue(&grid_row_start, &grid_row_end);
            let include_column_end =
                cssom_utils::IncludeDependentGridLineEndValue(&grid_column_start, &grid_column_end);
            let mut list = vec![grid_row_start];
            if include_column_start || include_row_end || include_column_end {
                list.push(grid_column_start);
            }
            if include_row_end || include_column_end {
                list.push(grid_row_end);
            }
            if include_column_end {
                list.push(grid_column_end);
            }
            SlashList(list)
        },
        // ValuesForGridLineShorthand.
        P::kGridColumn | P::kGridRow => {
            let line_start = longhand(longhands[0])?;
            let line_end = longhand(longhands[1])?;
            let include_end = cssom_utils::IncludeDependentGridLineEndValue(&line_start, &line_end);
            let mut list = vec![line_start];
            if include_end {
                list.push(line_end);
            }
            SlashList(list)
        },
        // ValuesForGridTemplateShorthand: the computed track lists (not the
        // used ones), falling back to the longhand value for implicit tracks.
        P::kGridTemplate => {
            let template_rows_computed = crate::computed_layout_values::GridTrackListForGridTemplate(
                false,
                style,
                layout_object,
                property,
            )?;
            let template_columns_computed =
                crate::computed_layout_values::GridTrackListForGridTemplate(
                    true,
                    style,
                    layout_object,
                    property,
                )?;
            let template_row_values = longhand(longhands[0])?;
            let template_column_values = longhand(longhands[1])?;
            let template_area_values = longhand(longhands[2])?;
            cssom_utils::ComputedValueForGridTemplateShorthand(
                if cssom_utils::IsEmptyValueList(&template_rows_computed) {
                    template_row_values
                } else {
                    template_rows_computed
                },
                if cssom_utils::IsEmptyValueList(&template_columns_computed) {
                    template_column_values
                } else {
                    template_columns_computed
                },
                Some(template_area_values),
            )
        },
        // Marker: marker-start when all three markers are equivalent
        // (ValueForSVGResource), else nullptr.
        P::kMarker => {
            let marker_start = longhand(P::kMarkerStart)?;
            if *marker_start != *longhand(P::kMarkerMid)? || *marker_start != *longhand(P::kMarkerEnd)?
            {
                return Err(no_value);
            }
            marker_start
        },
        // OverscrollBehavior: x, then y when it differs.
        P::kOverscrollBehavior => {
            let x = longhand(P::kOverscrollBehaviorX)?;
            let y = longhand(P::kOverscrollBehaviorY)?;
            let mut list = vec![x.clone()];
            if *x != *y {
                list.push(y);
            }
            SpaceList(list)
        },
        // PositionTry: a non-initial position-try-order, then the fallbacks
        // (ValueForPositionTryFallbacks, or `none`).
        P::kPositionTry => {
            let mut list = Vec::new();
            let order = longhand(P::kPositionTryOrder)?;
            if !IsIdentifier(&order, V::kNormal) {
                list.push(order);
            }
            list.push(longhand(P::kPositionTryFallbacks)?);
            SpaceList(list)
        },
        // TextWrap: the mode when the style is initial (`auto`), the style
        // when the mode is initial (`wrap`), else both.
        P::kTextWrap => {
            let mode = longhand(P::kTextWrapMode)?;
            if style.GetTextWrapStyle() == TextWrapStyle::kAuto {
                mode
            } else {
                let wrap_style = longhand(P::kTextWrapStyle)?;
                if style.GetTextWrapMode() == TextWrapMode::kWrap {
                    wrap_style
                } else {
                    SpaceList(vec![mode, wrap_style])
                }
            }
        },
        P::kWhiteSpace => ValueForWhiteSpace(style, &longhand)?,
        P::kTextBox => ValueForTextBox(style, &longhand)?,
        // PageBreakAfter/Before: ValueForPageBreakBetween over break-after /
        // break-before.
        P::kPageBreakAfter | P::kPageBreakBefore => {
            let value = longhand(if property == P::kPageBreakAfter {
                P::kBreakAfter
            } else {
                P::kBreakBefore
            })?;
            match IdentifierID(&value) {
                Some(V::kAvoidColumn | V::kColumn | V::kRecto | V::kVerso | V::kAvoidPage) => {
                    return Err(no_value)
                }
                Some(V::kPage) => Ident(V::kAlways),
                _ => value,
            }
        },
        // WebkitColumnBreakAfter/Before: ValueForWebkitColumnBreakBetween.
        P::kWebkitColumnBreakAfter | P::kWebkitColumnBreakBefore => {
            let value = longhand(if property == P::kWebkitColumnBreakAfter {
                P::kBreakAfter
            } else {
                P::kBreakBefore
            })?;
            match IdentifierID(&value) {
                Some(
                    V::kAvoidPage | V::kLeft | V::kPage | V::kRecto | V::kRight | V::kVerso,
                ) => return Err(no_value),
                Some(V::kColumn) => Ident(V::kAlways),
                Some(V::kAvoidColumn) => Ident(V::kAvoid),
                _ => value,
            }
        },
        // PageBreakInside: ValueForPageBreakInside over break-inside.
        P::kPageBreakInside => {
            let value = longhand(P::kBreakInside)?;
            match IdentifierID(&value) {
                Some(V::kAvoidColumn) => return Err(no_value),
                Some(V::kAvoidPage) => Ident(V::kAvoid),
                _ => value,
            }
        },
        // WebkitColumnBreakInside: ValueForWebkitColumnBreakInside.
        P::kWebkitColumnBreakInside => {
            let value = longhand(P::kBreakInside)?;
            match IdentifierID(&value) {
                Some(V::kAvoidPage) => return Err(no_value),
                Some(V::kAvoidColumn) => Ident(V::kAvoid),
                _ => value,
            }
        },
        P::kCornerShape => ValueForCornerShapeShorthand(style),
        P::kScrollTimeline => CSSValueForTimelineShorthand(
            style.ScrollTimelineName(),
            style.ScrollTimelineAxis(),
            None,
            style,
        ),
        P::kViewTimeline => CSSValueForTimelineShorthand(
            style.ViewTimelineName(),
            style.ViewTimelineAxis(),
            Some(style.ViewTimelineInset().as_slice()),
            style,
        ),
        P::kTransition => crate::computed_animation_values::TransitionShorthandValue(style),
        P::kAnimation => crate::computed_animation_values::AnimationShorthandValue(style)?,
        P::kAnimationRange => crate::computed_animation_values::AnimationRangeShorthandValue(style)?,
        P::kBackground => ValuesForBackgroundShorthand(style, options, &longhand)?,
        _ => return Ok(None),
    })))
}

// computed_style_utils.cc:4091-4104 ValuesForShorthandProperty.
fn ValuesForShorthandProperty(
    longhands: &[P],
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
    let mut list = Vec::with_capacity(longhands.len());
    for &id in longhands {
        list.push(longhand(id)?);
    }
    Ok(SpaceList(list))
}

// computed_style_utils.cc:3042-3059 ValuesForBorderRadiusCorner: the
// horizontal and vertical radius (percentages unzoomed).
fn ValuesForBorderRadiusCorner(radius: (&Length, &Length), style: &ComputedStyle) -> [ValueRef; 2] {
    let value = |length: &Length| {
        if length.IsPercent() {
            values::numeric(length.PercentValue() as f64, UnitType::kPercentage)
        } else {
            utils::ZoomAdjustedPixelValueForLength(length, style)
        }
    };
    [value(radius.0), value(radius.1)]
}

// computed_style_utils.cc:3628-3690 ValueForBorderRadiusShorthand.
fn ValueForBorderRadiusShorthand(style: &ComputedStyle) -> ValueRef {
    let top_left = style.BorderTopLeftRadius();
    let top_right = style.BorderTopRightRadius();
    let bottom_right = style.BorderBottomRightRadius();
    let bottom_left = style.BorderBottomLeftRadius();

    let show_horizontal_bottom_left = top_right.Width() != bottom_left.Width();
    let show_horizontal_bottom_right =
        show_horizontal_bottom_left || bottom_right.Width() != top_left.Width();
    let show_horizontal_top_right =
        show_horizontal_bottom_right || top_right.Width() != top_left.Width();

    let show_vertical_bottom_left = top_right.Height() != bottom_left.Height();
    let show_vertical_bottom_right =
        show_vertical_bottom_left || bottom_right.Height() != top_left.Height();
    let show_vertical_top_right =
        show_vertical_bottom_right || top_right.Height() != top_left.Height();

    let [top_left_x, top_left_y] =
        ValuesForBorderRadiusCorner((top_left.Width(), top_left.Height()), style);
    let [top_right_x, top_right_y] =
        ValuesForBorderRadiusCorner((top_right.Width(), top_right.Height()), style);
    let [bottom_right_x, bottom_right_y] =
        ValuesForBorderRadiusCorner((bottom_right.Width(), bottom_right.Height()), style);
    let [bottom_left_x, bottom_left_y] =
        ValuesForBorderRadiusCorner((bottom_left.Width(), bottom_left.Height()), style);

    let mut horizontal_radii = vec![top_left_x];
    if show_horizontal_top_right {
        horizontal_radii.push(top_right_x);
    }
    if show_horizontal_bottom_right {
        horizontal_radii.push(bottom_right_x);
    }
    if show_horizontal_bottom_left {
        horizontal_radii.push(bottom_left_x);
    }
    let horizontal_radii = SpaceList(horizontal_radii);

    let mut vertical_radii = vec![top_left_y];
    if show_vertical_top_right {
        vertical_radii.push(top_right_y);
    }
    if show_vertical_bottom_right {
        vertical_radii.push(bottom_right_y);
    }
    if show_vertical_bottom_left {
        vertical_radii.push(bottom_left_y);
    }
    let vertical_radii = SpaceList(vertical_radii);

    let mut list = vec![horizontal_radii.clone()];
    if *vertical_radii != *horizontal_radii {
        list.push(vertical_radii);
    }
    SlashList(list)
}

fn AsValueList(value: &Value) -> Option<&values::CSSValueList> {
    match value.Payload() {
        CSSValuePayload::kValueListClass(list) => Some(list),
        _ => None,
    }
}
fn AsRepeat(value: &Value) -> Option<&CSSRepeatValue> {
    match value.Payload() {
        CSSValuePayload::kRepeatClass(repeat) => Some(repeat),
        _ => None,
    }
}

// computed_style_utils.cc:423-452 GetValueListForGapRule: a <gap-rule>
// [ <line-width> || <line-style> || <color> ] in its shortest form.
fn GetValueListForGapRule(width_value: &ValueRef, style_value: &ValueRef, color_value: &ValueRef) -> ValueRef {
    let mut result_list = Vec::new();
    if !IsIdentifier(width_value, V::kMedium) && !width_value.IsInitialValue() {
        result_list.push(width_value.clone());
    }
    if !IsIdentifier(style_value, V::kNone) && !style_value.IsInitialValue() {
        result_list.push(style_value.clone());
    }
    if !IsIdentifier(color_value, V::kCurrentcolor) && !color_value.IsInitialValue() {
        result_list.push(color_value.clone());
    }
    if result_list.is_empty() {
        result_list.push(Ident(V::kMedium));
    }
    SpaceList(result_list)
}

// computed_style_utils.cc:4245-4354 ValueForGapDecorationRuleShorthand
// The width, style and color lists zipped into <gap-rule>s,
// rebuilding repeat() segments; nullptr when the lists do not align.
fn ValueForGapDecorationRuleShorthand(
    property: P,
    longhands: &[P],
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
    let no_value = ComputedStyleValueError::NoValue(property);
    let width = longhand(longhands[0])?;
    let style = longhand(longhands[1])?;
    let color = longhand(longhands[2])?;
    // The gap decoration longhands are always CSSValueLists.
    let (Some(width_values), Some(style_values), Some(color_values)) =
        (AsValueList(&width), AsValueList(&style), AsValueList(&color))
    else {
        return Err(no_value);
    };
    let count = width_values.length();
    // If the longhands differ in length, return nullptr.
    if count != style_values.length() || count != color_values.length() {
        return Err(no_value);
    }
    let mut result = Vec::with_capacity(count);
    for i in 0..count {
        let style_repeat_value = AsRepeat(style_values.Item(i));
        let color_repeat_value = AsRepeat(color_values.Item(i));
        if let Some(width_repeat_value) = AsRepeat(width_values.Item(i)) {
            // Rebuild repeat(<integer>|auto, <gap-rule>#) from the three
            // repeat() values.
            let (Some(style_repeat_value), Some(color_repeat_value)) =
                (style_repeat_value, color_repeat_value)
            else {
                return Err(no_value);
            };
            let is_auto_repeat_value = width_repeat_value.IsAutoRepeatValue();
            if is_auto_repeat_value != style_repeat_value.IsAutoRepeatValue()
                || is_auto_repeat_value != color_repeat_value.IsAutoRepeatValue()
            {
                return Err(no_value);
            }
            let repetitions = width_repeat_value.RepetitionsValue().cloned();
            if let Some(repetitions) = &repetitions {
                let equivalent = |other: &CSSRepeatValue| {
                    other.RepetitionsValue().is_some_and(|value| **value == **repetitions)
                };
                if !equivalent(style_repeat_value) || !equivalent(color_repeat_value) {
                    return Err(no_value);
                }
            }
            let widths = width_repeat_value.Values();
            let styles = style_repeat_value.Values();
            let colors = color_repeat_value.Values();
            let rules_count = widths.length();
            if rules_count != styles.length() || rules_count != colors.length() {
                return Err(no_value);
            }
            let repeated_gap_rules = (0..rules_count)
                .map(|j| GetValueListForGapRule(widths.Item(j), styles.Item(j), colors.Item(j)))
                .collect();
            result.push(css_repeat_value::repeat(repetitions, CommaList(repeated_gap_rules)));
        } else {
            // A simple gap rule: width, style and color.
            if style_repeat_value.is_some() || color_repeat_value.is_some() {
                return Err(no_value);
            }
            result.push(GetValueListForGapRule(
                width_values.Item(i),
                style_values.Item(i),
                color_values.Item(i),
            ));
        }
    }
    Ok(CommaList(result))
}

// shorthands_custom.cc:6533-6558 WhiteSpace: a pre-defined keyword when the
// longhands form one, else the non-initial longhands.
fn ValueForWhiteSpace(
    style: &ComputedStyle,
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
    let whitespace = style.WhiteSpace();
    if IsValidWhiteSpace(whitespace) {
        // css_value_id_mappings.h PlatformEnumToCSSValueID(EWhiteSpace).
        const KEYWORDS: [(EWhiteSpace, V); 6] = [
            (EWhiteSpace::kNormal, V::kNormal),
            (EWhiteSpace::kNowrap, V::kNowrap),
            (EWhiteSpace::kPre, V::kPre),
            (EWhiteSpace::kPreLine, V::kPreLine),
            (EWhiteSpace::kPreWrap, V::kPreWrap),
            (EWhiteSpace::kBreakSpaces, V::kBreakSpaces),
        ];
        let id = KEYWORDS
            .iter()
            .find(|(value, _)| *value == whitespace)
            .map(|&(_, id)| id)
            .expect("valid white-space keyword");
        return Ok(Ident(id));
    }
    let mut list = Vec::new();
    let collapse = longhand(P::kWhiteSpaceCollapse)?;
    // ComputedStyleInitialValues::InitialWhiteSpaceCollapse: collapse.
    if !IsIdentifier(&collapse, V::kCollapse) {
        list.push(collapse);
    }
    if style.GetTextWrapMode() != TextWrapMode::kWrap {
        list.push(longhand(P::kTextWrapMode)?);
    }
    Ok(SpaceList(list))
}

// css_value_id_mappings.h CSSIdentifierValue(TextBoxEdge::Type).
fn TextBoxEdgeTypeID(edge_type: TextBoxEdgeType) -> Option<V> {
    [
        (TextBoxEdgeType::kAuto, V::kAuto),
        (TextBoxEdgeType::kText, V::kText),
        (TextBoxEdgeType::kCap, V::kCap),
        (TextBoxEdgeType::kEx, V::kEx),
        (TextBoxEdgeType::kAlphabetic, V::kAlphabetic),
    ]
    .iter()
    .find(|(value, _)| *value == edge_type)
    .map(|&(_, id)| id)
}

// shorthands_custom.cc:6301-6336 TextBox.
fn ValueForTextBox(
    style: &ComputedStyle,
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
    let trim = style.TextBoxTrim();
    let edge = style.GetTextBoxEdge();
    // If `text-box-edge: auto`, produce `normal` or `<text-box-trim>`.
    if edge.IsAuto() {
        if trim == ETextBoxTrim::kNone {
            return Ok(Ident(V::kNormal));
        }
        return longhand(P::kTextBoxTrim);
    }
    let edge_ident = |edge_type: TextBoxEdgeType| {
        TextBoxEdgeTypeID(edge_type)
            .map(Ident)
            .ok_or(ComputedStyleValueError::UnsupportedProperty(P::kTextBox))
    };
    let edge_value = if edge.IsUnderDefault() {
        edge_ident(*edge.Over())?
    } else {
        SpaceList(vec![edge_ident(*edge.Over())?, edge_ident(*edge.Under())?])
    };
    // Omit `text-box-trim` if `trim-both`, not when it's initial.
    if trim == ETextBoxTrim::kTrimBoth {
        return Ok(edge_value);
    }
    Ok(SpaceList(vec![longhand(P::kTextBoxTrim)?, edge_value]))
}

// computed_style_utils.cc:3070-3075 ValueForCornerShape.
fn ValueForCornerShape(superellipse: &Superellipse) -> ValueRef {
    Value::Shared(CSSValuePayload::kSuperellipseClass(CSSSuperellipseValue::new(
        values::numeric(superellipse.Parameter(), UnitType::kNumber),
    ).into()))
}

// computed_style_utils.cc:3077-3101 ValueForCornerShapeShorthand.
fn ValueForCornerShapeShorthand(style: &ComputedStyle) -> ValueRef {
    let top_left = style.CornerTopLeftShape();
    let top_right = style.CornerTopRightShape();
    let bottom_right = style.CornerBottomRightShape();
    let bottom_left = style.CornerBottomLeftShape();
    let show_bottom_left = top_right != bottom_left;
    let show_bottom_right = show_bottom_left || bottom_right != top_left;
    let show_top_right = show_bottom_right || top_right != top_left;
    let mut list = vec![ValueForCornerShape(top_left)];
    if show_top_right {
        list.push(ValueForCornerShape(top_right));
    }
    if show_bottom_right {
        list.push(ValueForCornerShape(bottom_right));
    }
    if show_bottom_left {
        list.push(ValueForCornerShape(bottom_left));
    }
    SpaceList(list)
}

// computed_style_utils.cc:2899-2913 SingleValueForTimelineShorthand.
fn SingleValueForTimelineShorthand(
    name: &AtomicString,
    axis: TimelineAxis,
    inset: Option<&TimelineInset>,
    style: &ComputedStyle,
) -> ValueRef {
    let mut list = vec![ValueForCustomIdentOrNone(name)];
    if axis != TimelineAxis::kBlock {
        list.push(Ident(TimelineAxisID(axis)));
    }
    if let Some(inset) = inset.filter(|inset| **inset != TimelineInset::default()) {
        list.push(ValueForTimelineInset(inset, style));
    }
    SpaceList(list)
}

// shorthands_custom.cc:5172-5206 CSSValueForTimelineShorthand (ScrollTimeline,
// ViewTimeline): an empty list when the axis or inset list cannot be
// paired with the names.
fn CSSValueForTimelineShorthand(
    name_vector: &[AtomicString],
    axis_vector: &[TimelineAxis],
    inset_vector: Option<&[TimelineInset]>,
    style: &ComputedStyle,
) -> ValueRef {
    let name_length = if name_vector.is_empty() {
        1
    } else {
        name_vector.len()
    };
    let axis_is_initial =
        axis_vector.is_empty() || (axis_vector.len() == 1 && axis_vector[0] == TimelineAxis::kBlock);
    let inset_is_initial = inset_vector.is_none_or(|insets| {
        insets.is_empty() || (insets.len() == 1 && insets[0] == TimelineInset::default())
    });
    if (!axis_is_initial && axis_vector.len() != name_length)
        || inset_vector.is_some_and(|insets| !inset_is_initial && insets.len() != name_length)
    {
        return CommaList(Vec::new());
    }
    let null_atom = AtomicString::default();
    let mut list = Vec::with_capacity(name_length);
    for i in 0..name_length {
        let name = if name_vector.is_empty() {
            &null_atom
        } else {
            &name_vector[i]
        };
        let axis = if axis_is_initial {
            TimelineAxis::kBlock
        } else {
            axis_vector[i]
        };
        let inset = inset_vector
            .filter(|insets| !insets.is_empty())
            .map(|insets| &insets[if inset_is_initial { 0 } else { i }]);
        list.push(SingleValueForTimelineShorthand(name, axis, inset, style));
    }
    CommaList(list)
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

fn AppendIfNotNormal(list: &mut Vec<ValueRef>, value: ValueRef) {
    if !IsIdentifier(&value, V::kNormal) {
        list.push(value);
    }
}

// computed_style_utils.cc:1523-1633 ValueForFont.
fn ValueForFont(
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
    property: P,
) -> Result<ValueRef, ComputedStyleValueError> {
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
fn ExpandNoneLigaturesValue() -> ValueRef {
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
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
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
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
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
    longhand: Longhand<'_>,
) -> Result<ValueRef, ComputedStyleValueError> {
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

/// The layer image's StyleImage::ComputedCSSValue, or `none`.
fn FillImageValue(
    layer: &FillLayer,
    style: &ComputedStyle,
    options: ComputedStyleValueOptions,
) -> Result<ValueRef, ComputedStyleValueError> {
    crate::computed_effect_values::ComputedImage(layer.GetImage(), style, options, P::kBackground)
}

// computed_style_utils.cc:324-331 ValueForFillRepeat.
pub(crate) fn ValueForFillRepeat(layer: &FillLayer) -> ValueRef {
    let axis = |repeat: EFillRepeat| {
        Ident(match repeat {
            EFillRepeat::kRepeatFill => V::kRepeat,
            EFillRepeat::kNoRepeatFill => V::kNoRepeat,
            EFillRepeat::kRoundFill => V::kRound,
            EFillRepeat::kSpaceFill => V::kSpace,
        })
    };
    let repeat = layer.Repeat();
    Value::Shared(CSSValuePayload::kRepeatStyleClass(
        values::CSSRepeatStyleValue {
            x: axis(repeat.x),
            y: axis(repeat.y),
        },
    ))
}

// computed_style_utils.cc:296-322 CreatePositionListForLayer for
// background-position.
pub(crate) fn CreatePositionListForLayer(layer: &FillLayer, style: &ComputedStyle) -> ValueRef {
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
pub(crate) fn ValueForFillSize(fill_size: &FillSize, style: &ComputedStyle) -> ValueRef {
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
    Value::Shared(CSSValuePayload::kValuePairClass(values::CSSValuePair {
        first: utils::ZoomAdjustedPixelValueForLength(width, style),
        second: utils::ZoomAdjustedPixelValueForLength(height, style),
        drop_identical: false,
    }))
}

// css_identifier_value_mappings.h CSSIdentifierValue(EFillBox).
pub(crate) fn FillBoxIdent(fill_box: EFillBox) -> Result<ValueRef, ComputedStyleValueError> {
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
