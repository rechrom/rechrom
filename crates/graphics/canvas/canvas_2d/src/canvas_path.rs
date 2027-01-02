//! Blink's CanvasPath (third_party/blink/renderer/modules/canvas/canvas2d/
//! canvas_path.h/.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the
//! path API Path2D and CanvasRenderingContext2D share (moveTo ... ellipse,
//! closePath) over a PathBuilder, with the LineBuilder / ArcBuilder that
//! keep a lone line or arc out of the path until it is needed.
//!
//! The arguments arrive as the IDL `unrestricted double`s (the WebAPI
//! canvas area converts the script values); exceptions return as
//! [`CanvasPathException`] (Blink's ExceptionState). CanvasPath's virtual
//! GetTransform() is the owner's current transform: the identity for a
//! Path2D (canvas_path.h:122-125); a CanvasRenderingContext2D, once it has a
//! script binding, sets its state's transform through [`CanvasPath::SetTransform`].
#![allow(non_snake_case, non_upper_case_globals)]

use std::cell::RefCell;

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::RuntimeEnabledFeatures;
use gfx::{PointF, RectF, SizeF};

use crate::path_builder::{kPiOverTwoFloat, kTwoPiFloat, EllipseIsRenderable, Path, PathBuilder};

/// base::saturated_cast<float>(double): NaN stays NaN, values beyond the
/// float range become +/- infinity (float has infinity), as Rust's `as`.
#[inline]
fn SaturatedCast(value: f64) -> f32 {
    value as f32
}

/// StrFloatCat (canvas_path.cc:71-73): String::Number(float) is the
/// shortest round-tripping form.
fn StrFloatCat(leading: &str, value: f32, trailing: &str) -> String {
    format!("{leading}{value}{trailing}")
}

/// The exception a CanvasPath operation throws (ExceptionState).
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasPathException {
    /// DOMExceptionCode::kIndexSizeError with its message.
    IndexSizeError(String),
    /// ThrowRangeError with its message.
    RangeError(String),
}

/// One roundRect radius: V8UnionDOMPointInitOrUnrestrictedDouble, its
/// DOMPointInit member reduced to the x / y CanvasPath reads.
#[derive(Clone, Copy, Debug)]
pub enum CanvasRoundRectRadius {
    UnrestrictedDouble(f64),
    DOMPointInit { x: f64, y: f64 },
}

/// CanvasPath::Line (canvas_path.h:58-61).
#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    pub start: PointF,
    pub end: PointF,
}

/// CanvasPath::Arc (canvas_path.h:63-71).
#[derive(Clone, Copy, Debug, Default)]
pub struct Arc {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub start_angle_radians: f32,
    pub sweep_angle_radians: f32,
    /// Whether the path was closed.
    pub closed: bool,
}

/// gfx::BoundingRect(p1, p2).
fn BoundingRect(p1: PointF, p2: PointF) -> RectF {
    let (left, right) = (p1.x().min(p2.x()), p1.x().max(p2.x()));
    let (top, bottom) = (p1.y().min(p2.y()), p1.y().max(p2.y()));
    RectF::new(PointF::new(left, top), SizeF::new(right - left, bottom - top))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum LineState {
    #[default]
    kEmpty,
    kStartingPoint,
    /// Indicates LineTo() was called.
    kLine,
}

/// CanvasPath::LineBuilder (canvas_path.h:208-268).
#[derive(Clone, Copy, Debug, Default)]
struct LineBuilder {
    state_: LineState,
    line_: Line,
}

impl LineBuilder {
    fn IsEmpty(&self) -> bool {
        self.state_ == LineState::kEmpty
    }
    fn Clear(&mut self) {
        self.state_ = LineState::kEmpty;
    }
    fn MoveTo(&mut self, point: PointF) {
        debug_assert_eq!(self.state_, LineState::kEmpty);
        self.state_ = LineState::kStartingPoint;
        self.line_.start = point;
    }
    /// Returns true if LineTo() may be called.
    fn CanCreateLineTo(&self) -> bool {
        self.state_ == LineState::kStartingPoint
    }
    fn LineTo(&mut self, point: PointF) {
        debug_assert!(self.CanCreateLineTo());
        self.state_ = LineState::kLine;
        self.line_.end = point;
    }
    fn HasLineTo(&self) -> bool {
        self.state_ == LineState::kLine
    }
    fn starting_point(&self) -> PointF {
        debug_assert!(!self.IsEmpty());
        self.line_.start
    }
    fn ending_point(&self) -> PointF {
        debug_assert_eq!(self.state_, LineState::kLine);
        self.line_.end
    }
    /// canvas_path.cc:723-729.
    fn BoundingRect(&self) -> RectF {
        debug_assert_ne!(self.state_, LineState::kEmpty);
        if self.state_ == LineState::kStartingPoint {
            return BoundingRect(self.line_.start, self.line_.start);
        }
        BoundingRect(self.line_.start, self.line_.end)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ArcState {
    #[default]
    kEmpty,
    /// ArcTo() was called.
    kArc,
    /// Close() was called after ArcTo().
    kClosed,
}

/// CanvasPath::ArcBuilder (canvas_path.h:270-327).
#[derive(Clone, Copy, Debug, Default)]
struct ArcBuilder {
    state_: ArcState,
    arc_: Arc,
}

impl ArcBuilder {
    fn IsEmpty(&self) -> bool {
        self.state_ == ArcState::kEmpty
    }
    fn Clear(&mut self) {
        self.state_ = ArcState::kEmpty;
    }
    /// Returns true if ArcTo() may be called.
    fn CanCreateArcTo(&self) -> bool {
        self.state_ == ArcState::kEmpty
    }
    fn IsClosed(&self) -> bool {
        self.state_ == ArcState::kClosed
    }
    fn Close(&mut self) {
        // Close() may be called multiple times.
        debug_assert!(matches!(self.state_, ArcState::kClosed | ArcState::kArc));
        self.state_ = ArcState::kClosed;
        self.arc_.closed = true;
    }
    fn ArcTo(&mut self, x: f32, y: f32, radius: f32, start_angle_radians: f32, sweep_angle_radians: f32) {
        debug_assert!(self.CanCreateArcTo());
        self.state_ = ArcState::kArc;
        self.arc_ = Arc {
            x,
            y,
            radius,
            start_angle_radians,
            sweep_angle_radians,
            closed: false,
        };
    }
    fn HasArcOrIsClosed(&self) -> bool {
        matches!(self.state_, ArcState::kArc | ArcState::kClosed)
    }
    /// canvas_path.cc:731-736.
    fn BoundingRect(&self) -> RectF {
        debug_assert_ne!(self.state_, ArcState::kEmpty);
        BoundingRect(
            PointF::new(self.arc_.x - self.arc_.radius, self.arc_.y - self.arc_.radius),
            PointF::new(self.arc_.x + self.arc_.radius, self.arc_.y + self.arc_.radius),
        )
    }
    /// canvas_path.cc:738-747.
    fn UpdatePath(&self, path_builder: &mut PathBuilder) {
        debug_assert_ne!(self.state_, ArcState::kEmpty);
        path_builder.AddEllipse(
            PointF::new(self.arc_.x, self.arc_.y),
            self.arc_.radius,
            self.arc_.radius,
            self.arc_.start_angle_radians,
            self.arc_.start_angle_radians + self.arc_.sweep_angle_radians,
        );
        if self.state_ == ArcState::kClosed {
            path_builder.Close();
        }
    }
}

/// AdjustEndAngle (canvas_path.cc:261-303).
fn AdjustEndAngle(start_angle: f32, end_angle: f32, anticlockwise: bool) -> f32 {
    let mut new_end_angle = end_angle;
    // http://www.whatwg.org/specs/web-apps/current-work/multipage/the-canvas-element.html#dom-context-2d-arc
    // If the anticlockwise argument is false and endAngle-startAngle is equal
    // to or greater than 2pi, or, if the anticlockwise argument is true and
    // startAngle-endAngle is equal to or greater than 2pi, then the arc is
    // the whole circumference of this ellipse, and the point at startAngle
    // along this circle's circumference, measured in radians clockwise from
    // the ellipse's semi-major axis, acts as both the start point and the end
    // point.
    if !anticlockwise && end_angle - start_angle >= kTwoPiFloat {
        new_end_angle = start_angle + kTwoPiFloat;
    } else if anticlockwise && start_angle - end_angle >= kTwoPiFloat {
        new_end_angle = start_angle - kTwoPiFloat;
        // Otherwise, the arc is the path along the circumference of this
        // ellipse from the start point to the end point, going anti-clockwise
        // if the anticlockwise argument is true, and clockwise otherwise.
        // Since the points are on the ellipse, as opposed to being simply
        // angles from zero, the arc can never cover an angle greater than 2pi
        // radians.
        //
        // NOTE: When startAngle = 0, endAngle = 2Pi and anticlockwise = true,
        // the spec does not indicate clearly. We draw the entire circle,
        // because some web sites use arc(x, y, r, 0, 2*Math.PI, true) to draw
        // circle. We preserve backward-compatibility.
    } else if !anticlockwise && start_angle > end_angle {
        new_end_angle = start_angle + (kTwoPiFloat - (start_angle - end_angle) % kTwoPiFloat);
    } else if anticlockwise && start_angle < end_angle {
        new_end_angle = start_angle - (kTwoPiFloat - (end_angle - start_angle) % kTwoPiFloat);
    }

    debug_assert!(EllipseIsRenderable(start_angle, new_end_angle));
    debug_assert!(
        (anticlockwise && (start_angle >= new_end_angle))
            || (!anticlockwise && (new_end_angle >= start_angle))
    );
    new_end_angle
}

/// GetPointOnEllipse (canvas_path.cc:309-313).
fn GetPointOnEllipse(radius_x: f32, radius_y: f32, theta: f32) -> PointF {
    PointF::new(radius_x * theta.cos(), radius_y * theta.sin())
}

/// CanonicalizeAngle (canvas_path.cc:315-333): 0 <= start_angle < 2*PI.
fn CanonicalizeAngle(start_angle: &mut f32, end_angle: &mut f32) {
    // Make 0 <= startAngle < 2*PI. fmodf keeps the dividend's sign, as
    // Rust's `%` on f32.
    let mut new_start_angle = *start_angle % kTwoPiFloat;

    if new_start_angle < 0.0 {
        new_start_angle += kTwoPiFloat;
        // Check for possible catastrophic cancellation in cases where
        // newStartAngle was a tiny negative number (c.f. crbug.com/503422)
        if new_start_angle >= kTwoPiFloat {
            new_start_angle -= kTwoPiFloat;
        }
    }

    let delta = new_start_angle - *start_angle;
    *start_angle = new_start_angle;
    *end_angle += delta;

    debug_assert!(new_start_angle >= 0.0);
    debug_assert!(new_start_angle < kTwoPiFloat);
}

/// Blink CanvasPath (canvas_path.h:52-347).
pub struct CanvasPath {
    /// This mirrors state that is stored in CanvasRenderingContext2DState
    /// (canvas_path.h:184-190).
    is_transform_invertible_: bool,
    /// GetTransform(): the identity for a Path2D.
    transform_: AffineTransform,
    line_builder_: LineBuilder,
    arc_builder_: ArcBuilder,
    /// `path_builder_` may be lazily updated from one of the builders. As
    /// such, it needs to be mutable (canvas_path.h:340-342).
    path_builder_: RefCell<PathBuilder>,
}

impl Default for CanvasPath {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasPath {
    /// CanvasPath() (canvas_path.h:166).
    pub fn new() -> Self {
        let mut path_builder = PathBuilder::new();
        path_builder.SetIsVolatile(true);
        Self::WithBuilder(path_builder)
    }

    /// CanvasPath(const Path&) (canvas_path.h:167-169).
    pub fn FromPath(path: &Path) -> Self {
        let mut path_builder = PathBuilder::FromPath(path);
        path_builder.SetIsVolatile(true);
        Self::WithBuilder(path_builder)
    }

    fn WithBuilder(path_builder: PathBuilder) -> Self {
        Self {
            is_transform_invertible_: true,
            transform_: AffineTransform::default(),
            line_builder_: LineBuilder::default(),
            arc_builder_: ArcBuilder::default(),
            path_builder_: RefCell::new(path_builder),
        }
    }

    /// The owner's current transform (GetTransform()) and the cached
    /// IsTransformInvertible() bit (SetIsTransformInvertible,
    /// canvas_path.h:170-172).
    pub fn SetTransform(&mut self, transform: AffineTransform) {
        self.is_transform_invertible_ = transform.IsInvertible();
        self.transform_ = transform;
    }

    /// GetTransform (canvas_path.h:122-125).
    pub fn GetTransform(&self) -> AffineTransform {
        self.transform_
    }

    /// IsTransformInvertible (canvas_path.h:349-355).
    #[inline]
    pub fn IsTransformInvertible(&self) -> bool {
        debug_assert_eq!(self.is_transform_invertible_, self.GetTransform().IsInvertible());
        self.is_transform_invertible_
    }

    /// GetPath (canvas_path.h:129-132).
    pub fn GetPath(&self) -> Path {
        self.UpdatePathFromLineOrArcIfNecessary();
        self.path_builder_.borrow().CurrentPath()
    }

    /// IsLine (canvas_path.h:137).
    pub fn IsLine(&self) -> bool {
        self.line_builder_.HasLineTo()
    }

    /// IsArc (canvas_path.h:142).
    pub fn IsArc(&self) -> bool {
        self.arc_builder_.HasArcOrIsClosed()
    }

    /// line() (canvas_path.h:145-148).
    pub fn GetLine(&self) -> Line {
        debug_assert!(self.IsLine());
        self.line_builder_.line_
    }

    /// arc() (canvas_path.h:151-154); renamed because Rust has no overload
    /// beside the arc() operation.
    pub fn GetArc(&self) -> Arc {
        debug_assert!(self.IsArc());
        self.arc_builder_.arc_
    }

    /// IsEmpty (canvas_path.h:156-159).
    pub fn IsEmpty(&self) -> bool {
        self.line_builder_.IsEmpty() && self.arc_builder_.IsEmpty() && self.path_builder_.borrow().IsEmpty()
    }

    /// BoundingRect (canvas_path.cc:714-721).
    pub fn BoundingRect(&self) -> RectF {
        if !self.line_builder_.IsEmpty() {
            return self.line_builder_.BoundingRect();
        } else if self.IsArc() {
            return self.arc_builder_.BoundingRect();
        }
        self.path_builder_.borrow().BoundingRect()
    }

    /// Clear (canvas_path.h:174-178).
    pub fn Clear(&mut self) {
        self.line_builder_.Clear();
        self.arc_builder_.Clear();
        self.path_builder_.get_mut().Reset();
    }

    /// GetModifiablePath (canvas_path.h:180-183).
    pub fn GetModifiablePath(&mut self) -> &mut PathBuilder {
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();
        self.path_builder_.get_mut()
    }

    /// Replace the path builder (Path2D's string constructor assigns
    /// `GetModifiablePath() = PathBuilder(...)`, path_2d.h:110).
    pub fn SetModifiablePath(&mut self, path_builder: PathBuilder) {
        *self.GetModifiablePath() = path_builder;
    }

    /// DoesPathNeedUpdatingFromLineOrArc (canvas_path.h:329-332).
    fn DoesPathNeedUpdatingFromLineOrArc(&self) -> bool {
        (!self.line_builder_.IsEmpty() || !self.arc_builder_.IsEmpty())
            && self.path_builder_.borrow().IsEmpty()
    }

    /// canvas_path.cc:749-764.
    fn UpdatePathFromLineOrArcIfNecessary(&self) {
        if !self.DoesPathNeedUpdatingFromLineOrArc() {
            return;
        }
        let mut path_builder = self.path_builder_.borrow_mut();
        debug_assert!(path_builder.IsEmpty());
        if !self.line_builder_.IsEmpty() {
            // There is a starting point, but possibly no ending point.
            path_builder.MoveTo(self.line_builder_.starting_point());
            if self.IsLine() {
                path_builder.LineTo(self.line_builder_.ending_point());
            }
        } else {
            debug_assert!(!self.arc_builder_.IsEmpty());
            self.arc_builder_.UpdatePath(&mut path_builder);
        }
    }

    /// canvas_path.cc:766-770.
    fn UpdatePathFromLineOrArcIfNecessaryForMutation(&mut self) {
        self.UpdatePathFromLineOrArcIfNecessary();
        self.line_builder_.Clear();
        self.arc_builder_.Clear();
    }

    /// closePath (canvas_path.cc:77-105).
    pub fn closePath(&mut self) {
        if self.IsEmpty() {
            return;
        }
        // If the current path is a zero lengthed path (ex: moveTo p1 and
        // lineTo p1), then closePath is no op.
        let path_bounds = self.path_builder_.borrow().BoundingRect();
        if path_bounds.height() == 0.0
            && path_bounds.width() == 0.0
            && (self.IsLine()
                && self.line_builder_.BoundingRect().height() == 0.0
                && self.line_builder_.BoundingRect().width() == 0.0)
        {
            let p = self.path_builder_.borrow().CurrentPoint();
            self.Clear();
            if let Some(p) = p {
                self.moveTo(p.x() as f64, p.y() as f64);
            }
            return;
        }

        if self.IsArc() {
            // Only the first close does something.
            if !self.arc_builder_.IsClosed() {
                self.path_builder_.get_mut().Reset();
                self.arc_builder_.Close();
            }
        } else {
            self.UpdatePathFromLineOrArcIfNecessaryForMutation();
            self.path_builder_.get_mut().Close();
        }
    }

    /// moveTo (canvas_path.cc:107-123).
    pub fn moveTo(&mut self, double_x: f64, double_y: f64) {
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let mut point = PointF::new(x, y);
        if !self.IsTransformInvertible() {
            point = self.GetTransform().MapPoint(&point);
        }
        if self.IsEmpty() {
            self.line_builder_.MoveTo(point);
        } else {
            self.UpdatePathFromLineOrArcIfNecessaryForMutation();
            self.path_builder_.get_mut().MoveTo(point);
        }
    }

    /// lineTo (canvas_path.cc:125-151).
    pub fn lineTo(&mut self, double_x: f64, double_y: f64) {
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let mut p1 = PointF::new(x, y);

        if !self.IsTransformInvertible() {
            p1 = self.GetTransform().MapPoint(&p1);
        }

        if self.IsEmpty() {
            self.line_builder_.MoveTo(p1);
        }

        if self.line_builder_.CanCreateLineTo() {
            // `path_builder_` may contain the move to, reset it so that if
            // `path_builder_` is needed it will be updated.
            self.path_builder_.get_mut().Reset();
            self.line_builder_.LineTo(p1);
            debug_assert!(self.IsLine());
            return;
        }
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();
        self.path_builder_.get_mut().LineTo(p1);
    }

    /// quadraticCurveTo (canvas_path.cc:153-180).
    pub fn quadraticCurveTo(&mut self, double_cpx: f64, double_cpy: f64, double_x: f64, double_y: f64) {
        let cpx = SaturatedCast(double_cpx);
        let cpy = SaturatedCast(double_cpy);
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);

        if !cpx.is_finite() || !cpy.is_finite() || !x.is_finite() || !y.is_finite() {
            return;
        }
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();
        let mut p1 = PointF::new(x, y);
        let mut cp = PointF::new(cpx, cpy);

        if !self.IsTransformInvertible() {
            p1 = self.GetTransform().MapPoint(&p1);
            cp = self.GetTransform().MapPoint(&cp);
        }

        let path_builder = self.path_builder_.get_mut();
        if path_builder.CurrentPoint().is_none() {
            path_builder.MoveTo(PointF::new(cpx, cpy));
        }

        path_builder.QuadTo(cp, p1);
    }

    /// bezierCurveTo (canvas_path.cc:182-215).
    pub fn bezierCurveTo(
        &mut self,
        double_cp1x: f64,
        double_cp1y: f64,
        double_cp2x: f64,
        double_cp2y: f64,
        double_x: f64,
        double_y: f64,
    ) {
        let cp1x = SaturatedCast(double_cp1x);
        let cp1y = SaturatedCast(double_cp1y);
        let cp2x = SaturatedCast(double_cp2x);
        let cp2y = SaturatedCast(double_cp2y);
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);
        if !cp1x.is_finite()
            || !cp1y.is_finite()
            || !cp2x.is_finite()
            || !cp2y.is_finite()
            || !x.is_finite()
            || !y.is_finite()
        {
            return;
        }
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();

        let mut p1 = PointF::new(x, y);
        let mut cp1 = PointF::new(cp1x, cp1y);
        let mut cp2 = PointF::new(cp2x, cp2y);

        if !self.IsTransformInvertible() {
            p1 = self.GetTransform().MapPoint(&p1);
            cp1 = self.GetTransform().MapPoint(&cp1);
            cp2 = self.GetTransform().MapPoint(&cp2);
        }
        let path_builder = self.path_builder_.get_mut();
        if path_builder.CurrentPoint().is_none() {
            path_builder.MoveTo(PointF::new(cp1x, cp1y));
        }

        path_builder.CubicTo(cp1, cp2, p1);
    }

    /// arcTo (canvas_path.cc:217-257).
    pub fn arcTo(
        &mut self,
        double_x1: f64,
        double_y1: f64,
        double_x2: f64,
        double_y2: f64,
        double_r: f64,
    ) -> Result<(), CanvasPathException> {
        let x1 = SaturatedCast(double_x1);
        let y1 = SaturatedCast(double_y1);
        let x2 = SaturatedCast(double_x2);
        let y2 = SaturatedCast(double_y2);
        let r = SaturatedCast(double_r);
        if !x1.is_finite() || !y1.is_finite() || !x2.is_finite() || !y2.is_finite() || !r.is_finite() {
            return Ok(());
        }

        if r < 0.0 {
            return Err(CanvasPathException::IndexSizeError(StrFloatCat(
                "The radius provided (",
                r,
                ") is negative.",
            )));
        }
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();

        let mut p1 = PointF::new(x1, y1);
        let mut p2 = PointF::new(x2, y2);

        if !self.IsTransformInvertible() {
            p1 = self.GetTransform().MapPoint(&p1);
            p2 = self.GetTransform().MapPoint(&p2);
        }

        let current_point = self.path_builder_.get_mut().CurrentPoint();
        match current_point {
            None => {
                self.path_builder_.get_mut().MoveTo(p1);
            }
            Some(current_point) if p1 == current_point || p1 == p2 || r == 0.0 => {
                self.lineTo(x1 as f64, y1 as f64);
            }
            Some(_) => {
                self.path_builder_.get_mut().ArcTo(p1, p2, r);
            }
        }
        Ok(())
    }

    /// The LineTo(CanvasPath*, p) helper (canvas_path.cc:305-307).
    fn LineToPoint(&mut self, p: PointF) {
        self.lineTo(p.x() as f64, p.y() as f64);
    }

    /// DegenerateEllipse (canvas_path.cc:335-423): a degenerated ellipse as
    /// lines to its start angle, its local maximum points (every 0.5Pi) and
    /// its end angle.
    #[allow(clippy::too_many_arguments)]
    fn DegenerateEllipse(
        &mut self,
        x: f32,
        y: f32,
        radius_x: f32,
        radius_y: f32,
        rotation: f32,
        start_angle: f32,
        end_angle: f32,
        anticlockwise: bool,
    ) {
        debug_assert!(EllipseIsRenderable(start_angle, end_angle));
        debug_assert!(start_angle >= 0.0);
        debug_assert!(start_angle < kTwoPiFloat);
        debug_assert!(
            (anticlockwise && (start_angle - end_angle) >= 0.0)
                || (!anticlockwise && (end_angle - start_angle) >= 0.0)
        );

        let center = PointF::new(x, y);
        let mut rotation_matrix = AffineTransform::default();
        rotation_matrix.RotateRadians(rotation as f64);
        let on_ellipse = |angle: f32| {
            let point = rotation_matrix.MapPoint(&GetPointOnEllipse(radius_x, radius_y, angle));
            PointF::new(center.x() + point.x(), center.y() + point.y())
        };
        // First, if the object's path has any subpaths, then the method must
        // add a straight line from the last point in the subpath to the start
        // point of the arc.
        self.LineToPoint(on_ellipse(start_angle));
        if (radius_x == 0.0 && radius_y == 0.0) || start_angle == end_angle {
            return;
        }

        if !anticlockwise {
            // start_angle - fmodf(start_angle, kPiOverTwoFloat) +
            // kPiOverTwoFloat is the one of (0, 0.5Pi, Pi, 1.5Pi, 2Pi) that is
            // the closest to start_angle on the clockwise direction.
            let mut angle = start_angle - start_angle % kPiOverTwoFloat + kPiOverTwoFloat;
            while angle < end_angle {
                self.LineToPoint(on_ellipse(angle));
                angle += kPiOverTwoFloat;
            }
        } else {
            let mut angle = start_angle - start_angle % kPiOverTwoFloat;
            while angle > end_angle {
                self.LineToPoint(on_ellipse(angle));
                angle -= kPiOverTwoFloat;
            }
        }

        self.LineToPoint(on_ellipse(end_angle));
    }

    /// arc (canvas_path.cc:427-478).
    pub fn arc(
        &mut self,
        double_x: f64,
        double_y: f64,
        double_radius: f64,
        double_start_angle: f64,
        double_end_angle: f64,
        anticlockwise: bool,
    ) -> Result<(), CanvasPathException> {
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);
        let radius = SaturatedCast(double_radius);
        let mut start_angle = SaturatedCast(double_start_angle);
        let mut end_angle = SaturatedCast(double_end_angle);
        if !x.is_finite()
            || !y.is_finite()
            || !radius.is_finite()
            || !start_angle.is_finite()
            || !end_angle.is_finite()
        {
            return Ok(());
        }

        if radius < 0.0 {
            return Err(CanvasPathException::IndexSizeError(StrFloatCat(
                "The radius provided (",
                radius,
                ") is negative.",
            )));
        }

        if !self.IsTransformInvertible() {
            return Ok(());
        }

        self.UpdatePathFromLineOrArcIfNecessaryForMutation();

        if radius == 0.0 || start_angle == end_angle {
            // The arc is empty but we still need to draw the connecting line.
            self.lineTo(
                (x + radius * start_angle.cos()) as f64,
                (y + radius * start_angle.sin()) as f64,
            );
            return Ok(());
        }

        CanonicalizeAngle(&mut start_angle, &mut end_angle);
        end_angle = AdjustEndAngle(start_angle, end_angle, anticlockwise);

        // TODO(348683485): small arcs don't render as well with ganesh. Use
        // old code path in this case.
        if self.IsEmpty() && RuntimeEnabledFeatures::CanvasUsesArcPaintOpEnabled() && radius >= 1.0 {
            let sweep_angle = end_angle - start_angle;
            self.arc_builder_.ArcTo(x, y, radius, start_angle, sweep_angle);
            debug_assert!(self.IsArc());
            return Ok(());
        }

        self.path_builder_
            .get_mut()
            .AddEllipse(PointF::new(x, y), radius, radius, start_angle, end_angle);
        Ok(())
    }

    /// ellipse (canvas_path.cc:480-537).
    #[allow(clippy::too_many_arguments)]
    pub fn ellipse(
        &mut self,
        double_x: f64,
        double_y: f64,
        double_radius_x: f64,
        double_radius_y: f64,
        double_rotation: f64,
        double_start_angle: f64,
        double_end_angle: f64,
        anticlockwise: bool,
    ) -> Result<(), CanvasPathException> {
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);
        let radius_x = SaturatedCast(double_radius_x);
        let radius_y = SaturatedCast(double_radius_y);
        let rotation = SaturatedCast(double_rotation);
        let mut start_angle = SaturatedCast(double_start_angle);
        let mut end_angle = SaturatedCast(double_end_angle);
        if !x.is_finite()
            || !y.is_finite()
            || !radius_x.is_finite()
            || !radius_y.is_finite()
            || !rotation.is_finite()
            || !start_angle.is_finite()
            || !end_angle.is_finite()
        {
            return Ok(());
        }

        if radius_x < 0.0 {
            return Err(CanvasPathException::IndexSizeError(StrFloatCat(
                "The major-axis radius provided (",
                radius_x,
                ") is negative.",
            )));
        }
        if radius_y < 0.0 {
            return Err(CanvasPathException::IndexSizeError(StrFloatCat(
                "The minor-axis radius provided (",
                radius_y,
                ") is negative.",
            )));
        }

        if !self.IsTransformInvertible() {
            return Ok(());
        }

        self.UpdatePathFromLineOrArcIfNecessaryForMutation();

        CanonicalizeAngle(&mut start_angle, &mut end_angle);
        let adjusted_end_angle = AdjustEndAngle(start_angle, end_angle, anticlockwise);
        if radius_x == 0.0 || radius_y == 0.0 || start_angle == adjusted_end_angle {
            // The ellipse is empty but we still need to draw the connecting
            // line to start point.
            self.DegenerateEllipse(
                x,
                y,
                radius_x,
                radius_y,
                rotation,
                start_angle,
                adjusted_end_angle,
                anticlockwise,
            );
            return Ok(());
        }

        self.path_builder_.get_mut().AddRotatedEllipse(
            PointF::new(x, y),
            radius_x,
            radius_y,
            rotation,
            start_angle,
            adjusted_end_angle,
        );
        Ok(())
    }

    /// rect (canvas_path.cc:539-563).
    pub fn rect(&mut self, double_x: f64, double_y: f64, double_width: f64, double_height: f64) {
        let x = SaturatedCast(double_x);
        let y = SaturatedCast(double_y);
        let width = SaturatedCast(double_width);
        let height = SaturatedCast(double_height);
        if !self.IsTransformInvertible() {
            return;
        }

        if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
            return;
        }

        if width == 0.0 && height == 0.0 {
            self.moveTo(x as f64, y as f64);
            return;
        }
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();

        self.path_builder_
            .get_mut()
            .AddRect(PointF::new(x, y), PointF::new(x + width, y + height));
    }

    /// roundRect with a radii list (canvas_path.cc:565-699). The
    /// UseCounter (kCanvasRenderingContext2DRoundRect) is not recorded.
    pub fn roundRect(
        &mut self,
        double_x: f64,
        double_y: f64,
        double_width: f64,
        double_height: f64,
        radii: &[CanvasRoundRectRadius],
    ) -> Result<(), CanvasPathException> {
        const kMaxRadii: usize = 4;
        let num_radii = radii.len();
        if !(1..=kMaxRadii).contains(&num_radii) {
            return Err(CanvasPathException::RangeError(format!(
                "{num_radii} radii provided. Between one and four radii are necessary."
            )));
        }

        let mut x = SaturatedCast(double_x);
        let mut y = SaturatedCast(double_y);
        let mut width = SaturatedCast(double_width);
        let mut height = SaturatedCast(double_height);
        if !self.IsTransformInvertible() {
            return Ok(());
        }

        if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
            return Ok(());
        }
        self.UpdatePathFromLineOrArcIfNecessaryForMutation();

        let mut r = [SizeF::default(); kMaxRadii];
        for (i, radius) in radii.iter().enumerate() {
            match *radius {
                CanvasRoundRectRadius::DOMPointInit { x: point_x, y: point_y } => {
                    let r_x = SaturatedCast(point_x);
                    let r_y = SaturatedCast(point_y);
                    if !r_x.is_finite() || !r_y.is_finite() {
                        return Ok(());
                    }
                    if r_x < 0.0 {
                        return Err(CanvasPathException::RangeError(StrFloatCat(
                            "X-radius value ",
                            r_x,
                            " is negative.",
                        )));
                    }
                    if r_y < 0.0 {
                        return Err(CanvasPathException::RangeError(StrFloatCat(
                            "Y-radius value ",
                            r_y,
                            " is negative.",
                        )));
                    }
                    r[i] = SizeF::new(r_x, r_y);
                }
                CanvasRoundRectRadius::UnrestrictedDouble(value) => {
                    let a = SaturatedCast(value);
                    if !a.is_finite() {
                        return Ok(());
                    }
                    if a < 0.0 {
                        return Err(CanvasPathException::RangeError(StrFloatCat(
                            "Radius value ",
                            a,
                            " is negative.",
                        )));
                    }
                    r[i] = SizeF::new(a, a);
                }
            }
        }

        if width == 0.0 || height == 0.0 {
            // AddRoundRect does not handle flat rects, correctly. But since
            // there are no rounded corners on a flat rect, we can just use
            // AddRect.
            self.path_builder_
                .get_mut()
                .AddRect(PointF::new(x, y), PointF::new(x + width, y + height));
            return Ok(());
        }

        // row-wise ordering: [0] top-left, [1] top-right, [2] bottom-left,
        // [3] bottom-right.
        let mut corner_radii = [SizeF::default(); 4];
        match num_radii {
            1 => corner_radii = [r[0]; 4],
            2 => {
                corner_radii[0] = r[0];
                corner_radii[3] = r[0];
                corner_radii[1] = r[1];
                corner_radii[2] = r[1];
            }
            3 => {
                corner_radii[0] = r[0];
                corner_radii[1] = r[1];
                corner_radii[2] = r[1];
                corner_radii[3] = r[2];
            }
            _ => {
                corner_radii[0] = r[0];
                corner_radii[1] = r[1];
                corner_radii[2] = r[3];
                corner_radii[3] = r[2];
            }
        }

        let mut clockwise = true;
        if width < 0.0 {
            // Horizontal flip
            clockwise = false;
            x += width;
            width = -width;
            corner_radii.swap(0, 1);
            corner_radii.swap(2, 3);
        }

        if height < 0.0 {
            // Vertical flip
            clockwise = !clockwise;
            y += height;
            height = -height;
            corner_radii.swap(0, 2);
            corner_radii.swap(1, 3);
        }

        let rect = RectF::new(PointF::new(x, y), SizeF::new(width, height));

        // FloatRoundedRect(rect, top_left, top_right, bottom_left,
        // bottom_right) in SkRRect corner order (upper-left, upper-right,
        // lower-right, lower-left).
        let path_builder = self.path_builder_.get_mut();
        path_builder.AddRoundedRect(
            rect,
            [corner_radii[0], corner_radii[1], corner_radii[3], corner_radii[2]],
            clockwise,
        );
        path_builder.MoveTo(PointF::new(x, y));
        Ok(())
    }

    /// roundRect with one radius (canvas_path.cc:701-712).
    pub fn roundRectSingle(
        &mut self,
        double_x: f64,
        double_y: f64,
        double_width: f64,
        double_height: f64,
        radius: CanvasRoundRectRadius,
    ) -> Result<(), CanvasPathException> {
        self.roundRect(double_x, double_y, double_width, double_height, &[radius])
    }
}

impl From<CanvasPathException> for crate::CanvasException {
    fn from(exception: CanvasPathException) -> Self {
        match exception {
            CanvasPathException::IndexSizeError(message) => {
                Self::IndexSizeError(message)
            }
            CanvasPathException::RangeError(message) => Self::RangeError(message),
        }
    }
}
