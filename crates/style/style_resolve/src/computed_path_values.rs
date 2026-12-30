// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/style/style_path.cc:44-47 StylePath::ComputedCSSValue;
// core/css/css_path_value.cc (CSSPathValue, kTransformToAbsolute);
// core/svg/svg_path_utilities.cc:52-66 BuildStringFromByteStream;
// core/svg/svg_path_parser.cc:279-305 SVGPathAbsolutizer::EmitSegment;
// core/svg/svg_path_string_builder.cc:28-107 SVGPathStringBuilder;
// core/svg/svg_path_data.h:69-90 kPathSegmentCharacter;
// core/css/basic_shape_functions.cc:91-97 LengthPointToCSSValue, 242-384
// ShapeSegmentToShapeCommandVisitor, 464-476 ValueForBasicShape(kStyleShapeType).
//! Computed values of the path() and shape() basic shapes.
use style_parser::css_value::ValueRef;
use crate::css_values::{self as values, Value};
use foundation::svg_path_byte_stream::{ParseSvgByteStream, SvgPathCommand, SvgPathSegmentData};
use foundation::{Length, LengthPoint};
use gfx::PointF;
use layout_style::style::{
    computed_style::ComputedStyle,
    style_path::StylePath,
    style_shape::{ArcSegment, ControlPoint, ControlPointOrigin, CurveSegment, Segment, StyleShape},
};
use style_model::css_primitive_value::UnitType;
use style_parser::{
    css_basic_shape_values::CSSPathValue,
    css_shape_value::{CSSShapeArc, CSSShapeCommand, CSSShapeControlPoint, CSSShapeEndPoint, CSSShapeValue},
    css_value::CSSValuePayload,
};
use style_values::CSSValueID;

// svg_path_data.h:69-90 kPathSegmentCharacter.
fn PathSegmentCharacter(command: SvgPathCommand) -> char {
    use SvgPathCommand::*;
    match command {
        Close => 'Z',
        MoveAbs => 'M',
        MoveRel => 'm',
        LineAbs => 'L',
        LineRel => 'l',
        CubicAbs => 'C',
        CubicRel => 'c',
        QuadAbs => 'Q',
        QuadRel => 'q',
        ArcAbs => 'A',
        ArcRel => 'a',
        HLineAbs => 'H',
        HLineRel => 'h',
        VLineAbs => 'V',
        VLineRel => 'v',
        SmoothCubicAbs => 'S',
        SmoothCubicRel => 's',
        SmoothQuadAbs => 'T',
        SmoothQuadRel => 't',
    }
}

/// svg_path_string_builder.cc:28-50: StringBuilder::AppendNumber, the
/// six-significant-digit WTF number form CSS numbers share.
fn AppendFloat(result: &mut std::string::String, value: f32) {
    result.push(' ');
    result.push_str(&values::numeric(value as f64, UnitType::kNumber).CssText().Utf8());
}

fn AppendPoint(result: &mut std::string::String, point: PointF) {
    AppendFloat(result, point.x());
    AppendFloat(result, point.y());
}

fn AppendBool(result: &mut std::string::String, value: bool) {
    result.push_str(if value { " 1" } else { " 0" });
}

// svg_path_string_builder.cc:55-104 SVGPathStringBuilder::EmitSegment.
fn EmitSegment(result: &mut std::string::String, segment: &SvgPathSegmentData) {
    use SvgPathCommand::*;
    result.push(PathSegmentCharacter(segment.command));
    match segment.command {
        MoveRel | MoveAbs | LineRel | LineAbs | SmoothQuadRel | SmoothQuadAbs => {
            AppendPoint(result, segment.target)
        }
        HLineRel | HLineAbs => AppendFloat(result, segment.target.x()),
        VLineRel | VLineAbs => AppendFloat(result, segment.target.y()),
        Close => {}
        CubicRel | CubicAbs => {
            AppendPoint(result, segment.point1);
            AppendPoint(result, segment.point2);
            AppendPoint(result, segment.target);
        }
        SmoothCubicRel | SmoothCubicAbs => {
            AppendPoint(result, segment.point2);
            AppendPoint(result, segment.target);
        }
        QuadRel | QuadAbs => {
            AppendPoint(result, segment.point1);
            AppendPoint(result, segment.target);
        }
        ArcRel | ArcAbs => {
            AppendPoint(result, segment.point1);
            AppendFloat(result, segment.arc_angle);
            AppendBool(result, segment.arc_large);
            AppendBool(result, segment.arc_sweep);
            AppendPoint(result, segment.target);
        }
    }
    result.push(' ');
}

/// svg_path_utilities.cc:52-66 BuildStringFromByteStream with
/// kTransformToAbsolute: the byte stream source feeds an SVGPathAbsolutizer
/// (svg_path_parser.cc:279-305) in front of the SVGPathStringBuilder.
fn BuildAbsoluteStringFromByteStream(bytes: &[u8]) -> std::string::String {
    let mut result = std::string::String::new();
    let mut current_point = PointF::default();
    let mut sub_path_point = PointF::default();
    let add = |a: PointF, b: PointF| PointF::new(a.x() + b.x(), a.y() + b.y());
    ParseSvgByteStream(bytes, |segment| {
        let mut absolute_segment = segment;
        if segment.command.IsRelative() {
            absolute_segment.command = segment.command.ToAbsolute();
            if segment.command != SvgPathCommand::ArcRel {
                absolute_segment.point1 = add(absolute_segment.point1, current_point);
                absolute_segment.point2 = add(absolute_segment.point2, current_point);
            }
            absolute_segment.target = add(absolute_segment.target, current_point);
        }
        EmitSegment(&mut result, &absolute_segment);
        match absolute_segment.command {
            SvgPathCommand::Close => current_point = sub_path_point,
            SvgPathCommand::HLineAbs => {
                current_point = PointF::new(absolute_segment.target.x(), current_point.y())
            }
            SvgPathCommand::VLineAbs => {
                current_point = PointF::new(current_point.x(), absolute_segment.target.y())
            }
            command => {
                current_point = absolute_segment.target;
                if command == SvgPathCommand::MoveAbs {
                    sub_path_point = current_point;
                }
            }
        }
    });
    // svg_path_string_builder.cc:28-36 SVGPathStringBuilder::Result removes
    // the trailing space.
    result.pop();
    result
}

/// style_path.cc:44-47 StylePath::ComputedCSSValue: a CSSPathValue that
/// serializes the byte stream in absolute form.
pub(crate) fn ValueForStylePath(path: &StylePath) -> ValueRef {
    let text = BuildAbsoluteStringFromByteStream(path.ByteStream().Span());
    Value::Shared(CSSValuePayload::kBasicShapePathClass(CSSPathValue {
        byte_stream: path.ByteStream().clone(),
        wind_rule: path.GetWindRule(),
        path_text: foundation::String::from(text.as_str()),
    }.into()))
}

// basic_shape_functions.cc:91-97 LengthPointToCSSValue.
fn LengthPointToCSSValue(point: &LengthPoint, zoom: f32) -> [ValueRef; 2] {
    [
        values::CreatePrimitiveFromLength(point.X(), zoom),
        values::CreatePrimitiveFromLength(point.Y(), zoom),
    ]
}

// basic_shape_functions.cc ToControlPoint / FromControlPointOrigin.
fn ToControlPoint(control_point: &ControlPoint, zoom: f32) -> CSSShapeControlPoint {
    CSSShapeControlPoint {
        origin: match control_point.origin {
            ControlPointOrigin::ReferenceBox => CSSValueID::kOrigin,
            ControlPointOrigin::SegmentStart => CSSValueID::kStart,
            ControlPointOrigin::SegmentEnd => CSSValueID::kEnd,
        },
        point: LengthPointToCSSValue(&control_point.point, zoom),
    }
}

fn PointCommand(command: SvgPathCommand, point: &LengthPoint, zoom: f32) -> CSSShapeCommand {
    CSSShapeCommand::new(command, Some(CSSShapeEndPoint::Pair(LengthPointToCSSValue(point, zoom))))
}

fn AxisCommand(command: SvgPathCommand, length: &Length, zoom: f32) -> CSSShapeCommand {
    CSSShapeCommand::new(
        command,
        Some(CSSShapeEndPoint::Axis(values::CreatePrimitiveFromLength(length, zoom))),
    )
}

fn CurveCommand<const N: usize>(
    command: SvgPathCommand,
    segment: &CurveSegment<N>,
    zoom: f32,
) -> CSSShapeCommand {
    let mut result = PointCommand(command, &segment.target_point, zoom);
    result.controls = segment
        .control_points
        .iter()
        .map(|control_point| ToControlPoint(control_point, zoom))
        .collect();
    result
}

// basic_shape_functions.cc:355-381 ShapeSegmentToShapeCommandVisitor::Arc.
fn ArcCommand(command: SvgPathCommand, segment: &ArcSegment, zoom: f32) -> CSSShapeCommand {
    let treat_as_direction_agnostic_radius =
        segment.radius.Width().IsZero() && segment.radius.Height().IsZero();
    let (width, height) = if treat_as_direction_agnostic_radius {
        (&segment.direction_agnostic_radius, &segment.direction_agnostic_radius)
    } else {
        (segment.radius.Width(), segment.radius.Height())
    };
    let mut result = PointCommand(command, &segment.target_point, zoom);
    result.arc = Some(CSSShapeArc {
        angle: values::numeric(segment.angle, UnitType::kDegrees),
        radius: [
            values::CreatePrimitiveFromLength(width, zoom),
            values::CreatePrimitiveFromLength(height, zoom),
        ],
        direction_agnostic: treat_as_direction_agnostic_radius,
        large: segment.large,
        sweep: segment.sweep,
    });
    result
}

/// basic_shape_functions.cc:464-476 ValueForBasicShape for kStyleShapeType.
pub(crate) fn ValueForStyleShape(shape: &StyleShape, style: &ComputedStyle) -> ValueRef {
    use SvgPathCommand as C;
    let zoom = style.EffectiveZoom();
    let commands = shape
        .Segments()
        .iter()
        .map(|segment| match segment {
            Segment::MoveTo(point) => PointCommand(C::MoveAbs, point, zoom),
            Segment::MoveBy(point) => PointCommand(C::MoveRel, point, zoom),
            Segment::LineTo(point) => PointCommand(C::LineAbs, point, zoom),
            Segment::LineBy(point) => PointCommand(C::LineRel, point, zoom),
            Segment::HLineTo(x) => AxisCommand(C::HLineAbs, x, zoom),
            Segment::HLineBy(x) => AxisCommand(C::HLineRel, x, zoom),
            Segment::VLineTo(y) => AxisCommand(C::VLineAbs, y, zoom),
            Segment::VLineBy(y) => AxisCommand(C::VLineRel, y, zoom),
            Segment::CubicCurveTo(curve) => CurveCommand(C::CubicAbs, curve, zoom),
            Segment::CubicCurveBy(curve) => CurveCommand(C::CubicRel, curve, zoom),
            Segment::QuadraticCurveTo(curve) => CurveCommand(C::QuadAbs, curve, zoom),
            Segment::QuadraticCurveBy(curve) => CurveCommand(C::QuadRel, curve, zoom),
            Segment::SmoothCubicCurveTo(curve) => CurveCommand(C::SmoothCubicAbs, curve, zoom),
            Segment::SmoothCubicCurveBy(curve) => CurveCommand(C::SmoothCubicRel, curve, zoom),
            Segment::SmoothQuadraticCurveTo(point) => PointCommand(C::SmoothQuadAbs, point, zoom),
            Segment::SmoothQuadraticCurveBy(point) => PointCommand(C::SmoothQuadRel, point, zoom),
            Segment::ArcTo(arc) => ArcCommand(C::ArcAbs, arc, zoom),
            Segment::ArcBy(arc) => ArcCommand(C::ArcRel, arc, zoom),
            Segment::Close => CSSShapeCommand::new(C::Close, None),
        })
        .collect();
    Value::Shared(CSSValuePayload::kBasicShapeShapeClass(CSSShapeValue {
        wind_rule: shape.GetWindRule(),
        origin: LengthPointToCSSValue(shape.GetOrigin(), zoom),
        commands,
    }.into()))
}
