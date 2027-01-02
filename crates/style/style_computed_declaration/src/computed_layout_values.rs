// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/css/properties/longhands/longhands_custom.cc
// CSSValueFromComputedStyleInternal of PositionAnchor 231-250,
// PositionVisibility 303-323, TimelineTriggerName 724-746, ColumnRuleColor
// 2635-2651, RowRuleColor 2683-2689, ColumnRuleStyle 2706-2712, RowRuleStyle
// 2723-2729, ColumnRuleWidth 2758-2764, RowRuleWidth 2792-2798, D 3591-3600,
// Fill 4112-4118, GridAutoColumns 4941-4948, GridAutoFlow 4985-5014,
// GridAutoRows 5030-5037, GridColumnEnd/Start 5043-5057, GridRowEnd/Start
// 5091-5105, GridTemplateAreas 5136-5147, PositionArea 5403-5409, LineClamp
// 6477-6511, MarkerEnd/Mid/Start 6960-7018, ViewTransitionName 8079-8098,
// ViewTransitionClass 8114-8127, PaintOrder 8228-8246, PerspectiveOrigin
// 8300-8327, PositionTryFallbacks 8345-8355, ScrollTimelineAxis 9187-9207,
// ScrollTimelineName 9219-9238, Stroke 9531-9537, StrokeDasharray 9596-9603,
// StrokeDashoffset 9615-9622, StrokeWidth 9678-9686, TextSizeAdjust
// 10208-10219, TextSpacingTrim 10221-10228, TextUnderlinePosition
// 10309-10350, TextUnderlineOffset 10363-10370, TransformOrigin 10515-10542,
// ViewTimelineAxis 10858-10878, ViewTimelineInset 10890-10910,
// ViewTimelineName 10922-10941, HyphenateCharacter 11234-11243,
// WebkitLineClamp 11266-11275, TextEmphasisColor 11884-11891,
// TextEmphasisPosition 11960-11987, TextEmphasisStyle 12030-12054,
// TimelineScope 12229-12245, TriggerScope 12247-12253, Overlay 12279-12294;
// core/css/properties/computed_style_utils.cc (SpecifiedValueForGridTrackSize
// 1635-1666, OrderedNamedLinesCollector 1670-1857, AddValuesForNamedGridLines
// AtIndex 1859-1882, ValueForGridAutoTrackList 1884-1899, PopulateNonRepeater
// 1942-1958, PopulateAutoRepeater 1960-2010, PopulateIntegerRepeater
// 2013-2060, PopulateGridTrackListComputedValues 2062-2117,
// ValueForGridTrackList 2121-2246, ValueForGridPosition 2261-2292,
// ValueForTimelineInset 2888-2897, ReferenceBoxForTransform 3370-3379,
// StrokeDashArrayToCSSValueList 3692-3706, ValueForSVGPaint 3708-3737,
// ValueForSVGResource 3739-3746, ValueForGapDecoration*DataList 3751-3854,
// ValueForCustomIdentOrNone 4975-4986, PositionAreaSpanToCSSValueID
// 5027-5092, SimplifyPositionAreaValueID 5094-5123, ToUnambiguousBlock/Inline
// 5125-5169, ValueForPositionArea 5173-5216, ValueForPositionTryFallbacks
// 5252-5275); core/style/paint_order_array.h:31-110.
//! Computed values of the grid, SVG paint, anchor positioning, timeline, gap
//! rule and text-decoration-adjacent longhands, and the layout-box resolved
//! transform-origin / perspective-origin.
use style_parser::css_value::ValueRef;
use crate::{
    computed_animation_values::CustomIdent,
    computed_style_utils as utils,
    css_value_from_computed_style::{
        ComputedStyleLayoutObject, ComputedStyleValueError, ComputedStyleValueOptions,
    },
    css_values::{self as values, Value},
};
use foundation::{AtomicString, LayoutUnit, Length};
use layout_style::style::{
    computed_grid_track_list::UsedGridTracks,
    grid_enums::GridTrackSizingDirection::{kForColumns, kForRows},
    computed_style::ComputedStyle,
    computed_style_constants::{
        EPaintOrder, EPaintOrderType, GridAutoFlow, PositionVisibility, TextEmphasisPosition,
        TextUnderlinePosition, TimelineAxis, TryTactic,
    },
    gap_data::{GapRepeatedValues, GapValue},
    gap_data_list::GapDataList,
    grid_position::GridPosition,
    grid_track_list::{GridTrackList, GridTrackRepeatType},
    grid_track_size::{GridTrackSize, GridTrackSizeType},
    ordered_named_grid_lines::OrderedNamedGridLines,
    position_area::{PositionArea, PositionAreaRegion},
    style_position_anchor::Type as PositionAnchorType,
    svg_paint::{SVGPaint, SVGPaintType},
    timeline_inset::TimelineInset,
};
use style_model::css_primitive_value::UnitType;
use style_parser::css_value::CSSValuePayload;
use style_values::{
    CSSPropertyID as P, CSSValueID as V, EBlockEllipsis, EBorderStyle, EContinue, EOverlay,
    TextEmphasisFill, TextEmphasisMark,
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
fn Number(value: f64) -> ValueRef {
    values::numeric(value, UnitType::kNumber)
}
fn StringValue(value: &AtomicString) -> ValueRef {
    values::string(foundation::String::from(value.Utf8().as_str()))
}
fn Uri(url: &AtomicString) -> ValueRef {
    values::uri(foundation::String::from(url.Utf8().as_str()))
}

/// The longhands this module serializes; `None` leaves the property to the
/// rest of the dispatch.
pub(crate) fn LayoutValue(
    property: P,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    options: ComputedStyleValueOptions,
) -> Option<Result<ValueRef, ComputedStyleValueError>> {
    Some(Ok(style_model::match_css_property!(property, {
        // ---- Grid ----
        // longhands_custom.cc:4941-4948,5030-5037.
        P::kGridAutoColumns => ValueForGridAutoTrackList(style.GridAutoColumns(), style),
        P::kGridAutoRows => ValueForGridAutoTrackList(style.GridAutoRows(), style),
        // longhands_custom.cc:4985-5014.
        P::kGridAutoFlow => {
            let flow = style.GetGridAutoFlow();
            let mut list = Vec::new();
            match flow {
                GridAutoFlow::kAutoFlowRow => list.push(Ident(V::kRow)),
                GridAutoFlow::kAutoFlowColumn | GridAutoFlow::kAutoFlowColumnDense => {
                    list.push(Ident(V::kColumn))
                }
                _ => {}
            }
            if matches!(flow, GridAutoFlow::kAutoFlowRowDense | GridAutoFlow::kAutoFlowColumnDense) {
                list.push(Ident(V::kDense));
            }
            SpaceList(list)
        },
        // longhands_custom.cc:5043-5057,5091-5105.
        P::kGridColumnStart => ValueForGridPosition(style.GridColumnStart()),
        P::kGridColumnEnd => ValueForGridPosition(style.GridColumnEnd()),
        P::kGridRowStart => ValueForGridPosition(style.GridRowStart()),
        P::kGridRowEnd => ValueForGridPosition(style.GridRowEnd()),
        // longhands_custom.cc:5136-5147.
        P::kGridTemplateAreas => match unsafe { style.GridTemplateAreas().Get().as_ref() } {
            Some(areas) => Value::Shared(CSSValuePayload::kGridTemplateAreasClass(
                values::CSSGridTemplateAreasValue {
                    grid_area_map: areas.named_areas.clone(),
                    row_count: areas.row_count,
                    column_count: areas.column_count,
                }.into(),
            )),
            None => Ident(V::kNone),
        },
        P::kGridTemplateColumns | P::kGridTemplateRows => {
            ValueForGridTrackList(property == P::kGridTemplateColumns, style, layout_object, false)
        },

        // ---- SVG paint ----
        // longhands_custom.cc:4112-4118,9531-9537.
        P::kFill => ValueForSVGPaint(style.FillPaint(), style),
        P::kStroke => ValueForSVGPaint(style.StrokePaint(), style),
        // longhands_custom.cc:9678-9686: stored unzoomed, serialized without
        // zoom.
        P::kStrokeWidth => Value::Create(style.StrokeWidth().length(), 1.0),
        // computed_style_utils.cc:3692-3706 StrokeDashArrayToCSSValueList.
        P::kStrokeDasharray => match unsafe { style.StrokeDashArray().as_ref() } {
            None => Ident(V::kNone),
            Some(dashes) => CommaList(
                dashes
                    .iter()
                    .map(|dash: &Length| utils::ZoomAdjustedPixelValueForLength(dash, style))
                    .collect(),
            ),
        },
        // longhands_custom.cc:9615-9622.
        P::kStrokeDashoffset => {
            utils::ZoomAdjustedPixelValueForLength(style.StrokeDashOffset(), style)
        },
        // computed_style_utils.cc:3739-3746 ValueForSVGResource.
        P::kMarkerStart | P::kMarkerMid | P::kMarkerEnd => {
            let resource = match property {
                P::kMarkerStart => style.MarkerStartResource(),
                P::kMarkerMid => style.MarkerMidResource(),
                _ => style.MarkerEndResource(),
            };
            match unsafe { resource.as_ref() } {
                Some(resource) => Uri(resource.Url()),
                None => Ident(V::kNone),
            }
        },
        // longhands_custom.cc:8228-8246; paint_order_array.h.
        P::kPaintOrder => {
            let paint_order = style.PaintOrder();
            if paint_order == EPaintOrder::kPaintOrderNormal {
                Ident(V::kNormal)
            } else {
                let order = PaintOrderArray(paint_order);
                SpaceList(
                    order[..PaintOrderCanonicalLength(paint_order)]
                        .iter()
                        .map(|paint_type| {
                            Ident(match paint_type {
                                EPaintOrderType::PT_FILL => V::kFill,
                                EPaintOrderType::PT_STROKE => V::kStroke,
                                EPaintOrderType::PT_MARKERS => V::kMarkers,
                                EPaintOrderType::PT_NONE => V::kNone,
                            })
                        })
                        .collect(),
                )
            }
        },
        // longhands_custom.cc:3591-3600; style_path.cc:44-47.
        P::kD => match unsafe { style.D().as_ref() } {
            Some(path) => crate::computed_path_values::ValueForStylePath(path),
            None => Ident(V::kNone),
        },

        // ---- Anchor positioning ----
        // longhands_custom.cc:231-250.
        P::kPositionAnchor => {
            let anchor = style.PositionAnchor();
            match anchor.GetType() {
                PositionAnchorType::kNone => Ident(V::kNone),
                PositionAnchorType::kAuto => Ident(V::kAuto),
                PositionAnchorType::kName => values::scoped_custom_ident(anchor.GetName()),
                PositionAnchorType::kNormal => Ident(V::kNormal),
            }
        },
        // longhands_custom.cc:5403-5409.
        P::kPositionArea => ValueForPositionArea(style.GetPositionArea()),
        // longhands_custom.cc:8345-8355;
        // computed_style_utils.cc:5252-5275 ValueForPositionTryFallbacks.
        P::kPositionTryFallbacks => {
            match unsafe { style.GetPositionTryFallbacks().Get().as_ref() } {
                None => Ident(V::kNone),
                Some(fallbacks) => {
                    let mut list = Vec::new();
                    for fallback in fallbacks.GetFallbacks().iter() {
                        if !fallback.GetPositionArea().IsNone() {
                            list.push(ValueForPositionArea(fallback.GetPositionArea()));
                            continue;
                        }
                        let mut value = Vec::new();
                        if let Some(name) = unsafe { fallback.GetPositionTryName().as_ref() } {
                            value.push(values::scoped_custom_ident(name));
                        }
                        for &tactic in fallback.GetTryTactic().iter() {
                            if tactic != TryTactic::kNone {
                                value.push(Ident(TryTacticID(tactic)));
                            }
                        }
                        list.push(SpaceList(value));
                    }
                    CommaList(list)
                }
            }
        },
        // longhands_custom.cc:303-323.
        P::kPositionVisibility => {
            let visibility = style.GetPositionVisibility();
            if visibility == PositionVisibility::kAlways {
                Ident(V::kAlways)
            } else {
                let has = |flag: PositionVisibility| {
                    visibility.value() & flag.value() == flag.value()
                };
                let mut list = Vec::new();
                if has(PositionVisibility::kAnchorsVisible) {
                    list.push(Ident(V::kAnchorsVisible));
                }
                if has(PositionVisibility::kNoOverflow) {
                    list.push(Ident(V::kNoOverflow));
                }
                SpaceList(list)
            }
        },
        // longhands_custom.cc:12279-12294 (OverlayGlobalRuleRemoval is
        // stable): only an element in the top layer reports its overlay.
        P::kOverlay => {
            if layout_object.is_some_and(|object| object.in_top_layer) {
                Ident(match style.Overlay() {
                    EOverlay::kNone => V::kNone,
                    EOverlay::kAuto => V::kAuto,
                })
            } else {
                Ident(V::kNone)
            }
        },

        // ---- Scroll / view timelines and triggers ----
        // longhands_custom.cc:9187-9207,10858-10878.
        P::kScrollTimelineAxis | P::kViewTimelineAxis => {
            let axes = if property == P::kScrollTimelineAxis {
                style.ScrollTimelineAxis()
            } else {
                style.ViewTimelineAxis()
            };
            if axes.is_empty() {
                CommaList(vec![Ident(V::kBlock)])
            } else {
                CommaList(axes.iter().map(|&axis| Ident(TimelineAxisID(axis))).collect())
            }
        },
        // longhands_custom.cc:9219-9238,10922-10941.
        P::kScrollTimelineName | P::kViewTimelineName => {
            let names = if property == P::kScrollTimelineName {
                style.ScrollTimelineName()
            } else {
                style.ViewTimelineName()
            };
            if names.is_empty() {
                CommaList(vec![Ident(V::kNone)])
            } else {
                CommaList(names.iter().map(ValueForCustomIdentOrNone).collect())
            }
        },
        // longhands_custom.cc:10890-10910.
        P::kViewTimelineInset => {
            let insets = style.ViewTimelineInset();
            if insets.is_empty() {
                CommaList(vec![Ident(V::kAuto)])
            } else {
                CommaList(insets.iter().map(|inset| ValueForTimelineInset(inset, style)).collect())
            }
        },
        // longhands_custom.cc:12229-12245.
        P::kTimelineScope => {
            let scope = style.TimelineScope();
            if scope.IsNone() {
                Ident(V::kNone)
            } else if scope.IsAll() {
                Ident(V::kAll)
            } else {
                CommaList(scope.Names().iter().map(CustomIdent).collect())
            }
        },
        // longhands_custom.cc:12247-12253 (ValueForNameScope).
        P::kTriggerScope => crate::computed_alignment_values::NameScope(style.TriggerScope()),
        // longhands_custom.cc:724-746.
        P::kTimelineTriggerName => match unsafe { style.Animations().Get().as_ref() } {
            Some(data) if !data.TimelineTriggerNameList().is_empty() => CommaList(
                data.TimelineTriggerNameList()
                    .iter()
                    .map(|name| match unsafe { name.Get().as_ref() } {
                        Some(name) => ValueForCustomIdentOrNone(name.GetName()),
                        None => Ident(V::kNone),
                    })
                    .collect(),
            ),
            _ => Ident(V::kNone),
        },

        // ---- Column and row rules ----
        // longhands_custom.cc:2635-2651 (ColumnRuleColor), 2683-2689
        // (RowRuleColor): ValueForGapDecorationColorDataList.
        P::kColumnRuleColor | P::kRowRuleColor => {
            let colors = if property == P::kColumnRuleColor {
                style.ColumnRuleColor()
            } else {
                style.RowRuleColor()
            };
            // Only column-rule-color takes the :visited single color.
            if options.allow_visited_style
                && property == P::kColumnRuleColor
                && colors.HasSingleValue()
            {
                return Some(Err(ComputedStyleValueError::VisitedColor(property)));
            }
            ValueForGapDecorationPropertyDataList(colors, |color| {
                utils::CurrentColorOrValidColor(style, color)
            })
        },
        // longhands_custom.cc:2706-2729: ValueForGapDecorationStyleDataList.
        P::kColumnRuleStyle | P::kRowRuleStyle => ValueForGapDecorationPropertyDataList(
            if property == P::kColumnRuleStyle {
                style.ColumnRuleStyle()
            } else {
                style.RowRuleStyle()
            },
            |&border_style| Ident(BorderStyleID(border_style)),
        ),
        // longhands_custom.cc:2758-2798: ValueForGapDecorationWidthDataList.
        P::kColumnRuleWidth | P::kRowRuleWidth => ValueForGapDecorationPropertyDataList(
            if property == P::kColumnRuleWidth {
                style.ColumnRuleWidth()
            } else {
                style.RowRuleWidth()
            },
            |&width| utils::ZoomAdjustedPixelValue(width as f64, style),
        ),

        // ---- Text ----
        // longhands_custom.cc:11884-11891.
        P::kTextEmphasisColor => utils::CurrentColorOrValidColor(style, style.TextEmphasisColor()),
        // longhands_custom.cc:11960-11987 (TextEmphasisPositionAuto is
        // experimental: `auto` serializes as the empty list).
        P::kTextEmphasisPosition => SpaceList(match style.GetTextEmphasisPosition() {
            TextEmphasisPosition::kOverRight => vec![Ident(V::kOver)],
            TextEmphasisPosition::kOverLeft => vec![Ident(V::kOver), Ident(V::kLeft)],
            TextEmphasisPosition::kUnderRight => vec![Ident(V::kUnder)],
            TextEmphasisPosition::kUnderLeft => vec![Ident(V::kUnder), Ident(V::kLeft)],
            TextEmphasisPosition::kAuto => vec![],
        }),
        // longhands_custom.cc:12030-12054.
        P::kTextEmphasisStyle => match style.GetTextEmphasisMark() {
            TextEmphasisMark::kNone => Ident(V::kNone),
            TextEmphasisMark::kCustom => StringValue(style.TextEmphasisCustomMark()),
            // NOTREACHED: kAuto is resolved before computed style.
            TextEmphasisMark::kAuto => {
                return Some(Err(ComputedStyleValueError::UnsupportedProperty(property)))
            }
            mark => {
                let mut list = Vec::new();
                if style.GetTextEmphasisFill() != TextEmphasisFill::kFilled {
                    list.push(Ident(V::kOpen));
                }
                list.push(Ident(match mark {
                    TextEmphasisMark::kDot => V::kDot,
                    TextEmphasisMark::kCircle => V::kCircle,
                    TextEmphasisMark::kDoubleCircle => V::kDoubleCircle,
                    TextEmphasisMark::kTriangle => V::kTriangle,
                    _ => V::kSesame,
                }));
                SpaceList(list)
            }
        },
        // longhands_custom.cc:10309-10350.
        P::kTextUnderlinePosition => {
            let position = style.GetTextUnderlinePosition();
            let bits = position.value();
            let has = |flag: TextUnderlinePosition| bits & flag.value() == flag.value();
            if bits == TextUnderlinePosition::kAuto.value() {
                Ident(V::kAuto)
            } else if bits == TextUnderlinePosition::kFromFont.value() {
                Ident(V::kFromFont)
            } else if bits == TextUnderlinePosition::kUnder.value() {
                Ident(V::kUnder)
            } else if bits == TextUnderlinePosition::kLeft.value() {
                Ident(V::kLeft)
            } else if bits == TextUnderlinePosition::kRight.value() {
                Ident(V::kRight)
            } else {
                let mut list = Vec::new();
                if has(TextUnderlinePosition::kFromFont) {
                    list.push(Ident(V::kFromFont));
                } else {
                    list.push(Ident(V::kUnder));
                }
                if has(TextUnderlinePosition::kLeft) {
                    list.push(Ident(V::kLeft));
                }
                if has(TextUnderlinePosition::kRight) {
                    list.push(Ident(V::kRight));
                }
                SpaceList(list)
            }
        },
        // longhands_custom.cc:10363-10370.
        P::kTextUnderlineOffset => {
            utils::ZoomAdjustedPixelValueForLength(style.TextUnderlineOffset(), style)
        },
        // longhands_custom.cc:10208-10219.
        P::kTextSizeAdjust => {
            let adjust = style.GetTextSizeAdjust();
            if adjust.IsAuto() {
                Ident(V::kAuto)
            } else {
                values::numeric(adjust.Multiplier() as f64 * 100.0, UnitType::kPercentage)
            }
        },
        // longhands_custom.cc:10221-10228; css_value_id_mappings.h
        // (TextSpacingTrim).
        P::kTextSpacingTrim => {
            use font_contracts::description::TextSpacingTrim as T;
            Ident(match style.GetFontDescription().GetTextSpacingTrim() {
                T::kNormal => V::kNormal,
                T::kSpaceAll => V::kSpaceAll,
                T::kSpaceFirst => V::kSpaceFirst,
                T::kTrimStart => V::kTrimStart,
            })
        },
        // longhands_custom.cc:11234-11243.
        P::kHyphenateCharacter => {
            let hyphenation = style.HyphenationString();
            if hyphenation.IsNull() {
                Ident(V::kAuto)
            } else {
                StringValue(hyphenation)
            }
        },
        // longhands_custom.cc:6477-6511.
        P::kLineClamp => {
            if style.Continue() == EContinue::kNormal {
                Ident(V::kNone)
            } else {
                let max_lines = style.MaxLines();
                let mut list = Vec::new();
                if !max_lines.IsAutoValue()
                    || style.LineClampInternalBlockEllipsis() == EBlockEllipsis::kEllipsis
                {
                    if max_lines.Lines() != 0 {
                        list.push(values::numeric(max_lines.Lines() as f64, UnitType::kInteger));
                    }
                    if max_lines.HasAutoKeyword() {
                        list.push(Ident(V::kAuto));
                    }
                }
                if style.LineClampInternalBlockEllipsis() != EBlockEllipsis::kEllipsis {
                    list.push(Ident(match style.BlockEllipsis() {
                        EBlockEllipsis::kEllipsis => V::kEllipsis,
                        EBlockEllipsis::kNoEllipsis => V::kNoEllipsis,
                    }));
                }
                if style.Continue() == EContinue::kWebkitLegacy {
                    list.push(Ident(V::kWebkitLegacy));
                }
                SpaceList(list)
            }
        },
        // longhands_custom.cc:11266-11275.
        P::kWebkitLineClamp => {
            if style.WebkitLineClamp() == 0 {
                Ident(V::kNone)
            } else {
                Number(style.WebkitLineClamp() as f64)
            }
        },

        // ---- View transitions ----
        // longhands_custom.cc:8079-8098.
        P::kViewTransitionName => match unsafe { style.ViewTransitionName().Get().as_ref() } {
            None => Ident(V::kNone),
            Some(name) if name.IsAuto() => Ident(V::kAuto),
            Some(name) if name.IsMatchElement() => Ident(V::kMatchElement),
            Some(name) => CustomIdent(&name.CustomName()),
        },
        // longhands_custom.cc:8114-8127.
        P::kViewTransitionClass => {
            match style.ViewTransitionClass().GetNonNull() {
                Some(names) if !unsafe { names.as_ref() }.GetNames().is_empty() => SpaceList(
                    unsafe { names.as_ref() }
                        .GetNames()
                        .iter()
                        .map(|name| values::scoped_custom_ident(unsafe { &*name.Get() }))
                        .collect(),
                ),
                _ => Ident(V::kNone),
            }
        },

        // ---- Layout-box resolved origins ----
        // longhands_custom.cc:10515-10542 with a layout object: the origin
        // resolves against ComputedStyleUtils::ReferenceBoxForTransform
        // (computed_style_utils.cc:3370-3379), the border box of a LayoutBox
        // and an empty rect otherwise. Without one, the computed form is
        // serialized by computed_misc_values.
        P::kTransformOrigin => {
            let object = layout_object?;
            let [width, height] = ZoomedBorderBoxSize(object, style);
            let origin = style.GetTransformOrigin();
            let mut list = vec![
                utils::ZoomAdjustedPixelValue(
                    foundation::FloatValueForLength(origin.X(), width as f32) as f64,
                    style,
                ),
                utils::ZoomAdjustedPixelValue(
                    foundation::FloatValueForLength(origin.Y(), height as f32) as f64,
                    style,
                ),
            ];
            if origin.Z() != 0.0 {
                list.push(utils::ZoomAdjustedPixelValue(origin.Z() as f64, style));
            }
            SpaceList(list)
        },
        // longhands_custom.cc:8300-8327 with a layout object:
        // LayoutBox::PhysicalBorderBoxRect, an empty rect for a non-box.
        P::kPerspectiveOrigin => {
            let object = layout_object?;
            let [width, height] = ZoomedBorderBoxSize(object, style);
            let origin = style.PerspectiveOrigin();
            let resolve = |length: &Length, maximum: f64| {
                utils::ZoomAdjustedPixelValue(
                    foundation::MinimumValueForLength(length, LayoutUnit::from_f64(maximum))
                        .ToDouble(),
                    style,
                )
            };
            Pair(resolve(origin.X(), width), resolve(origin.Y(), height), false)
        },
        _ => return None,
    })))
}

/// The layout object's border box in zoomed pixels (the facts carry it
/// unzoomed); a layout object that is not a LayoutBox has an empty rect.
fn ZoomedBorderBoxSize(object: &ComputedStyleLayoutObject, style: &ComputedStyle) -> [f64; 2] {
    let zoom = style.EffectiveZoom() as f64;
    match object.border_box_size {
        Some([width, height]) => [width * zoom, height * zoom],
        None => [0.0, 0.0],
    }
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

// css_value_id_mappings.h CSSIdentifierValue(TimelineAxis).
pub(crate) fn TimelineAxisID(axis: TimelineAxis) -> V {
    match axis {
        TimelineAxis::kBlock => V::kBlock,
        TimelineAxis::kInline => V::kInline,
        TimelineAxis::kX => V::kX,
        TimelineAxis::kY => V::kY,
    }
}

// css_value_id_mappings.h CSSIdentifierValue(TryTactic).
fn TryTacticID(tactic: TryTactic) -> V {
    match tactic {
        TryTactic::kNone => V::kNone,
        TryTactic::kFlipBlock => V::kFlipBlock,
        TryTactic::kFlipInline => V::kFlipInline,
        TryTactic::kFlipStart => V::kFlipStart,
        TryTactic::kFlipX => V::kFlipX,
        TryTactic::kFlipY => V::kFlipY,
    }
}

// paint_order_array.h:58-72 PaintOrderArray::CanonicalLength.
fn PaintOrderCanonicalLength(paint_order: EPaintOrder) -> usize {
    match paint_order {
        EPaintOrder::kPaintOrderNormal
        | EPaintOrder::kPaintOrderFillStrokeMarkers
        | EPaintOrder::kPaintOrderStrokeFillMarkers
        | EPaintOrder::kPaintOrderMarkersFillStroke => 1,
        EPaintOrder::kPaintOrderFillMarkersStroke
        | EPaintOrder::kPaintOrderStrokeMarkersFill
        | EPaintOrder::kPaintOrderMarkersStrokeFill => 2,
    }
}

// paint_order_array.h:83-99 PaintOrderArray::Explode.
fn PaintOrderArray(paint_order: EPaintOrder) -> [EPaintOrderType; 3] {
    use EPaintOrderType::{PT_FILL, PT_MARKERS, PT_STROKE};
    match paint_order {
        EPaintOrder::kPaintOrderNormal | EPaintOrder::kPaintOrderFillStrokeMarkers => {
            [PT_FILL, PT_STROKE, PT_MARKERS]
        }
        EPaintOrder::kPaintOrderFillMarkersStroke => [PT_FILL, PT_MARKERS, PT_STROKE],
        EPaintOrder::kPaintOrderStrokeFillMarkers => [PT_STROKE, PT_FILL, PT_MARKERS],
        EPaintOrder::kPaintOrderStrokeMarkersFill => [PT_STROKE, PT_MARKERS, PT_FILL],
        EPaintOrder::kPaintOrderMarkersFillStroke => [PT_MARKERS, PT_FILL, PT_STROKE],
        EPaintOrder::kPaintOrderMarkersStrokeFill => [PT_MARKERS, PT_STROKE, PT_FILL],
    }
}

// computed_style_utils.cc:4975-4981 ValueForCustomIdentOrNone.
pub(crate) fn ValueForCustomIdentOrNone(ident: &AtomicString) -> ValueRef {
    if ident.empty() {
        Ident(V::kNone)
    } else {
        CustomIdent(ident)
    }
}

// computed_style_utils.cc:2888-2897 ValueForTimelineInset.
pub(crate) fn ValueForTimelineInset(inset: &TimelineInset, style: &ComputedStyle) -> ValueRef {
    Pair(
        utils::ZoomAdjustedPixelValueForLength(inset.GetStart(), style),
        utils::ZoomAdjustedPixelValueForLength(inset.GetEnd(), style),
        true,
    )
}

// computed_style_utils.cc:3708-3737 ValueForSVGPaint.
fn ValueForSVGPaint(paint: &SVGPaint, style: &ComputedStyle) -> ValueRef {
    match paint.paint_type {
        SVGPaintType::kColor => utils::CurrentColorOrValidColor(style, paint.GetColor()),
        SVGPaintType::kNone => Ident(V::kNone),
        SVGPaintType::kUriNone | SVGPaintType::kUriColor => SpaceList(vec![
            Uri(paint.GetUrl()),
            if paint.paint_type == SVGPaintType::kUriNone {
                Ident(V::kNone)
            } else {
                utils::CurrentColorOrValidColor(style, paint.GetColor())
            },
        ]),
        SVGPaintType::kUri => Uri(paint.GetUrl()),
        SVGPaintType::kContextFill => Ident(V::kContextFill),
        SVGPaintType::kContextStroke => Ident(V::kContextStroke),
    }
}

// computed_style_utils.cc:3751-3830 ValueForGapDecorationPropertyDataList
// with PopulateRepeaterGapData / PopulateNonRepeaterGapData; `value` is
// GetGapDecorationPropertyValue for T.
fn ValueForGapDecorationPropertyDataList<T: GapValue>(
    gap_data_list: &GapDataList<T>,
    value: impl Fn(&T) -> ValueRef,
) -> ValueRef {
    let mut list = Vec::new();
    for gap_data in gap_data_list.GetGapDataList().iter() {
        if gap_data.IsRepeaterData() {
            let repeater = gap_data.GetValueRepeater();
            let repetitions = (!repeater.IsAutoRepeater())
                .then(|| Number(repeater.RepeatCount() as f64));
            let repeated = repeater.RepeatedValues();
            let repeated_values =
                (0..repeated.size()).map(|index| value(repeated.at(index))).collect();
            list.push(style_parser::css_repeat_value::repeat(
                repetitions,
                CommaList(repeated_values),
            ));
        } else {
            list.push(value(&gap_data.GetValue()));
        }
    }
    CommaList(list)
}

// computed_style_utils.cc:2261-2292 ValueForGridPosition.
fn ValueForGridPosition(position: &GridPosition) -> ValueRef {
    if position.IsAuto() {
        return Ident(V::kAuto);
    }
    if position.IsNamedGridArea() {
        return CustomIdent(&position.NamedGridLine());
    }
    let named_line = position.NamedGridLine();
    let has_named_line = !named_line.IsNull();
    let mut list = Vec::new();
    if position.IsSpan() {
        list.push(Ident(V::kSpan));
        // Do not include the numeric value of 1 if followed by a line name.
        if position.SpanPosition() != 1 || !has_named_line {
            list.push(Number(position.SpanPosition() as f64));
        }
    } else {
        list.push(Number(position.IntegerPosition() as f64));
    }
    if has_named_line {
        list.push(CustomIdent(&named_line));
    }
    SpaceList(list)
}

// computed_style_utils.cc:1635-1666 SpecifiedValueForGridTrackSize.
fn SpecifiedValueForGridTrackSize(track_size: &GridTrackSize, style: &ComputedStyle) -> ValueRef {
    let length = |length: &Length| utils::ZoomAdjustedPixelValueForLength(length, style);
    match track_size.GetType() {
        GridTrackSizeType::kLengthTrackSizing => length(track_size.MinTrackBreadth()),
        GridTrackSizeType::kMinMaxTrackSizing => {
            if track_size.MinTrackBreadth().IsAuto() && track_size.MaxTrackBreadth().IsFlex() {
                return length(track_size.MaxTrackBreadth());
            }
            values::function(
                V::kMinmax,
                vec![length(track_size.MinTrackBreadth()), length(track_size.MaxTrackBreadth())],
            )
        }
        GridTrackSizeType::kFitContentTrackSizing => {
            values::function(V::kFitContent, vec![length(track_size.FitContentTrackBreadth())])
        }
    }
}

// computed_style_utils.cc:1884-1899 ValueForGridAutoTrackList.
fn ValueForGridAutoTrackList(auto_track_list: &GridTrackList, style: &ComputedStyle) -> ValueRef {
    let mut list = Vec::new();
    if auto_track_list.RepeaterCount() == 1 {
        for index in 0..auto_track_list.RepeatSize(0) {
            list.push(SpecifiedValueForGridTrackSize(
                auto_track_list.RepeatTrackSize(0, index),
                style,
            ));
        }
    }
    SpaceList(list)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NamedLinesType {
    kNamedLines,
    kAutoRepeatNamedLines,
}

// computed_style_utils.cc:1672-1768. Computed lists preserve the repeat()
// syntax. Only a used listing indexes the expanded auto-repeat pattern.
struct OrderedNamedLinesCollector<'a> {
    ordered_named_grid_lines: &'a OrderedNamedGridLines,
    ordered_named_auto_repeat_grid_lines: &'a OrderedNamedGridLines,
    is_subgridded_axis: bool,
    is_layout_grid: bool,
    insertion_point: u32,
    auto_repeat_total_tracks: u32,
    auto_repeat_track_list_length: u32,
    used: bool,
}
impl OrderedNamedLinesCollector<'_> {
    fn HasCollapsedAutoRepeatNamedLines(&self) -> bool {
        self.is_layout_grid && self.is_subgridded_axis
            && self.AutoRepeatNamedLinesCount() > 0 && self.auto_repeat_total_tracks == 0
    }

    fn IsEmpty(&self) -> bool {
        self.ordered_named_grid_lines.is_empty()
            && self.ordered_named_auto_repeat_grid_lines.is_empty()
    }
    fn AutoRepeatNamedLinesCount(&self) -> u32 {
        self.ordered_named_auto_repeat_grid_lines.len() as u32
    }
    // computed_style_utils.cc:1770-1798.
    fn AppendLines(
        &self,
        line_names: &mut Vec<ValueRef>,
        index: u32,
        kind: NamedLinesType,
        is_in_repeat: bool,
    ) {
        let lines = if kind == NamedLinesType::kAutoRepeatNamedLines {
            self.ordered_named_auto_repeat_grid_lines
        } else {
            self.ordered_named_grid_lines
        };
        let Some(lines) = lines.get(&(index as usize)) else {
            return;
        };
        for named_grid_line in lines.iter() {
            // In order to round-trip repeaters, don't insert lines from
            // repeaters if we're not in a repeater, and only add the first
            // repeat.
            let is_not_in_repeat = !is_in_repeat && !named_grid_line.is_in_repeat;
            let is_valid_repeat_line = is_in_repeat && named_grid_line.is_first_repeat;
            if self.is_layout_grid || is_not_in_repeat || is_valid_repeat_line {
                line_names.push(CustomIdent(&named_grid_line.line_name));
            }
        }
    }

    // computed_style_utils.cc:1800-1857. A boundary between two repeated
    // groups contains the end names of one and the start names of the next.
    fn CollectLineNamesForIndex(
        &self,
        names: &mut Vec<ValueRef>,
        i: u32,
        kind: NamedLinesType,
        in_repeat: bool,
    ) {
        use NamedLinesType::{kAutoRepeatNamedLines as Auto, kNamedLines as Named};
        if !self.used {
            self.AppendLines(names, i, kind, in_repeat);
            return;
        }
        let start = self.insertion_point;
        let count = self.auto_repeat_total_tracks;
        let width = self.auto_repeat_track_list_length;
        if count == 0 || i < start {
            self.AppendLines(names, i, Named, false);
        } else if i > start + count {
            self.AppendLines(names, i - count + 1, Named, false);
        } else if i == start {
            self.AppendLines(names, i, Named, false);
            self.AppendLines(names, 0, Auto, false);
        } else if i == start + count {
            self.AppendLines(names, width, Auto, false);
            self.AppendLines(names, start + 1, Named, false);
        } else {
            let offset = (i - start) % width;
            if offset == 0 {
                self.AppendLines(names, width, Auto, false);
            }
            self.AppendLines(names, offset, Auto, false);
        }
    }
}

// computed_style_utils.cc:1859-1882 AddValuesForNamedGridLinesAtIndex.
fn AddValuesForNamedGridLinesAtIndex(
    collector: &OrderedNamedLinesCollector<'_>,
    index: u32,
    list: &mut Vec<ValueRef>,
    kind: NamedLinesType,
    is_in_repeat: bool,
) {
    if index == collector.insertion_point && collector.HasCollapsedAutoRepeatNamedLines() {
        return;
    }
    if !collector.is_subgridded_axis && collector.IsEmpty() {
        return;
    }
    let mut line_names = Vec::new();
    collector.CollectLineNamesForIndex(&mut line_names, index, kind, is_in_repeat);
    // Subgridded track listings include empty lines.
    if !line_names.is_empty() || collector.is_subgridded_axis {
        list.push(values::grid_line_names(line_names));
    }
}

// computed_style_utils.cc:1942-1958 PopulateNonRepeater.
fn PopulateNonRepeater(
    list: &mut Vec<ValueRef>,
    collector: &OrderedNamedLinesCollector<'_>,
    track_list: &GridTrackList,
    repeater_index: u32,
    track_index: u32,
    style: &ComputedStyle,
) {
    AddValuesForNamedGridLinesAtIndex(collector, track_index, list, NamedLinesType::kNamedLines, false);
    if !track_list.IsSubgriddedAxis() {
        list.push(SpecifiedValueForGridTrackSize(
            track_list.RepeatTrackSize(repeater_index, 0),
            style,
        ));
    }
}

// computed_style_utils.cc:1960-2010 PopulateAutoRepeater.
fn PopulateAutoRepeater(
    list: &mut Vec<ValueRef>,
    collector: &OrderedNamedLinesCollector<'_>,
    track_list: &GridTrackList,
    repeater_index: u32,
    style: &ComputedStyle,
) {
    let repeat_type = track_list.RepeatType(repeater_index);
    let is_subgrid = track_list.IsSubgriddedAxis();
    let repeat_size = track_list.RepeatSize(repeater_index);
    let mut repeated_values = Vec::new();
    // Auto repeat named lines are in their own collection, from index 0.
    for index in 0..repeat_size {
        AddValuesForNamedGridLinesAtIndex(
            collector,
            index,
            &mut repeated_values,
            NamedLinesType::kAutoRepeatNamedLines,
            false,
        );
        if !is_subgrid {
            repeated_values.push(SpecifiedValueForGridTrackSize(
                track_list.RepeatTrackSize(repeater_index, index),
                style,
            ));
        }
    }
    // Any additional auto repeat line names after size definitions.
    for index in repeat_size..collector.AutoRepeatNamedLinesCount() {
        AddValuesForNamedGridLinesAtIndex(
            collector,
            index,
            &mut repeated_values,
            NamedLinesType::kAutoRepeatNamedLines,
            false,
        );
    }
    // Subgrids allow for empty line definitions.
    if is_subgrid && repeat_size == 0 {
        repeated_values.push(values::grid_line_names(Vec::new()));
    }
    list.push(Value::Shared(CSSValuePayload::kGridAutoRepeatClass(
        values::CSSGridAutoRepeatValue {
            kind: if repeat_type == GridTrackRepeatType::kAutoFill {
                V::kAutoFill
            } else {
                V::kAutoFit
            },
            list: values::CSSValueList::new(repeated_values, values::ListSeparator::Space),
        }.into(),
    )));
}

// computed_style_utils.cc:2013-2060 PopulateIntegerRepeater: returns the
// number of tracks populated after expanding repetitions.
fn PopulateIntegerRepeater(
    list: &mut Vec<ValueRef>,
    collector: &OrderedNamedLinesCollector<'_>,
    track_list: &GridTrackList,
    repeater_index: u32,
    track_index: u32,
    style: &ComputedStyle,
) -> u32 {
    let is_subgrid = track_list.IsSubgriddedAxis();
    let number_of_repetitions = track_list.RepeatCount(repeater_index, 0);
    let repeat_size = track_list.RepeatSize(repeater_index);
    let mut repeated_values = Vec::new();
    for index in 0..repeat_size {
        AddValuesForNamedGridLinesAtIndex(
            collector,
            track_index + index,
            &mut repeated_values,
            NamedLinesType::kNamedLines,
            true,
        );
        if !is_subgrid {
            repeated_values.push(SpecifiedValueForGridTrackSize(
                track_list.RepeatTrackSize(repeater_index, index),
                style,
            ));
        }
    }
    if !is_subgrid {
        // Standalone grids may have line names after track sizes.
        AddValuesForNamedGridLinesAtIndex(
            collector,
            track_index + repeat_size,
            &mut repeated_values,
            NamedLinesType::kNamedLines,
            true,
        );
    } else if repeat_size == 0 {
        repeated_values.push(values::grid_line_names(Vec::new()));
    }
    list.push(Value::Shared(CSSValuePayload::kGridIntegerRepeatClass(
        values::CSSGridIntegerRepeatValue {
            repetitions: Number(number_of_repetitions as f64),
            // extra_clamp = std::nullopt.
            extra_clamp: u32::MAX,
            list: values::CSSValueList::new(repeated_values, values::ListSeparator::Space),
        }.into(),
    )));
    repeat_size * number_of_repetitions
}

// computed_style_utils.cc:2062-2117 PopulateGridTrackListComputedValues.
fn PopulateGridTrackListComputedValues(
    list: &mut Vec<ValueRef>,
    collector: &OrderedNamedLinesCollector<'_>,
    track_list: &GridTrackList,
    style: &ComputedStyle,
) {
    let is_subgrid = collector.is_subgridded_axis;
    let mut track_index = 0;
    for index in 0..track_list.RepeaterCount() {
        match track_list.RepeatType(index) {
            GridTrackRepeatType::kNoRepeat => {
                PopulateNonRepeater(list, collector, track_list, index, track_index, style);
                track_index += 1;
            }
            GridTrackRepeatType::kInteger => {
                if !is_subgrid {
                    AddValuesForNamedGridLinesAtIndex(
                        collector,
                        track_index,
                        list,
                        NamedLinesType::kNamedLines,
                        false,
                    );
                }
                track_index +=
                    PopulateIntegerRepeater(list, collector, track_list, index, track_index, style);
            }
            GridTrackRepeatType::kAutoFill | GridTrackRepeatType::kAutoFit => {
                if !is_subgrid {
                    AddValuesForNamedGridLinesAtIndex(
                        collector,
                        track_index,
                        list,
                        NamedLinesType::kNamedLines,
                        false,
                    );
                }
                PopulateAutoRepeater(list, collector, track_list, index, style);
                track_index += 1;
            }
        }
    }
    if !is_subgrid {
        AddValuesForNamedGridLinesAtIndex(
            collector,
            track_index,
            list,
            NamedLinesType::kNamedLines,
            false,
        );
    }
}

// computed_style_utils.cc:1902-1940. The last grid line has no following
// track. Only explicit lines have names and only standalone axes have sizes.
fn PopulateGridTrackListUsedValues(
    list: &mut Vec<ValueRef>,
    collector: &OrderedNamedLinesCollector<'_>,
    tracks: &UsedGridTracks,
) {
    let append = |i, list: &mut Vec<ValueRef>| {
        AddValuesForNamedGridLinesAtIndex(collector, i, list, NamedLinesType::kNamedLines, false);
    };
    if let Some(span) = tracks.subgrid_span.filter(|_| collector.is_subgridded_axis) {
        let mut end = span + 1;
        if collector.HasCollapsedAutoRepeatNamedLines() && collector.insertion_point < end {
            end += 1;
        }
        for i in 0..end {
            append(i, list);
        }
        return;
    }
    for (i, &size) in tracks.sizes.iter().enumerate() {
        if let Some(line) = (i as u32).checked_sub(tracks.start_offset) {
            append(line, list);
        }
        list.push(values::numeric(size, UnitType::kPixels));
    }
    if let Some(end) = (tracks.sizes.len() as u32).checked_sub(tracks.start_offset) {
        append(end, list);
    }
}

// computed_style_utils.cc:2121-2259. Only the grid-template shorthand
// forces the computed syntax when there is a layout container.
pub(crate) fn ValueForGridTrackList(
    columns: bool,
    style: &ComputedStyle,
    layout_object: Option<&ComputedStyleLayoutObject>,
    force_computed_value: bool,
) -> ValueRef {
    let direction = if columns { kForColumns } else { kForRows };
    let computed = style.TemplateTracks(direction);
    let track_list = computed.GetTrackList();
    let container = layout_object.and_then(|object| object.GridTracks(columns));
    let mut list = Vec::new();
    if computed.IsSubgriddedAxis() {
        if container.is_some_and(|tracks| tracks.subgrid_span.is_none()) {
            return Ident(V::kNone);
        }
        list.push(Ident(V::kSubgrid));
    } else if track_list.RepeaterCount() == 0 && container.is_none_or(|tracks| {
        // An empty grid axis has one grid line. The Grid Lanes stacking
        // axis has no lines and serializes as an empty list.
        tracks.sizes.is_empty() && (!style.IsDisplayGridLanes() || style.HasGridTrackAxis(direction))
    }) {
        return Ident(V::kNone);
    }
    if !style.IsDisplayGridLanes() && track_list.HasIntrinsicSizedRepeater() {
        return Ident(V::kNone);
    }
    let used = container.filter(|_| !force_computed_value);
    let collector = OrderedNamedLinesCollector {
        ordered_named_grid_lines: computed.GetOrderedNamedGridLines(),
        ordered_named_auto_repeat_grid_lines: computed.GetOrderedAutoRepeatNamedGridLines(),
        is_subgridded_axis: computed.IsSubgriddedAxis(),
        is_layout_grid: container.is_some(),
        insertion_point: used.map_or(0, |_| computed.GetAutoRepeatInsertionPoint()),
        auto_repeat_total_tracks: used.map_or(0, |tracks| tracks.auto_repeat_tracks),
        auto_repeat_track_list_length: track_list.AutoRepeatTrackCount(),
        used: used.is_some(),
    };
    if let Some(tracks) = used {
        PopulateGridTrackListUsedValues(&mut list, &collector, tracks);
    } else {
        PopulateGridTrackListComputedValues(&mut list, &collector, track_list, style);
    }
    SpaceList(list)
}

// computed_style_utils.cc:5027-5092 PositionAreaSpanToCSSValueID;
// css_value_id_mappings.h PlatformEnumToCSSValueID(PositionAreaRegion).
fn PositionAreaSpanToCSSValueID(span_start: PositionAreaRegion, span_end: PositionAreaRegion) -> V {
    use PositionAreaRegion as R;
    if span_start == span_end {
        return match span_start {
            R::kNone => V::kNone,
            R::kAll => V::kSpanAll,
            R::kCenter => V::kCenter,
            R::kStart => V::kStart,
            R::kEnd => V::kEnd,
            R::kSelfStart => V::kSelfStart,
            R::kSelfEnd => V::kSelfEnd,
            R::kInlineStart => V::kInlineStart,
            R::kInlineEnd => V::kInlineEnd,
            R::kSelfInlineStart => V::kSelfInlineStart,
            R::kSelfInlineEnd => V::kSelfInlineEnd,
            R::kBlockStart => V::kBlockStart,
            R::kBlockEnd => V::kBlockEnd,
            R::kSelfBlockStart => V::kSelfBlockStart,
            R::kSelfBlockEnd => V::kSelfBlockEnd,
            R::kTop => V::kTop,
            R::kBottom => V::kBottom,
            R::kLeft => V::kLeft,
            R::kRight => V::kRight,
            R::kXStart => V::kXStart,
            R::kXEnd => V::kXEnd,
            R::kYStart => V::kYStart,
            R::kYEnd => V::kYEnd,
            R::kSelfXStart => V::kSelfXStart,
            R::kSelfXEnd => V::kSelfXEnd,
            R::kSelfYStart => V::kSelfYStart,
            R::kSelfYEnd => V::kSelfYEnd,
            R::kAny => V::kAny,
        };
    }
    assert!(span_start == R::kCenter || span_end == R::kCenter);
    let span_towards = if span_start == R::kCenter { span_end } else { span_start };
    match span_towards {
        R::kLeft => V::kSpanLeft,
        R::kRight => V::kSpanRight,
        R::kXStart => V::kSpanXStart,
        R::kXEnd => V::kSpanXEnd,
        R::kSelfXStart => V::kSpanSelfXStart,
        R::kSelfXEnd => V::kSpanSelfXEnd,
        R::kTop => V::kSpanTop,
        R::kBottom => V::kSpanBottom,
        R::kYStart => V::kSpanYStart,
        R::kYEnd => V::kSpanYEnd,
        R::kSelfYStart => V::kSpanSelfYStart,
        R::kSelfYEnd => V::kSpanSelfYEnd,
        R::kBlockStart => V::kSpanBlockStart,
        R::kBlockEnd => V::kSpanBlockEnd,
        R::kSelfBlockStart => V::kSpanSelfBlockStart,
        R::kSelfBlockEnd => V::kSpanSelfBlockEnd,
        R::kInlineStart => V::kSpanInlineStart,
        R::kInlineEnd => V::kSpanInlineEnd,
        R::kSelfInlineStart => V::kSpanSelfInlineStart,
        R::kSelfInlineEnd => V::kSpanSelfInlineEnd,
        R::kStart => V::kSpanStart,
        R::kEnd => V::kSpanEnd,
        R::kSelfStart => V::kSpanSelfStart,
        R::kSelfEnd => V::kSpanSelfEnd,
        R::kNone | R::kAll | R::kCenter | R::kAny => {
            unreachable!("PositionAreaSpanToCSSValueID: handled above")
        }
    }
}

// computed_style_utils.cc:5094-5123 SimplifyPositionAreaValueID.
fn SimplifyPositionAreaValueID(value: V) -> V {
    match value {
        V::kBlockStart | V::kInlineStart => V::kStart,
        V::kBlockEnd | V::kInlineEnd => V::kEnd,
        V::kSpanBlockStart | V::kSpanInlineStart => V::kSpanStart,
        V::kSpanBlockEnd | V::kSpanInlineEnd => V::kSpanEnd,
        V::kSelfBlockStart | V::kSelfInlineStart => V::kSelfStart,
        V::kSelfBlockEnd | V::kSelfInlineEnd => V::kSelfEnd,
        V::kSpanSelfBlockStart | V::kSpanSelfInlineStart => V::kSpanSelfStart,
        V::kSpanSelfBlockEnd | V::kSpanSelfInlineEnd => V::kSpanSelfEnd,
        value => value,
    }
}

// computed_style_utils.cc:5125-5146 ToUnambiguousBlock.
fn ToUnambiguousBlock(value: V) -> V {
    match value {
        V::kStart => V::kBlockStart,
        V::kEnd => V::kBlockEnd,
        V::kSpanStart => V::kSpanBlockStart,
        V::kSpanEnd => V::kSpanBlockEnd,
        V::kSelfStart => V::kSelfBlockStart,
        V::kSelfEnd => V::kSelfBlockEnd,
        V::kSpanSelfStart => V::kSpanSelfBlockStart,
        V::kSpanSelfEnd => V::kSpanSelfBlockEnd,
        value => value,
    }
}

// computed_style_utils.cc:5148-5169 ToUnambiguousInline.
fn ToUnambiguousInline(value: V) -> V {
    match value {
        V::kStart => V::kInlineStart,
        V::kEnd => V::kInlineEnd,
        V::kSpanStart => V::kSpanInlineStart,
        V::kSpanEnd => V::kSpanInlineEnd,
        V::kSelfStart => V::kSelfInlineStart,
        V::kSelfEnd => V::kSelfInlineEnd,
        V::kSpanSelfStart => V::kSpanSelfInlineStart,
        V::kSpanSelfEnd => V::kSpanSelfInlineEnd,
        value => value,
    }
}

// computed_style_utils.cc:5173-5216 ValueForPositionArea.
fn ValueForPositionArea(area: &PositionArea) -> ValueRef {
    use style_model::position_area::IsRepeatedPositionAreaValue;
    if area.FirstStart() == PositionAreaRegion::kNone {
        return Ident(V::kNone);
    }
    let mut first_keyword = PositionAreaSpanToCSSValueID(area.FirstStart(), area.FirstEnd());
    let mut second_keyword = PositionAreaSpanToCSSValueID(area.SecondStart(), area.SecondEnd());
    if IsRepeatedPositionAreaValue(first_keyword) || IsRepeatedPositionAreaValue(second_keyword) {
        if first_keyword == second_keyword {
            return Ident(first_keyword);
        }
        if first_keyword == V::kSpanAll || second_keyword == V::kSpanAll {
            // "end span-all" -> "block-end".
            first_keyword = ToUnambiguousBlock(first_keyword);
            second_keyword = ToUnambiguousInline(second_keyword);
        }
    }
    // An unambiguous keyword serializes alone if the other is span-all.
    if second_keyword == V::kSpanAll && !IsRepeatedPositionAreaValue(first_keyword) {
        return Ident(first_keyword);
    }
    if first_keyword == V::kSpanAll && !IsRepeatedPositionAreaValue(second_keyword) {
        return Ident(second_keyword);
    }
    if first_keyword != V::kSpanAll && second_keyword != V::kSpanAll {
        // "self-block-start center" -> "self-start center".
        first_keyword = SimplifyPositionAreaValueID(first_keyword);
        second_keyword = SimplifyPositionAreaValueID(second_keyword);
    }
    Pair(Ident(first_keyword), Ident(second_keyword), true)
}
