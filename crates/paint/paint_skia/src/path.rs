//! Lossless lowering at the backend boundary. Curves stay native SkPath verbs;
//! rounded rectangles use SkRRect normalization, just as Chromium PathBuilder.
use paint_artifact::paint_clip_path::PaintPath;
use skia::src::core::SkPath::SkPath;

pub fn FromPaintPath(path: &PaintPath) -> SkPath {
    {
        use paint_artifact::paint_clip_path::{PaintPathFillType, PaintPathGeometry, PaintPathVerb};
        use skia::{
            include::core::SkPathTypes::{SkPathDirection, SkPathFillType},
            src::core::{
                SkPathBuilder::SkPathBuilder, SkPoint::SkPoint, SkRRect::SkRRect, SkRect::SkRect,
            },
        };
        if let PaintPathGeometry::RoundedRect { rect, radii } = path.geometry() {
            let rect = SkRect::MakeLTRB(
                rect.x as f32,
                rect.y as f32,
                (rect.x + rect.width) as f32,
                (rect.y + rect.height) as f32,
            );
            let radii = [
                radii.top_left,
                radii.top_right,
                radii.bottom_right,
                radii.bottom_left,
            ]
            .map(|radius| SkPoint {
                fX: radius.x as f32,
                fY: radius.y as f32,
            });
            return SkPath::RRectDefault(
                &SkRRect::MakeRectRadii(&rect, &radii),
                SkPathDirection::kCW,
            );
        }
        let fill = match path.fill_type() {
            PaintPathFillType::Winding => SkPathFillType::kWinding,
            PaintPathFillType::EvenOdd => SkPathFillType::kEvenOdd,
            PaintPathFillType::InverseWinding => SkPathFillType::kInverseWinding,
            PaintPathFillType::InverseEvenOdd => SkPathFillType::kInverseEvenOdd,
        };
        let mut result = SkPathBuilder::with_fill_type(fill);
        let PaintPathGeometry::Commands(commands) = path.geometry() else {
            unreachable!("rounded path returned above")
        };
        for command in commands.iter() {
            match command.verb {
                PaintPathVerb::kMoveTo => {
                    result.moveToXY(command.point.x as f32, command.point.y as f32);
                }
                PaintPathVerb::kLineTo => {
                    result.lineToXY(command.point.x as f32, command.point.y as f32);
                }
                PaintPathVerb::kQuadraticTo => {
                    result.quadToXY(
                        command.control1.x as f32,
                        command.control1.y as f32,
                        command.point.x as f32,
                        command.point.y as f32,
                    );
                }
                PaintPathVerb::kConicTo => {
                    result.conicToXY(
                        command.control1.x as f32,
                        command.control1.y as f32,
                        command.point.x as f32,
                        command.point.y as f32,
                        command.conic_weight as f32,
                    );
                }
                PaintPathVerb::kCubicTo => {
                    result.cubicToXY(
                        command.control1.x as f32,
                        command.control1.y as f32,
                        command.control2.x as f32,
                        command.control2.y as f32,
                        command.point.x as f32,
                        command.point.y as f32,
                    );
                }
                PaintPathVerb::kClose => {
                    result.close();
                }
            }
        }
        result.detach(None)
    }
}

/// Blink `Path::length()` (platform/geometry/path.cc): sum every contour's
/// length with Skia contour measurement (forceClosed false, resScale 1).
/// `SVGGeometryElement::getTotalLength` (core/svg/svg_geometry_element.cc)
/// reaches it through the WebAPI bindings, which hand over the parsed SVG
/// path data commands. `None` when the commands hold a conic, which SVG path
/// data never produces (the bindings report a TypeError for it).
pub fn PathLength(commands: &[paint_input_types::layout_input::PaintPathCommand]) -> Option<f32> {
    use skia::src::core::SkContourMeasure::SkContourMeasureIter;
    let path = SVGPathCommandsToSkPath(commands)?;
    let mut contours = SkContourMeasureIter::new(&path, false, 1.0);
    let mut length = 0.0_f32;
    loop {
        let contour = contours.next();
        if !contour.is_some() {
            break;
        }
        length += contour.length();
    }
    Some(length)
}

/// Blink `Path::PointAtLength()` (platform/geometry/path.cc
/// PointAndNormalAtLength over CalculatePointAndNormalOnPath): walk the
/// contours with Skia contour measurement (forceClosed false) to the one
/// that holds `length` and take its position there; past every contour,
/// the path's first point. `SVGGeometryElement::getPointAtLength`
/// (core/svg/svg_geometry_element.cc) reaches it through the WebAPI
/// bindings with the clamped distance. `None` as `PathLength`.
pub fn PathPointAtLength(
    commands: &[paint_input_types::layout_input::PaintPathCommand],
    length: f32,
) -> Option<(f32, f32)> {
    use skia::src::core::{SkContourMeasure::SkContourMeasureIter, SkPoint::SkPoint};
    let path = SVGPathCommandsToSkPath(commands)?;
    let mut contours = SkContourMeasureIter::new(&path, false, 1.0);
    let mut contour_start = 0.0_f32;
    loop {
        let contour = contours.next();
        if !contour.is_some() {
            break;
        }
        let contour_end = contour_start + contour.length();
        if length <= contour_end {
            let mut position = SkPoint::default();
            let mut tangent = SkPoint::default();
            if contour.getPosTan(length - contour_start, Some(&mut position), Some(&mut tangent)) {
                return Some((position.fX, position.fY));
            }
        }
        contour_start = contour_end;
    }
    if path.countPoints() == 0 {
        return Some((0.0, 0.0));
    }
    let first = path.getPoint(0);
    Some((first.fX, first.fY))
}

/// The SkPath of parsed SVG path data commands; `None` when they hold a
/// conic, which SVG path data never produces.
fn SVGPathCommandsToSkPath(
    commands: &[paint_input_types::layout_input::PaintPathCommand],
) -> Option<SkPath> {
    use paint_input_types::layout_input::PaintPathVerb;
    use skia::src::core::SkPathBuilder::SkPathBuilder;
    let mut path = SkPathBuilder::default();
    for command in commands {
        match command.verb {
            PaintPathVerb::kMoveTo => {
                path.moveToXY(command.point.x as f32, command.point.y as f32);
            }
            PaintPathVerb::kLineTo => {
                path.lineToXY(command.point.x as f32, command.point.y as f32);
            }
            PaintPathVerb::kQuadraticTo => {
                path.quadToXY(
                    command.control1.x as f32,
                    command.control1.y as f32,
                    command.point.x as f32,
                    command.point.y as f32,
                );
            }
            PaintPathVerb::kCubicTo => {
                path.cubicToXY(
                    command.control1.x as f32,
                    command.control1.y as f32,
                    command.control2.x as f32,
                    command.control2.y as f32,
                    command.point.x as f32,
                    command.point.y as f32,
                );
            }
            PaintPathVerb::kClose => {
                path.close();
            }
            PaintPathVerb::kConicTo => return None,
        }
    }
    Some(path.detach(None))
}
