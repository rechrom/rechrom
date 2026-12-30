// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Typed stable filter, polygon/box, cursor and shape threshold consumers.
// Source audit is scoped to the direct entrypoints, filter resolver, polygon
// branch/value and geometry-box owner below. Nested math/color/image/length and
// other BasicShape collaborator bodies are NOT included; pending ledger entries
// cover them. Canonical polygon data is installed; GetPath is still unimplemented.
// Effective lines exclude comments/blanks/preprocessing/namespaces/using,
// access labels and punctuation-only lines; count multiline statements by line.
// Scope                         effective mapped omitted remaining
// Parser entrypoints/helpers           298    237      10        51
// Canonical application/converters        286    219      15        52
// Polygon value/geometry owner         108     88      20         0
// Total selected scope                692    544      45       103
// Parser: longhands_custom.cc:2276-2311,3386-3463,9266-9308;
// generated longhands.cc:2995-3000,7932-7937,15408-15413;
// css_parsing_utils.cc:546-593,813-888,1445-1450,3930-3933,3949-3954,
// 3994-4018,9170-9217. Remaining ranges: custom:3391-3429,3448,3461-3462;
// utilities:562-564,9187-9190,9193-9206. Omitted ranges: custom:3432-3440;
// utilities:838,9212 (use counters).
// Application: generated:3002-3012,5936-5949,7939-7949,15415-15423,
// 15478-15491; custom:925-931,3490-3495,3497-3502,3504-3526,4170-4175;
// style_builder_converter.cc:352-396,2750-2782;
// filter_operation_resolver.cc:47-73,128-170,174-190,192-273;
// basic_shape_functions.cc:636-653. Remaining: generated:3006-3010,
// 5940-5944,7943-7947,15482-15486; custom:3509-3520;
// converter:379-382,2757-2761; filter resolver:174-190,207-208,212-218.
// Omitted: converter:362-365,373,385-386,2753,2780;
// filter resolver:71,199,209-210,224-225,268 (metrics/diagnostics).
// Value/computed style: css_basic_shape_values.h:108-156; .cc:237-327;
// geometry_box_clip_path_operation.h:13-40. Omitted value .cc:240,
// 255-275,322-327 (DCHECK, allocation capacity, Rc-managed ownership trace).
// Stable defaults: CSSPolygonRounding, CSSShapeOutsidePathAndShapeSupport,
// CSSShapeOutsideRectAndXywhSupport=true; BasicShapeCornerRadius=false.
// Alternate flag branches, resource owners and cross-zoom reapplication remain
// in the ledgers. No property is declared complete by this selected-scope audit.
#![allow(non_snake_case)]
use crate::css_value::ValueRef;
use super::*;
use crate::{
    css_math_expression_node::CalculationResultCategory as C,
    css_math_function_value::ValueRange as R,
};
use CSSValueID::*;

mod shape_parser;
mod svg_path_byte_stream;
pub(super) use shape_parser::ShapeFunction;
fn LengthValue<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
    percent: bool,
    nonnegative: bool,
) -> Result<ValueRef, PropertyParseError> {
    if IsMathFunction(stream) {
        return ConsumeMath(
            id,
            stream,
            if percent {
                &[C::Length, C::Percent, C::LengthFunction]
            } else {
                &[C::Length]
            },
            if nonnegative { R::NonNegative } else { R::All },
        );
    }
    ConsumeLiteral(
        id,
        stream,
        mode,
        Grammar::Length {
            percent,
            nonnegative,
            quirks: false,
            keywords: &[],
        },
    )
}
fn NumberValue<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    if IsMathFunction(stream) {
        return ConsumeMath(id, stream, &[C::Number, C::Percent], R::NonNegative);
    }
    if stream.Peek().GetType() == kPercentageToken {
        let number = stream.ConsumeIncludingWhitespace().NumericValue();
        if number < 0.0 {
            return Err(invalid(id));
        }
        return Ok(values::numeric_in(number, UnitType::kPercentage, stream.ValueAllocator()));
    }
    ConsumeLiteral(id, stream, mode, Grammar::Number { nonnegative: true })
}
// cpp: css_parsing_utils.cc:813-890,3994-4018.
fn Filter<
    T: TokenStreamTokenizer,
>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
    context: &CSSParserContext,
) -> Result<ValueRef, PropertyParseError> {
    if stream.Peek().Id() == kNone {
        stream.ConsumeIncludingWhitespace();
        return Ok(values::identifier(kNone));
    }
    let mut filters = Vec::new();
    loop {
        if stream.Peek().GetType() == kUrlToken || stream.Peek().FunctionId() == Some(kUrl) {
            filters.push(values::uri_from_url_data(
                ConsumeUrl(id, stream, context)?.ok_or_else(|| invalid(id))?,
            ));
            continue;
        }
        let Some(function) = stream.Peek().FunctionId() else {
            break;
        };
        if !matches!(
            function,
            kGrayscale
                | kSepia
                | kSaturate
                | kHueRotate
                | kInvert
                | kOpacity
                | kBrightness
                | kContrast
                | kBlur
                | kDropShadow
        ) {
            break;
        }
        let mut arguments = Vec::new();
        {
            let mut guard = RestoringBlockGuard::new(stream);
            guard.ConsumeWhitespace();
            if function == kDropShadow {
                let shadow = ConsumeShadow(id, &mut guard, mode)?;
                let CSSValuePayload::kValueListClass(list) = shadow.Payload() else {
                    return Err(invalid(id));
                };
                if list.values.len() != 1 {
                    return Err(invalid(id));
                }
                arguments.push(list.values[0].clone());
            } else if !guard.AtEnd() {
                let mut value = match function {
                    kBlur => LengthValue(
                        id,
                        &mut guard,
                        CSSParserMode::kHTMLStandardMode,
                        false,
                        true,
                    )?,
                    kHueRotate => {
                        if IsMathFunction(&mut guard) {
                            ConsumeMath(id, &mut guard, &[C::Angle], R::All)?
                        } else {
                            let token = guard.Peek();
                            let unit = token.GetUnitType();
                            if token.GetType() == kNumberToken && token.NumericValue() == 0.0 {
                                guard.ConsumeIncludingWhitespace();
                                values::numeric_in(0.0, UnitType::kDegrees, guard.ValueAllocator())
                            } else if token.GetType() == kDimensionToken
                                && matches!(
                                    unit,
                                    UnitType::kDegrees
                                        | UnitType::kRadians
                                        | UnitType::kGradians
                                        | UnitType::kTurns
                                )
                            {
                                values::numeric_in(
                                    guard.ConsumeIncludingWhitespace().NumericValue(),
                                    unit,
                                    guard.ValueAllocator(),
                                )
                            } else {
                                return Err(invalid(id));
                            }
                        }
                    }
                    _ => NumberValue(id, &mut guard, mode)?,
                };
                if matches!(function, kGrayscale | kSepia | kInvert | kOpacity) {
                    if let CSSValuePayload::kNumericLiteralClass(number) = value.Payload() {
                        let maximum = if number.GetType() == UnitType::kPercentage {
                            100.0
                        } else {
                            1.0
                        };
                        if number.DoubleValue() > maximum {
                            value = values::numeric_in(maximum, number.GetType(), guard.ValueAllocator());
                        }
                    }
                }
                arguments.push(value);
            }
            if !guard.AtEnd() {
                return Err(invalid(id));
            }
            guard.Release();
        }
        stream.ConsumeWhitespace();
        filters.push(values::function_in(function, arguments, stream.ValueAllocator()));
    }
    if filters.is_empty() {
        return Err(invalid(id));
    }
    Ok(values::list_in(filters, values::ListSeparator::Space, stream.ValueAllocator()))
}
// cpp: css_parsing_utils.cc:546-592,9170-9214. Polygon rounding is stable.
pub(super) fn Polygon<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let mut wind_rule = foundation::WindRule::RULE_NONZERO;
    let mut prefix = false;
    if matches!(guard.Peek().Id(), kEvenodd | kNonzero) {
        wind_rule = if guard.ConsumeIncludingWhitespace().Id() == kEvenodd {
            foundation::WindRule::RULE_EVENODD
        } else {
            wind_rule
        };
        prefix = true;
    }
    let rounding_radius = if guard.Peek().Id() == kRound {
        guard.ConsumeIncludingWhitespace();
        prefix = true;
        Some(LengthValue(id, &mut guard, mode, false, true)?)
    } else {
        None
    };
    if prefix {
        if guard.Peek().GetType() != kCommaToken {
            return Err(invalid(id));
        }
        guard.ConsumeIncludingWhitespace();
    }
    let mut coordinates = Vec::new();
    loop {
        coordinates.push(LengthValue(id, &mut guard, mode, true, false)?);
        coordinates.push(LengthValue(id, &mut guard, mode, true, false)?);
        if guard.Peek().GetType() != kCommaToken {
            break;
        }
        guard.ConsumeIncludingWhitespace();
    }
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(
        CSSValuePayload::kBasicShapePolygonClass(
            crate::css_basic_shape_values::CSSBasicShapePolygonValue {
                wind_rule,
                rounding_radius,
                coordinates,
            }.into(),
        ),
        stream.ValueAllocator(),
    ))
}

fn CanStartLength<T: TokenStreamTokenizer>(stream: &mut Stream<T>) -> bool {
    matches!(
        stream.Peek().GetType(),
        kNumberToken | kPercentageToken | kDimensionToken
    ) || IsMathFunction(stream)
}

fn ShapeRadius<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<Option<ValueRef>, PropertyParseError> {
    if matches!(
        stream.Peek().Id(),
        kClosestSide | kFarthestSide | kClosestCorner | kFarthestCorner
    ) {
        return Ok(Some(values::identifier(
            stream.ConsumeIncludingWhitespace().Id(),
        )));
    }
    if CanStartLength(stream) {
        return LengthValue(id, stream, mode, true, true).map(Some);
    }
    Ok(None)
}

pub(super) fn Circle<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let radius = ShapeRadius(id, &mut guard, mode)?;
    let (center_x, center_y) = if guard.Peek().Id() == kAt {
        guard.ConsumeIncludingWhitespace();
        let (x, y) = super::ConsumePosition(id, &mut guard, mode, false, true)?;
        (Some(x), Some(y))
    } else {
        (None, None)
    };
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(
        CSSValuePayload::kBasicShapeCircleClass(
            crate::css_basic_shape_values::CSSBasicShapeCircleValue {
                center_x,
                center_y,
                radius,
            }.into(),
        ),
        stream.ValueAllocator(),
    ))
}

pub(super) fn Ellipse<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let radius_x = ShapeRadius(id, &mut guard, mode)?;
    let radius_y = if radius_x.is_some() {
        Some(ShapeRadius(id, &mut guard, mode)?.ok_or_else(|| invalid(id))?)
    } else {
        None
    };
    let (center_x, center_y) = if guard.Peek().Id() == kAt {
        guard.ConsumeIncludingWhitespace();
        let (x, y) = super::ConsumePosition(id, &mut guard, mode, false, true)?;
        (Some(x), Some(y))
    } else {
        (None, None)
    };
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(
        CSSValuePayload::kBasicShapeEllipseClass(
            crate::css_basic_shape_values::CSSBasicShapeEllipseValue {
                center_x,
                center_y,
                radius_x,
                radius_y,
            }.into(),
        ),
        stream.ValueAllocator(),
    ))
}

pub(super) fn Path<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let mut wind_rule = foundation::WindRule::RULE_NONZERO;
    if matches!(guard.Peek().Id(), kEvenodd | kNonzero) {
        if guard.ConsumeIncludingWhitespace().Id() == kEvenodd {
            wind_rule = foundation::WindRule::RULE_EVENODD;
        }
        if guard.Peek().GetType() != kCommaToken {
            return Err(invalid(id));
        }
        guard.ConsumeIncludingWhitespace();
    }
    if guard.Peek().GetType() != kStringToken {
        return Err(invalid(id));
    }
    let path_text = guard.ConsumeIncludingWhitespace().Value().ToString();
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    let utf8 = path_text.Utf8();
    let byte_stream =
        svg_path_byte_stream::ParseSVGPathByteStream(&utf8).ok_or_else(|| invalid(id))?;
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(CSSValuePayload::kBasicShapePathClass(
        crate::css_basic_shape_values::CSSPathValue {
            byte_stream,
            wind_rule,
            path_text,
        }.into(),
    ), stream.ValueAllocator()))
}

fn CompleteFour(values: &mut Vec<ValueRef>) {
    match values.len() {
        1 => values.extend([values[0].clone(), values[0].clone(), values[0].clone()]),
        2 => values.extend([values[0].clone(), values[1].clone()]),
        3 => values.push(values[1].clone()),
        4 => {}
        _ => unreachable!("CSS four-side expansion needs one through four values"),
    }
}

fn RadiusList<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<Vec<ValueRef>, PropertyParseError> {
    let mut values = Vec::new();
    while values.len() < 4 && CanStartLength(stream) {
        values.push(LengthValue(id, stream, mode, true, true)?);
    }
    if values.is_empty() {
        return Err(invalid(id));
    }
    CompleteFour(&mut values);
    Ok(values)
}

// cpp: css_parsing_utils.cc:594-650,9117-9167.
pub(super) fn Inset<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let mut sides = Vec::new();
    while sides.len() < 4 && CanStartLength(&mut guard) {
        sides.push(LengthValue(id, &mut guard, mode, true, false)?);
    }
    if sides.is_empty() {
        return Err(invalid(id));
    }
    CompleteFour(&mut sides);
    let radii = if guard.Peek().Id() == kRound {
        guard.ConsumeIncludingWhitespace();
        let horizontal = RadiusList(id, &mut guard, mode)?;
        let vertical = if guard.Peek().GetType() == kDelimiterToken
            && guard.Peek().Delimiter() == b'/' as u16
        {
            guard.ConsumeIncludingWhitespace();
            RadiusList(id, &mut guard, mode)?
        } else {
            horizontal.clone()
        };
        Some(std::array::from_fn(|index| {
            [horizontal[index].clone(), vertical[index].clone()]
        }))
    } else {
        None
    };
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(CSSValuePayload::kBasicShapeInsetClass(
        crate::css_basic_shape_values::CSSBasicShapeInsetValue {
            sides: std::array::from_fn(|index| sides[index].clone()),
            radii: radii.map(|corners| Box::new_in(corners, stream.ValueAllocator().clone())),
        }.into(),
    ), stream.ValueAllocator()))
}

// cpp: css_parsing_utils.cc:650-684. Unlike inset(), rect() requires exactly
// four edge coordinates and admits `auto` for any edge. Border radii use the
// same `round <radii> [/ <radii>]` grammar as the other basic rectangles.
pub(super) fn Rect<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let mut sides = Vec::with_capacity(4);
    for _ in 0..4 {
        if guard.Peek().Id() == kAuto {
            sides.push(values::identifier(guard.ConsumeIncludingWhitespace().Id()));
        } else if CanStartLength(&mut guard) {
            sides.push(LengthValue(id, &mut guard, mode, true, false)?);
        } else {
            return Err(invalid(id));
        }
    }
    let radii = if guard.Peek().Id() == kRound {
        guard.ConsumeIncludingWhitespace();
        let horizontal = RadiusList(id, &mut guard, mode)?;
        let vertical = if guard.Peek().GetType() == kDelimiterToken
            && guard.Peek().Delimiter() == b'/' as u16
        {
            guard.ConsumeIncludingWhitespace();
            RadiusList(id, &mut guard, mode)?
        } else {
            horizontal.clone()
        };
        Some(std::array::from_fn(|index| {
            [horizontal[index].clone(), vertical[index].clone()]
        }))
    } else {
        None
    };
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(CSSValuePayload::kBasicShapeRectClass(
        crate::css_basic_shape_values::CSSBasicShapeRectValue {
            sides: std::array::from_fn(|index| sides[index].clone()),
            radii: radii.map(|corners| Box::new_in(corners, stream.ValueAllocator().clone())),
        }.into(),
    ), stream.ValueAllocator()))
}

// cpp: css_parsing_utils.cc:682-714. xywh() requires four lengths or
// percentages; width and height are non-negative. Rounded corners use the
// common basic-rectangle grammar.
pub(super) fn Xywh<T: TokenStreamTokenizer>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
) -> Result<ValueRef, PropertyParseError> {
    let mut guard = RestoringBlockGuard::new(stream);
    guard.ConsumeWhitespace();
    let mut values = Vec::with_capacity(4);
    for index in 0..4 {
        if !CanStartLength(&mut guard) {
            return Err(invalid(id));
        }
        values.push(LengthValue(id, &mut guard, mode, true, index >= 2)?);
    }
    let radii = if guard.Peek().Id() == kRound {
        guard.ConsumeIncludingWhitespace();
        let horizontal = RadiusList(id, &mut guard, mode)?;
        let vertical = if guard.Peek().GetType() == kDelimiterToken
            && guard.Peek().Delimiter() == b'/' as u16
        {
            guard.ConsumeIncludingWhitespace();
            RadiusList(id, &mut guard, mode)?
        } else {
            horizontal.clone()
        };
        Some(std::array::from_fn(|index| {
            [horizontal[index].clone(), vertical[index].clone()]
        }))
    } else {
        None
    };
    if !guard.AtEnd() {
        return Err(invalid(id));
    }
    guard.Release();
    drop(guard);
    stream.ConsumeWhitespace();
    Ok(Value::SharedIn(CSSValuePayload::kBasicShapeXYWHClass(
        crate::css_basic_shape_values::CSSBasicShapeXYWHValue {
            x: values[0].clone(),
            y: values[1].clone(),
            width: values[2].clone(),
            height: values[3].clone(),
            radii: radii.map(|corners| Box::new_in(corners, stream.ValueAllocator().clone())),
        }.into(),
    ), stream.ValueAllocator()))
}
fn BoxValue<T: TokenStreamTokenizer>(stream: &mut Stream<T>, geometry: bool) -> Option<ValueRef> {
    let keyword = stream.Peek().Id();
    if matches!(keyword, kContentBox | kPaddingBox | kBorderBox | kMarginBox)
        || geometry && matches!(keyword, kFillBox | kStrokeBox | kViewBox)
    {
        stream.ConsumeIncludingWhitespace();
        Some(values::identifier(keyword))
    } else {
        None
    }
}
// cpp: longhands_custom.cc:2276-2311,9266-9308.
fn Shape<
    T: TokenStreamTokenizer,
>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
    context: &CSSParserContext,
) -> Result<ValueRef, PropertyParseError> {
    let clip = id == CSSPropertyID::kClipPath;
    if stream.Peek().Id() == kNone {
        stream.ConsumeIncludingWhitespace();
        return Ok(values::identifier(kNone));
    }
    if stream.Peek().GetType() == kUrlToken || stream.Peek().FunctionId() == Some(kUrl) {
        return if clip {
            Ok(values::uri_from_url_data(
                ConsumeUrl(id, stream, context)?.ok_or_else(|| invalid(id))?,
            ))
        } else {
            ConsumeContentImage(id, stream, context)?.ok_or_else(|| invalid(id))
        };
    }
    if !clip
        && matches!(
            stream.Peek().FunctionId(),
            Some(kLinearGradient | kRepeatingLinearGradient | kImageSet)
        )
    {
        return Err(unsupported(
            id,
            "ShapeOutside generated image StyleImage resource adapter",
        ));
    }
    let mut box_value = BoxValue(stream, clip);
    let function = stream.Peek().FunctionId();
    let shape = if function == Some(kPolygon) {
        Some(Polygon(id, stream, mode)?)
    } else if function == Some(kInset) {
        Some(Inset(id, stream, mode)?)
    } else if function == Some(kCircle) {
        Some(Circle(id, stream, mode)?)
    } else if function == Some(kEllipse) {
        Some(Ellipse(id, stream, mode)?)
    } else if function == Some(kPath) {
        Some(Path(id, stream)?)
    } else if function == Some(kRect) {
        Some(Rect(id, stream, mode)?)
    } else if function == Some(kShape) {
        Some(ShapeFunction(id, stream, mode)?)
    } else if function == Some(kXywh) {
        return Err(unsupported(
            id,
            "BasicShape computed_style Path/equality owner or typed shape subtype",
        ));
    } else {
        None
    };
    if shape.is_some() && box_value.is_none() {
        box_value = BoxValue(stream, clip);
    }
    if shape.is_none() && box_value.is_none() {
        return Err(invalid(id));
    }
    let mut items = Vec::new();
    if let Some(shape) = shape {
        items.push(shape);
    }
    if let Some(box_value) = box_value {
        let CSSValuePayload::kIdentifierClass(keyword) = box_value.Payload() else {
            unreachable!()
        };
        if items.is_empty() || keyword.0 != if clip { kBorderBox } else { kMarginBox } {
            items.push(box_value);
        }
    }
    Ok(values::list_in(items, values::ListSeparator::Space, stream.ValueAllocator()))
}
// cpp: longhands_custom.cc:3386-3463; generated images are forbidden.
fn Cursor<
    T: TokenStreamTokenizer,
>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
    context: &CSSParserContext,
) -> Result<ValueRef, PropertyParseError> {
    let mut items = Vec::new();
    loop {
        let image = if matches!(
            stream.Peek().FunctionId(),
            Some(kImageSet | kWebkitImageSet)
        ) {
            let image = ConsumeImageSet(id, stream, mode, context)?;
            // ConsumeGeneratedImagePolicy::kForbid applies to candidates too.
            if let CSSValuePayload::kImageSetClass(set) = image.Payload() {
                if set.list.values.iter().any(|value| !matches!(value.Payload(), CSSValuePayload::kImageSetOptionClass(option) if option.image.IsImageValue())) {
                    return Err(invalid(id));
                }
            }
            Some(image)
        } else {
            ConsumeContentImage(id, stream, context)?
        };
        let Some(image) = image else { break };
        let mut hot_spot = gfx::Point::new(-1, -1);
        let mut specified = false;
        if stream.Peek().GetType() == kNumberToken || IsMathFunction(stream) {
            let mut coordinates = [0; 2];
            for coordinate in &mut coordinates {
                let value = if IsMathFunction(stream) {
                    ConsumeMath(id, stream, &[C::Number], R::All)?
                } else {
                    ConsumeLiteral(id, stream, mode, Grammar::Number { nonnegative: false })?
                };
                let number = match value.Payload() {
                    CSSValuePayload::kNumericLiteralClass(number) => number.DoubleValue(),
                    CSSValuePayload::kMathFunctionClass(math) => math
                        .expression
                        .GetValueIfKnown()
                        .ok_or_else(|| invalid(id))?,
                    _ => return Err(invalid(id)),
                };
                *coordinate = number as i32;
            }
            hot_spot = gfx::Point::new(coordinates[0], coordinates[1]);
            specified = true;
        }
        items.push(values::cursor_image(image, specified, hot_spot));
        if stream.Peek().GetType() != kCommaToken {
            return Err(invalid(id));
        }
        stream.ConsumeIncludingWhitespace();
    }
    let mut keyword = stream.Peek().Id();
    if keyword == kHand {
        if mode != CSSParserMode::kHTMLQuirksMode {
            return Err(invalid(id));
        }
        keyword = kPointer;
    } else if !((kAuto as i32..=kWebkitZoomOut as i32).contains(&(keyword as i32))
        || matches!(keyword, kCopy | kNone))
    {
        return Err(invalid(id));
    }
    stream.ConsumeIncludingWhitespace();
    let keyword = values::identifier(keyword);
    if items.is_empty() {
        Ok(keyword)
    } else {
        items.push(keyword);
        Ok(values::list_in(items, values::ListSeparator::Comma, stream.ValueAllocator()))
    }
}
pub(super) fn Consume<
    T: TokenStreamTokenizer,
>(
    id: CSSPropertyID,
    stream: &mut Stream<T>,
    mode: CSSParserMode,
    context: &CSSParserContext,
) -> Result<ValueRef, PropertyParseError> {
    style_model::match_css_property!(id, {
        CSSPropertyID::kFilter | CSSPropertyID::kBackdropFilter => {
            Filter(id, stream, mode, context)
        },
        CSSPropertyID::kClipPath | CSSPropertyID::kShapeOutside => Shape(id, stream, mode, context),
        CSSPropertyID::kCursor => Cursor(id, stream, mode, context),
        CSSPropertyID::kShapeImageThreshold => {
            let value = if IsMathFunction(stream) {
                ConsumeMath(id, stream, &[C::Number, C::Percent], R::All)?
            } else if stream.Peek().GetType() == kPercentageToken {
                values::numeric_in(
                    stream.ConsumeIncludingWhitespace().NumericValue(),
                    UnitType::kPercentage,
                    stream.ValueAllocator(),
                )
            } else {
                ConsumeLiteral(id, stream, mode, Grammar::Number { nonnegative: false })?
            };
            Ok(value)
        },
        _ => Err(unsupported(id, "visual effect consumer")),
    })
}
