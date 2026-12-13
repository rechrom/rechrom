//! Blink's platform Path and PathBuilder (third_party/blink/renderer/
//! platform/geometry/path.h and path_builder.h/.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): an immutable SkPath value and
//! the SkPathBuilder that builds it, for the canvas paths (CanvasPath,
//! Path2D).
//!
//! Blink keeps both in platform/geometry. Rechrom's platform geometry root
//! (`foundation`) names no Skia, so the canvas engine, which may name the
//! `skia` base root, holds the SkPath-backed pair; only the members
//! CanvasPath and Path2D call are translated. The SVG path builder feeds a
//! PathBuilder through `foundation::svg_path_byte_stream::NativePathSink`
//! (Blink's SVGPathBuilder holds a PathBuilder&).
#![allow(non_snake_case, non_upper_case_globals)]

use std::cell::{Cell, RefCell};

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::svg_path_byte_stream::NativePathSink;
use foundation::WindRule;
use gfx::{PointF, RectF, SizeF};
use skia::include::core::SkPathTypes::{SkPathDirection, SkPathFillType};
use skia::src::core::SkMatrix::SkMatrix;
use skia::src::core::SkPath::{AddPathMode, SkPath};
use skia::src::core::SkPathBuilder::{ArcSize, SkPathBuilder};
use skia::src::core::SkPoint::SkPoint;
use skia::src::core::SkRRect::SkRRect;
use skia::src::core::SkRect::SkRect;

/// wtf/math_extras.h kTwoPiFloat.
pub const kTwoPiFloat: f32 = 2.0 * std::f32::consts::PI;
/// wtf/math_extras.h kPiOverTwoFloat.
pub const kPiOverTwoFloat: f32 = std::f32::consts::FRAC_PI_2;

/// gfx::PointFToSkPoint (ui/gfx/geometry/skia_conversions.h).
fn PointFToSkPoint(point: PointF) -> SkPoint {
    SkPoint::make(point.x(), point.y())
}

/// gfx::SkRectToRectF (ui/gfx/geometry/skia_conversions.cc).
fn SkRectToRectF(rect: &SkRect) -> RectF {
    RectF::new(
        PointF::new(rect.fLeft, rect.fTop),
        SizeF::new(rect.fRight - rect.fLeft, rect.fBottom - rect.fTop),
    )
}

/// AffineTransform::ToSkMatrix (platform/transforms/affine_transform.cc):
/// SkMatrix::MakeAll(a, c, e, b, d, f, 0, 0, 1) in SkScalar.
pub fn AffineTransformToSkMatrix(transform: &AffineTransform) -> SkMatrix {
    SkMatrix::MakeAll(
        transform.A() as f32,
        transform.C() as f32,
        transform.E() as f32,
        transform.B() as f32,
        transform.D() as f32,
        transform.F() as f32,
        0.0,
        0.0,
        1.0,
    )
}

/// WebCoreWindRuleToSkFillType (platform/geometry/skia_geometry_utils.h).
fn WebCoreWindRuleToSkFillType(rule: WindRule) -> SkPathFillType {
    match rule {
        WindRule::RULE_EVENODD => SkPathFillType::kEvenOdd,
        WindRule::RULE_NONZERO => SkPathFillType::kWinding,
    }
}

/// WebCoreFloatNearlyEqual (platform/geometry/skia_geometry_utils.h):
/// SkScalarNearlyEqual with SK_ScalarNearlyZero (1 / 4096).
fn WebCoreFloatNearlyEqual(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0 / 4096.0
}

/// Rad2deg (wtf/math_extras.h).
fn Rad2deg(radians: f32) -> f32 {
    radians * (180.0 / std::f32::consts::PI)
}

/// EllipseIsRenderable (platform/geometry/path.h): the DCHECK of the
/// ellipse helpers.
pub fn EllipseIsRenderable(start_angle: f32, end_angle: f32) -> bool {
    ((end_angle - start_angle).abs() < kTwoPiFloat)
        || WebCoreFloatNearlyEqual((end_angle - start_angle).abs(), kTwoPiFloat)
}

/// blink::Path (platform/geometry/path.h): an immutable SkPath.
#[derive(Clone, Default)]
pub struct Path {
    path_: SkPath,
}

impl Path {
    pub fn new() -> Self {
        Self::default()
    }

    /// Path(const SkPath&).
    pub fn FromSkPath(path: SkPath) -> Self {
        Self { path_: path }
    }

    /// Path::GetSkPath.
    pub fn GetSkPath(&self) -> &SkPath {
        &self.path_
    }

    /// Path::IsEmpty.
    pub fn IsEmpty(&self) -> bool {
        self.path_.isEmpty()
    }
}

/// blink::PathBuilder (path_builder.h:56-142).
#[derive(Default)]
pub struct PathBuilder {
    builder_: SkPathBuilder,
    current_path_: RefCell<Option<Path>>,
    current_bounds_: Cell<Option<RectF>>,
}

impl PathBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// PathBuilder(const Path&) (path_builder.cc:107).
    pub fn FromPath(path: &Path) -> Self {
        Self {
            builder_: SkPathBuilder::from_path(path.GetSkPath()),
            current_path_: RefCell::new(None),
            current_bounds_: Cell::new(None),
        }
    }

    /// path_builder.cc:109-112.
    fn ClearCachedData(&mut self) {
        *self.current_path_.get_mut() = None;
        self.current_bounds_.set(None);
    }

    /// path_builder.cc:114-117.
    pub fn Reset(&mut self) {
        self.builder_.reset();
        self.ClearCachedData();
    }

    /// path_builder.cc:119-122.
    pub fn Finalize(&mut self) -> Path {
        self.ClearCachedData();
        Path::FromSkPath(self.builder_.detach(None))
    }

    /// path_builder.cc:124-129.
    pub fn BoundingRect(&self) -> RectF {
        if let Some(bounds) = self.current_bounds_.get() {
            return bounds;
        }
        let bounds = SkRectToRectF(&self.builder_.computeBounds());
        self.current_bounds_.set(Some(bounds));
        bounds
    }

    /// path_builder.cc:131-137.
    pub fn CurrentPath(&self) -> Path {
        self.current_path_
            .borrow_mut()
            .get_or_insert_with(|| Path::FromSkPath(self.builder_.snapshot(None)))
            .clone()
    }

    /// path_builder.cc:139-144.
    pub fn CurrentPoint(&self) -> Option<PointF> {
        self.builder_
            .getLastPt()
            .map(|point| PointF::new(point.x(), point.y()))
    }

    /// path_builder.h:81.
    pub fn IsEmpty(&self) -> bool {
        self.builder_.isEmpty()
    }

    /// path_builder.h:86.
    pub fn SetIsVolatile(&mut self, is_volatile: bool) {
        self.builder_.setIsVolatile(is_volatile);
    }

    /// path_builder.cc:146-151.
    pub fn Close(&mut self) -> &mut Self {
        self.builder_.close();
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:153-158.
    pub fn MoveTo(&mut self, pt: PointF) -> &mut Self {
        self.builder_.moveTo(PointFToSkPoint(pt));
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:160-165.
    pub fn LineTo(&mut self, pt: PointF) -> &mut Self {
        self.builder_.lineTo(PointFToSkPoint(pt));
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:167-173.
    pub fn QuadTo(&mut self, ctrl: PointF, pt: PointF) -> &mut Self {
        self.builder_.quadTo(PointFToSkPoint(ctrl), PointFToSkPoint(pt));
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:175-183.
    pub fn CubicTo(&mut self, ctrl1: PointF, ctrl2: PointF, pt: PointF) -> &mut Self {
        self.builder_
            .cubicTo(PointFToSkPoint(ctrl1), PointFToSkPoint(ctrl2), PointFToSkPoint(pt));
        self.ClearCachedData();
        self
    }

    /// The SVG arc: path_builder.cc:185-199 (SkPathBuilder::arcTo with an
    /// arc size and direction).
    pub fn ArcToSvg(
        &mut self,
        p: PointF,
        radius_x: f32,
        radius_y: f32,
        x_rotate: f32,
        large_arc: bool,
        sweep: bool,
    ) -> &mut Self {
        self.builder_.arcToSvg(
            SkPoint::make(radius_x, radius_y),
            x_rotate,
            if large_arc {
                ArcSize::kLarge_ArcSize
            } else {
                ArcSize::kSmall_ArcSize
            },
            if sweep {
                SkPathDirection::kCW
            } else {
                SkPathDirection::kCCW
            },
            PointFToSkPoint(p),
        );
        self.ClearCachedData();
        self
    }

    /// The tangent arc: path_builder.cc:201-208 (SkPathBuilder::arcTo(p1,
    /// p2, radius), `arcToPoints` in the translated Skia).
    pub fn ArcTo(&mut self, p1: PointF, p2: PointF, radius: f32) -> &mut Self {
        self.builder_
            .arcToPoints(PointFToSkPoint(p1), PointFToSkPoint(p2), radius);
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:210-218.
    pub fn AddRect(&mut self, origin: PointF, opposite_point: PointF) -> &mut Self {
        self.builder_.addRect(
            &SkRect::MakeLTRB(origin.x(), origin.y(), opposite_point.x(), opposite_point.y()),
            SkPathDirection::kCW,
            0,
        );
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:220-226 (SkPathBuilder::addPath's default
    /// kAppend_AddPathMode).
    pub fn AddPath(&mut self, src: &Path, transform: &AffineTransform) -> &mut Self {
        self.builder_.addPath(
            src.GetSkPath(),
            &AffineTransformToSkMatrix(transform),
            AddPathMode::kAppend_AddPathMode,
        );
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:228-236 over FloatRoundedRect's SkRRect conversion
    /// (float_rounded_rect.cc: radii in SkRRect corner order upper-left,
    /// upper-right, lower-right, lower-left). `radii` is in that order.
    pub fn AddRoundedRect(&mut self, rect: RectF, radii: [SizeF; 4], clockwise: bool) -> &mut Self {
        let radii = radii.map(|radius| SkPoint::make(radius.width(), radius.height()));
        let rrect = SkRRect::MakeRectRadii(
            &SkRect::MakeLTRB(rect.x(), rect.y(), rect.right(), rect.bottom()),
            &radii,
        );
        self.builder_.addRRect(
            &rrect,
            if clockwise {
                SkPathDirection::kCW
            } else {
                SkPathDirection::kCCW
            },
            /* start at upper-left after corner radius */ 0,
        );
        self.ClearCachedData();
        self
    }

    /// AddEllipse without rotation (path_builder.cc:400-435).
    pub fn AddEllipse(
        &mut self,
        p: PointF,
        radius_x: f32,
        radius_y: f32,
        start_angle: f32,
        end_angle: f32,
    ) -> &mut Self {
        debug_assert!(EllipseIsRenderable(start_angle, end_angle));
        debug_assert!(start_angle >= 0.0);
        debug_assert!(start_angle < kTwoPiFloat);

        let oval = SkRect::MakeLTRB(
            p.x() - radius_x,
            p.y() - radius_y,
            p.x() + radius_x,
            p.y() + radius_y,
        );

        let start_degrees = Rad2deg(start_angle);
        let sweep_degrees = Rad2deg(end_angle - start_angle);

        // We can't use SkPath::addOval(), because addOval() makes a new
        // sub-path. addOval() calls moveTo() and close() internally.

        // Use 180, not 360, because SkPath::arcTo(oval, angle, 360, false)
        // draws nothing.
        if WebCoreFloatNearlyEqual(sweep_degrees.abs(), 360.0) {
            // incReserve() results in a single allocation instead of
            // multiple as is done by multiple calls to arcTo().
            self.builder_.incReserve(10, 5, 4);
            // SkPath::arcTo can't handle the sweepAngle that is equal to or
            // greater than 2Pi.
            let sweep180 = 180.0_f32.copysign(sweep_degrees);
            self.builder_.arcTo(&oval, start_degrees, sweep180, false);
            self.builder_
                .arcTo(&oval, start_degrees + sweep180, sweep180, false);
        } else {
            self.builder_.arcTo(&oval, start_degrees, sweep_degrees, false);
        }
        self.ClearCachedData();
        self
    }

    /// AddEllipse with rotation (path_builder.cc:437-459).
    pub fn AddRotatedEllipse(
        &mut self,
        p: PointF,
        radius_x: f32,
        radius_y: f32,
        rotation: f32,
        start_angle: f32,
        end_angle: f32,
    ) -> &mut Self {
        debug_assert!(EllipseIsRenderable(start_angle, end_angle));
        debug_assert!(start_angle >= 0.0);
        debug_assert!(start_angle < kTwoPiFloat);

        if rotation == 0.0 {
            return self.AddEllipse(p, radius_x, radius_y, start_angle, end_angle);
        }

        // Add an arc after the relevant transform.
        let mut ellipse_transform = AffineTransform::new(1.0, 0.0, 0.0, 1.0, p.x() as f64, p.y() as f64);
        ellipse_transform.RotateRadians(rotation as f64);
        debug_assert!(ellipse_transform.IsInvertible());
        let inverse_ellipse_transform = ellipse_transform.Inverse();
        self.Transform(&inverse_ellipse_transform);
        self.AddEllipse(PointF::default(), radius_x, radius_y, start_angle, end_angle);
        self.Transform(&ellipse_transform)
    }

    /// AddEllipse(center, radius_x, radius_y) (path_builder.cc:469-480):
    /// start at 3 o'clock, add clock-wise.
    pub fn AddOval(&mut self, center: PointF, radius_x: f32, radius_y: f32) -> &mut Self {
        self.builder_.addOval(
            &SkRect::MakeLTRB(
                center.x() - radius_x,
                center.y() - radius_y,
                center.x() + radius_x,
                center.y() + radius_y,
            ),
            SkPathDirection::kCW,
            1,
        );
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:482-493.
    pub fn SetWindRule(&mut self, rule: WindRule) -> &mut Self {
        let fill_type = WebCoreWindRuleToSkFillType(rule);
        if fill_type == self.builder_.fillType() {
            return self;
        }
        self.builder_.setFillType(fill_type);
        self.ClearCachedData();
        self
    }

    /// path_builder.cc:502-507.
    pub fn Transform(&mut self, xform: &AffineTransform) -> &mut Self {
        self.builder_.transform(&AffineTransformToSkMatrix(xform));
        self.ClearCachedData();
        self
    }
}

/// SVGPathBuilder's PathBuilder (core/svg/svg_path_builder.cc:45-108): the
/// shared SVG path normalization emits into the canvas PathBuilder.
impl NativePathSink for PathBuilder {
    fn SetWindRule(&mut self, rule: WindRule) {
        PathBuilder::SetWindRule(self, rule);
    }
    fn MoveTo(&mut self, point: PointF) {
        PathBuilder::MoveTo(self, point);
    }
    fn LineTo(&mut self, point: PointF) {
        PathBuilder::LineTo(self, point);
    }
    fn QuadTo(&mut self, control: PointF, point: PointF) {
        PathBuilder::QuadTo(self, control, point);
    }
    fn CubicTo(&mut self, control1: PointF, control2: PointF, point: PointF) {
        PathBuilder::CubicTo(self, control1, control2, point);
    }
    fn ArcTo(&mut self, corner: PointF, next: PointF, radius: f32) {
        PathBuilder::ArcTo(self, corner, next, radius);
    }
    fn ArcToSvg(&mut self, radii: PointF, angle: f32, large: bool, sweep: bool, point: PointF) {
        PathBuilder::ArcToSvg(self, point, radii.x(), radii.y(), angle, large, sweep);
    }
    fn Close(&mut self) {
        PathBuilder::Close(self);
    }
    fn Oval(&mut self, rect: RectF) {
        let center = PointF::new(rect.x() + rect.width() / 2.0, rect.y() + rect.height() / 2.0);
        PathBuilder::AddOval(self, center, rect.width() / 2.0, rect.height() / 2.0);
    }
    /// `radii` in FloatRoundedRect order TL, TR, BR, BL (the SkRRect
    /// corner order).
    fn RoundedRect(&mut self, rect: RectF, radii: [PointF; 4]) {
        let radii = radii.map(|radius| SizeF::new(radius.x(), radius.y()));
        PathBuilder::AddRoundedRect(self, rect, radii, true);
    }
}
