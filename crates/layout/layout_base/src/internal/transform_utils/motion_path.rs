//! Platform-Path geometry for CSS motion paths.
//!
//! Source: third_party/blink/renderer/core/style/computed_style.cc:1553-1625
//! (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//! Layout resolves the reference box, CSS units and zoom. The selected
//! measurement service sees only an immutable, platform-neutral path.

use foundation::shape_path::{ShapePath, ShapePathBuilder};
use foundation::svg_path_byte_stream::NativePathSink;
use foundation::LayoutOffset as Offset;
use foundation::PointAndTangent;
use foundation::{FloatValueForLength, Length};
use gfx::PointF;
use layout_geometry::shape_path_measure::IPathMeasureEngine;
use layout_style::style::{
    basic_shapes::{
        BasicShape, BasicShapeCircle, BasicShapeEllipse, BasicShapeInset, BasicShapePolygon,
        BasicShapeRadius, BasicShapeWithCenterAndRadii, RadiusType, ShapeType,
    },
    style_path::StylePath,
};
use layout_style_paint::style_paint_values::clip_path_values::NormalizePath;
use paint_input_types::layout_input::{PaintPathCommand, PaintPathVerb};

#[derive(Clone, Copy, Default)]
struct Point {
    x: f32,
    y: f32,
}

fn finish_path(builder: ShapePathBuilder) -> Option<ShapePath> {
    (builder.commands.len() > 1).then(|| builder.Finish())
}

impl Point {
    fn from_gfx(value: &gfx::PointF) -> Self {
        Self {
            x: value.x(),
            y: value.y(),
        }
    }

    fn from_offset(value: Offset) -> Self {
        Self {
            x: value.x as f32,
            y: value.y as f32,
        }
    }

    fn distance(self, other: Self) -> f32 {
        (other.x - self.x).hypot(other.y - self.y)
    }
}

fn resolve(value: &Length, basis: f32) -> f32 {
    FloatValueForLength(value, basis)
}

fn corner_radius(center: Point, size: &gfx::SizeF, closest: bool) -> f32 {
    let dx = if closest {
        center.x.abs().min((size.width() - center.x).abs())
    } else {
        center.x.abs().max((size.width() - center.x).abs())
    };
    let dy = if closest {
        center.y.abs().min((size.height() - center.y).abs())
    } else {
        center.y.abs().max((size.height() - center.y).abs())
    };
    dx.hypot(dy)
}

fn circle_radius(value: &BasicShapeRadius, center: Point, size: &gfx::SizeF) -> f32 {
    let horizontal = [center.x.abs(), (size.width() - center.x).abs()];
    let vertical = [center.y.abs(), (size.height() - center.y).abs()];
    match value.GetType() {
        RadiusType::kValue => {
            let basis = size.width().hypot(size.height()) / std::f32::consts::SQRT_2;
            resolve(value.Value(), basis).max(0.0)
        }
        RadiusType::kClosestSide => horizontal
            .into_iter()
            .chain(vertical)
            .fold(f32::INFINITY, f32::min),
        RadiusType::kFarthestSide => horizontal.into_iter().chain(vertical).fold(0.0, f32::max),
        RadiusType::kClosestCorner => corner_radius(center, size, true),
        RadiusType::kFarthestCorner => corner_radius(center, size, false),
    }
}

fn ellipse_radius(value: &BasicShapeRadius, center: f32, extent: f32) -> f32 {
    match value.GetType() {
        RadiusType::kValue => resolve(value.Value(), extent).max(0.0),
        RadiusType::kClosestSide | RadiusType::kClosestCorner => {
            center.abs().min((extent - center).abs())
        }
        RadiusType::kFarthestSide | RadiusType::kFarthestCorner => {
            center.max((extent - center).abs())
        }
    }
}

fn ellipse_path(center: Point, rx: f32, ry: f32) -> Option<ShapePath> {
    let left = center.x - rx;
    let top = center.y - ry;
    let right = center.x + rx;
    let bottom = center.y + ry;
    if !(right - left).is_finite() || !(bottom - top).is_finite() || left > right || top > bottom {
        return None;
    }
    // SkPathBuilder::addOvalDefault starts at the rightmost point, CW.
    // Starting at the top (the rounded-rect convention) would rotate offset-distance.
    let mid = |a: f32, b: f32| ((f64::from(a) + f64::from(b)) * 0.5) as f32;
    let (cx, cy) = (mid(left, right), mid(top, bottom));
    let mut builder = ShapePathBuilder::default();
    builder.MoveTo(PointF::new(right, cy));
    for (x, y, ex, ey) in [
        (right, bottom, cx, bottom),
        (left, bottom, left, cy),
        (left, top, cx, top),
        (right, top, right, cy),
    ] {
        builder.ConicTo(
            PointF::new(x, y),
            PointF::new(ex, ey),
            std::f32::consts::FRAC_1_SQRT_2,
        );
    }
    builder.Close();
    finish_path(builder)
}

fn inset_path(shape: &BasicShapeInset, size: &gfx::SizeF) -> Option<ShapePath> {
    let left = resolve(shape.Left(), size.width());
    let right = (size.width() - resolve(shape.Right(), size.width())).max(left);
    let top = resolve(shape.Top(), size.height());
    let bottom = (size.height() - resolve(shape.Bottom(), size.height())).max(top);
    let radii = [
        shape.TopLeftRadius(),
        shape.TopRightRadius(),
        shape.BottomRightRadius(),
        shape.BottomLeftRadius(),
    ]
    .map(|value| {
        PointF::new(
            resolve(value.Width(), size.width()).max(0.),
            resolve(value.Height(), size.height()).max(0.),
        )
    });
    let mut builder = ShapePathBuilder::default();
    builder.RoundedRect(
        gfx::RectF::new(
            PointF::new(left, top),
            gfx::SizeF::new(right - left, bottom - top),
        ),
        radii,
    );
    finish_path(builder)
}

#[inline(never)]
fn polygon_path(shape: &BasicShapePolygon, size: &gfx::SizeF) -> Option<ShapePath> {
    let vertices: Vec<Point> = shape
        .Values()
        .as_slice()
        .chunks_exact(2)
        .map(|pair| Point {
            x: resolve(&pair[0], size.width()),
            y: resolve(&pair[1], size.height()),
        })
        .collect();
    let first = *vertices.first()?;
    let requested = resolve(shape.RoundingRadius(), 0.0);
    let mut builder = ShapePathBuilder::default();
    if requested <= 0.5 || vertices.len() < 3 {
        builder.MoveTo(PointF::new(first.x, first.y));
        for point in vertices.iter().skip(1) {
            builder.LineTo(PointF::new(point.x, point.y));
        }
        builder.Close();
        return finish_path(builder);
    }

    let count = vertices.len();
    let last = vertices[count - 1];
    builder.MoveTo(PointF::new(
        (last.x + first.x) * 0.5,
        (last.y + first.y) * 0.5,
    ));
    for index in 0..count {
        let previous = vertices[(index + count - 1) % count];
        let current = vertices[index];
        let next = vertices[(index + 1) % count];
        let incoming_length = previous.distance(current);
        let outgoing_length = current.distance(next);
        if incoming_length <= 0.5 || outgoing_length <= 0.5 {
            builder.LineTo(PointF::new(current.x, current.y));
            continue;
        }
        let incoming = Point {
            x: (current.x - previous.x) / incoming_length,
            y: (current.y - previous.y) / incoming_length,
        };
        let outgoing = Point {
            x: (next.x - current.x) / outgoing_length,
            y: (next.y - current.y) / outgoing_length,
        };
        let interior = (-(incoming.x * outgoing.x + incoming.y * outgoing.y))
            .clamp(-1.0, 1.0)
            .acos();
        let tangent = (interior * 0.5).tan();
        let weight = (interior * 0.5).sin();
        if !tangent.is_finite() || tangent <= f32::EPSILON || weight >= 1.0 - f32::EPSILON {
            builder.LineTo(PointF::new(current.x, current.y));
            continue;
        }
        let radius = requested
            .min(tangent * incoming_length * 0.5)
            .min(tangent * outgoing_length * 0.5);
        let along = radius / tangent;
        let entry = Point {
            x: current.x - incoming.x * along,
            y: current.y - incoming.y * along,
        };
        let exit = Point {
            x: current.x + outgoing.x * along,
            y: current.y + outgoing.y * along,
        };
        builder.LineTo(PointF::new(entry.x, entry.y));
        builder.ConicTo(
            PointF::new(current.x, current.y),
            PointF::new(exit.x, exit.y),
            weight,
        );
    }
    builder.Close();
    finish_path(builder)
}

#[inline(never)]
fn commands_path(commands: &[PaintPathCommand]) -> Option<ShapePath> {
    let mut builder = ShapePathBuilder::default();
    for command in commands {
        let point = Point::from_offset(command.point);
        match command.verb {
            PaintPathVerb::kMoveTo => {
                builder.MoveTo(PointF::new(point.x, point.y));
            }
            PaintPathVerb::kLineTo => {
                builder.LineTo(PointF::new(point.x, point.y));
            }
            PaintPathVerb::kCubicTo => {
                let control1 = Point::from_offset(command.control1);
                let control2 = Point::from_offset(command.control2);
                builder.CubicTo(
                    PointF::new(control1.x, control1.y),
                    PointF::new(control2.x, control2.y),
                    PointF::new(point.x, point.y),
                );
            }
            PaintPathVerb::kClose => {
                builder.Close();
            }
            PaintPathVerb::kQuadraticTo | PaintPathVerb::kConicTo => {
                unreachable!("source SVG normalization emits only cubic curves")
            }
        }
    }
    finish_path(builder)
}

fn basic_shape_path(shape: &dyn BasicShape, start: Point, size: &gfx::SizeF) -> Option<ShapePath> {
    match shape.GetType() {
        ShapeType::kBasicShapeCircleType => {
            let circle = unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeCircle) };
            let center = if circle.HasExplicitCenter() {
                Point {
                    x: resolve(circle.Center().X(), size.width()),
                    y: resolve(circle.Center().Y(), size.height()),
                }
            } else {
                start
            };
            let radius = circle_radius(circle.Radius(), center, size);
            ellipse_path(center, radius, radius)
        }
        ShapeType::kBasicShapeEllipseType => {
            let ellipse = unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeEllipse) };
            let center = if ellipse.HasExplicitCenter() {
                Point {
                    x: resolve(ellipse.Center().X(), size.width()),
                    y: resolve(ellipse.Center().Y(), size.height()),
                }
            } else {
                start
            };
            let rx = match ellipse.RadiusX().GetType() {
                RadiusType::kClosestCorner => corner_radius(center, size, true),
                RadiusType::kFarthestCorner => corner_radius(center, size, false),
                _ => ellipse_radius(ellipse.RadiusX(), center.x, size.width()),
            };
            let ry = match ellipse.RadiusY().GetType() {
                RadiusType::kClosestCorner => corner_radius(center, size, true),
                RadiusType::kFarthestCorner => corner_radius(center, size, false),
                _ => ellipse_radius(ellipse.RadiusY(), center.y, size.height()),
            };
            ellipse_path(center, rx, ry)
        }
        ShapeType::kBasicShapeInsetType => {
            let inset = unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeInset) };
            inset_path(inset, size)
        }
        ShapeType::kBasicShapePolygonType => {
            let polygon = unsafe { &*(shape as *const dyn BasicShape as *const BasicShapePolygon) };
            polygon_path(polygon, size)
        }
        _ => None,
    }
}

fn resolved_sample(
    engine: &dyn IPathMeasureEngine,
    path: &ShapePath,
    distance: &Length,
    scale: f32,
) -> PointAndTangent {
    let measure = engine.Measure(path);
    let length = measure.Length();
    let mut resolved = resolve(distance, length * scale) / scale;
    if length > 0. {
        if measure.IsClosed() {
            resolved = resolved.rem_euclid(length);
        } else {
            resolved = resolved.clamp(0., length);
        }
    }
    let mut sample = measure.PointAndTangent(resolved);
    sample.point = PointF::new(sample.point.x() * scale, sample.point.y() * scale);
    sample
}

#[inline(never)]
pub(super) fn PointAndTangentForShape(
    engine: &dyn IPathMeasureEngine,
    shape: &dyn BasicShape,
    starting_point: &gfx::PointF,
    reference_size: &gfx::SizeF,
    distance: &Length,
    effective_zoom: f32,
) -> Option<PointAndTangent> {
    // Basic shape lengths include zoom. SVG path() is measured in author units.
    let (path, scale) = match shape.GetType() {
        ShapeType::kStyleShapeType => (
            Some(shape.GetPath(
                &gfx::RectF::new(PointF::default(), *reference_size),
                effective_zoom,
                1.,
            )),
            1.,
        ),
        ShapeType::kStylePathType => {
            let path = unsafe { &*(shape as *const dyn BasicShape as *const StylePath) };
            (
                commands_path(&NormalizePath(path.ByteStream().Span())),
                effective_zoom,
            )
        }
        _ => (
            basic_shape_path(shape, Point::from_gfx(starting_point), reference_size),
            1.,
        ),
    };
    Some(match path {
        Some(path) => resolved_sample(engine, &path, distance, scale),
        None => PointAndTangent {
            point: PointF::default(),
            tangent_in_degrees: 0.,
        },
    })
}
