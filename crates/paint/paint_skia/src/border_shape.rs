//! Shared BorderShapePainter geometry. SkPath and path ops stay inside the
//! geometry service. Layout gets physical outsets and Paint gets path verbs.
use super::basic_shape_path::{BorderShapeOuterPath, FromBasicShape, StrokePath};
use foundation::PhysicalRect;
use layout_geometry::geometry::box_strut::PhysicalBoxStrut;
use layout_style::style::{computed_style::ComputedStyle, shadow_data::ShadowStyle};
use paint_input_types::layout_input::{Offset, PaintPathCommand, PaintPathVerb};
use paint_shape::border_shape_path::{RelevantSideForBorderShape, StrokeParameters};
use skia::{
    include::{
        core::SkPathTypes::{SkPathDirection, SkPathVerb},
        pathops::SkPathOps::{kDifference_SkPathOp, kUnion_SkPathOp, Op},
    },
    src::core::{SkPath::SkPath, SkRRect::SkRRect, SkRect::SkRect},
};

fn shape(style: &ComputedStyle) -> &layout_style::style::style_border_shape::StyleBorderShape {
    unsafe { style.BorderShape().Get().as_ref() }.expect("border-shape style")
}

fn base(style: &ComputedStyle, rect: PhysicalRect) -> SkPath {
    FromBasicShape(
        shape(style).OuterShape(),
        rect.into(),
        style.EffectiveZoom(),
        1.,
    )
    .expect("border-shape excludes ray()")
}

fn stroke(style: &ComputedStyle, path: &SkPath, width: f32) -> SkPath {
    let (miter, round) = StrokeParameters(shape(style).OuterShape(), path.getSegmentMasks());
    StrokePath(path, width, miter, round)
}

// core/paint/border_shape_painter.cc:105-133.
fn inner(style: &ComputedStyle, rect: PhysicalRect) -> SkPath {
    let shape = shape(style);
    let path = FromBasicShape(shape.InnerShape(), rect.into(), style.EffectiveZoom(), 1.)
        .expect("border-shape excludes ray()");
    let width = RelevantSideForBorderShape(style).1;
    if shape.HasSeparateInnerShape() || width <= 0. {
        return path;
    }
    Op(&path, &stroke(style, &path, width), kDifference_SkPathOp).unwrap_or(path)
}

// core/paint/border_shape_painter.cc:135-194.
fn with_offset(style: &ComputedStyle, rect: PhysicalRect, mut offset: f32) -> SkPath {
    let path = base(style, rect);
    if !shape(style).HasSeparateInnerShape() {
        offset += RelevantSideForBorderShape(style).1 / 2.;
    }
    if offset == 0. {
        return path;
    }
    let mut oval = SkRect::MakeEmpty();
    if path.isOval(Some(&mut oval)) {
        oval.outset(offset, offset);
        return if oval.isEmpty() {
            SkPath::default()
        } else {
            SkPath::Oval(&oval, SkPathDirection::kCW, 1)
        };
    }
    let mut rr = SkRRect::MakeEmpty();
    if path.isRRect(Some(&mut rr)) {
        rr.outset(offset, offset);
        return if rr.isEmpty() {
            SkPath::default()
        } else {
            SkPath::RRectDefault(&rr, SkPathDirection::kCW)
        };
    }
    let band = stroke(style, &path, offset.abs() * 2.);
    let op = if offset > 0. {
        kUnion_SkPathOp
    } else {
        kDifference_SkPathOp
    };
    Op(&path, &band, op).unwrap_or(path)
}

/// core/paint/border_shape_painter.cc:337-409. Compute every extent relative
/// to the original border box, including spread before shadow blur.
pub fn VisualOutsets(
    style: &ComputedStyle,
    border: PhysicalRect,
    outer: PhysicalRect,
    inside: PhysicalRect,
) -> PhysicalBoxStrut {
    let border = gfx::RectF::from(border);
    let outsets = |r: &SkRect| {
        PhysicalBoxStrut::Enclosing(&gfx::OutsetsF::new(
            (border.y() - r.top()).max(0.),
            (r.right() - border.right()).max(0.),
            (r.bottom() - border.bottom()).max(0.),
            (border.x() - r.left()).max(0.),
        ))
    };
    let outer_path =
        BorderShapeOuterPath(style, outer.into()).expect("border-shape excludes ray()");
    let mut bounds = *outer_path.getBounds();
    bounds.join(inner(style, inside).getBounds());
    let mut result = outsets(&bounds);
    if let Some(list) = unsafe { style.BoxShadow().as_ref() } {
        for shadow in list.Shadows() {
            if shadow.Style() == ShadowStyle::kInset {
                continue;
            }
            let sigma3 = (shadow.BlurAsSigma() * 3.).ceil();
            let mut rect = *with_offset(style, outer, shadow.Spread()).getBounds();
            rect.outset(sigma3, sigma3);
            rect.offset(shadow.X(), shadow.Y());
            result.Unite(&outsets(&rect));
        }
    }
    if style.HasOutline() && !style.OutlineStyleIsAuto() && *style.OutlineWidth() > 0 {
        let extent = *style.OutlineOffset() as f32 + *style.OutlineWidth() as f32;
        result.Unite(&outsets(with_offset(style, outer, extent).getBounds()));
    }
    result
}

// GraphicsContext records the native verbs, including rational conics.
fn commands(path: &SkPath) -> Vec<PaintPathCommand> {
    use PaintPathVerb::*;
    let mut out = Vec::with_capacity(path.verbs().len());
    let mut iter = path.iter();
    while let Some(rec) = iter.next() {
        let point = |i: usize| Offset {
            x: rec.fPoints[i].x() as f64,
            y: rec.fPoints[i].y() as f64,
        };
        let mut cmd = PaintPathCommand::default();
        match rec.fVerb {
            SkPathVerb::kMove => cmd.point = point(0),
            SkPathVerb::kLine => {
                cmd.verb = kLineTo;
                cmd.point = point(1);
            }
            SkPathVerb::kQuad | SkPathVerb::kConic => {
                cmd.verb = kQuadraticTo;
                if rec.fVerb == SkPathVerb::kConic {
                    cmd.verb = kConicTo;
                    cmd.conic_weight = rec.conicWeight() as f64;
                }
                cmd.control1 = point(1);
                cmd.point = point(2);
            }
            SkPathVerb::kCubic => {
                cmd.verb = kCubicTo;
                cmd.control1 = point(1);
                cmd.control2 = point(2);
                cmd.point = point(3);
            }
            SkPathVerb::kClose => cmd.verb = kClose,
        }
        out.push(cmd);
    }
    out
}

/// box_painter_base.cc:1477-1494 clips to the unstroked path.
pub fn BackgroundClip(
    style: &ComputedStyle,
    outer: PhysicalRect,
    inside: PhysicalRect,
) -> (Vec<PaintPathCommand>, bool) {
    let path = if shape(style).HasSeparateInnerShape() {
        inner(style, inside)
    } else {
        base(style, outer)
    };
    (commands(&path), even_odd(&path))
}

fn even_odd(path: &SkPath) -> bool {
    path.getFillType() == skia::include::core::SkPathTypes::SkPathFillType::kEvenOdd
}

/// core/paint/border_shape_painter.cc:197-255. Return the logical side's
/// physical color index and the filled border area.
pub fn BorderArea(
    style: &ComputedStyle,
    outer: PhysicalRect,
    inside: PhysicalRect,
) -> (usize, Vec<PaintPathCommand>, bool) {
    let (edge, width) = RelevantSideForBorderShape(style);
    let path = base(style, outer);
    let band = if shape(style).HasSeparateInnerShape() {
        Op(&path, &inner(style, inside), kDifference_SkPathOp).unwrap_or_default()
    } else if width > 0. {
        stroke(style, &path, width)
    } else {
        return (edge, Vec::new(), false);
    };
    // PathOps can return even-odd contours regardless of the input rule.
    (edge, commands(&band), even_odd(&band))
}

/// BorderShapePainter::PaintOutline, border_shape_painter.cc:294-304.
/// The caller fills each pair of offset paths using the even-odd rule.
pub fn OutlineBand(
    style: &ComputedStyle,
    reference: PhysicalRect,
    outer: f32,
    inner: f32,
) -> Vec<PaintPathCommand> {
    let mut band = commands(&with_offset(style, reference, outer));
    band.extend(commands(&with_offset(style, reference, inner)));
    band
}
