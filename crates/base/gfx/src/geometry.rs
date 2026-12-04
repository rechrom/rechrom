//! Typed geometry dependency boundary for translated cc mathematics. Transform
//! operations are supplied by the owning geometry engine; this module does not
//! introduce a second transform inversion or flattening algorithm.
// ui/gfx/geometry: one translation of each class (point, size, vector2d,
// rect, quad_f, line_f, transform) plus the cc helpers below.
pub mod line_f;
pub mod point;
pub mod point_conversions;
mod point_conversions_impl;
pub mod point_f;
mod point_f_impl;
mod point_impl;
pub mod quad_f;
pub mod quad_geometry;
pub mod rect;
pub mod size;
pub mod size_conversions;
mod size_conversions_impl;
pub mod size_f;
mod size_f_impl;
mod size_impl;
pub mod transform;
pub mod vector2d;
pub mod vector2d_f;
mod vector2d_f_impl;
mod vector2d_impl;

pub use line_f::LineF;
pub use point::Point;
pub use point::PointAtOffsetFromOrigin;
pub use point_f::PointAtOffsetFromOriginF;
pub use vector2d_f_impl::ScaleVector2d;
pub use point_f::PointF;
pub use point_f_impl::{ScalePoint, ScalePointUniform};
pub use point_impl::{
    ScaleToCeiledPoint, ScaleToCeiledPointUniform, ScaleToFlooredPoint, ScaleToFlooredPointUniform,
    ScaleToRoundedPoint, ScaleToRoundedPointUniform,
};
pub use quad_f::QuadF;
pub use rect::{
    OutsetsF, Rect, RectF, ScaleToEnclosedRect, ToEnclosingRect, ToRoundedVector2d, TransposeSize,
};
pub use size::Size;
pub use size_conversions::ToRoundedSize;
pub use size_f::SizeF;
pub use size_f_impl::{ScaleSize, ScaleSizeUniform};
pub use size_impl::{
    ScaleToCeiledSize, ScaleToCeiledSizeUniform, ScaleToFlooredSize, ScaleToFlooredSizeUniform,
    ScaleToRoundedSize, ScaleToRoundedSizeUniform,
};
pub use vector2d::Vector2d;
pub use vector2d_f::Vector2dF;
use std::collections::BTreeMap;
use std::ops::{Add, AddAssign, Sub};

pub fn cpp_min<T: Copy + PartialOrd>(first: T, second: T) -> T {
    if second < first {
        second
    } else {
        first
    }
}
pub fn cpp_max<T: Copy + PartialOrd>(first: T, second: T) -> T {
    if first < second {
        second
    } else {
        first
    }
}
pub fn cpp_clamp<T: Copy + PartialOrd>(value: T, low: T, high: T) -> T {
    if value < low {
        low
    } else if high < value {
        high
    } else {
        value
    }
}

pub fn RoundedVector2dF(value: Vector2dF) -> Vector2dF {
    Vector2dF::new(
        value.x().round() as i32 as f32,
        value.y().round() as i32 as f32,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point3F {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
impl Point3F {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub const fn x(self) -> f32 {
        self.x
    }
    pub const fn y(self) -> f32 {
        self.y
    }
    pub const fn z(self) -> f32 {
        self.z
    }
    pub fn set_x(&mut self, x: f32) {
        self.x = x;
    }
    pub fn set_y(&mut self, y: f32) {
        self.y = y;
    }
    pub fn set_z(&mut self, z: f32) {
        self.z = z;
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3dF {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
impl Vector3dF {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub const fn x(self) -> f32 {
        self.x
    }
    pub const fn y(self) -> f32 {
        self.y
    }
    pub const fn z(self) -> f32 {
        self.z
    }
    pub fn Length(&self) -> f32 {
        ((self.x as f64 * self.x as f64)
            + (self.y as f64 * self.y as f64)
            + (self.z as f64 * self.z as f64))
            .sqrt() as f32
    }
    pub fn Scale(&mut self, scale: f32) {
        self.x *= scale;
        self.y *= scale;
        self.z *= scale;
    }
    pub fn InvScale(&mut self, scale: f32) {
        self.x /= scale;
        self.y /= scale;
        self.z /= scale;
    }
}
impl Sub for Point3F {
    type Output = Vector3dF;
    fn sub(self, other: Self) -> Vector3dF {
        Vector3dF::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}
impl AddAssign for Vector3dF {
    fn add_assign(&mut self, other: Self) {
        self.x += other.x;
        self.y += other.y;
        self.z += other.z;
    }
}
pub fn CrossProduct(first: Vector3dF, second: Vector3dF) -> Vector3dF {
    Vector3dF::new(
        (first.y as f64 * second.z as f64 - first.z as f64 * second.y as f64) as f32,
        (first.z as f64 * second.x as f64 - first.x as f64 * second.z as f64) as f32,
        (first.x as f64 * second.y as f64 - first.y as f64 * second.x as f64) as f32,
    )
}
pub fn DotProduct3(first: Vector3dF, second: Vector3dF) -> f32 {
    first.x * second.x + first.y * second.y + first.z * second.z
}
pub fn DotProduct2(first: Vector2dF, second: Vector2dF) -> f64 {
    first.x() as f64 * second.x() as f64 + first.y() as f64 * second.y() as f64
}

// The cc-side helpers the ui/gfx translation above does not define yet.
// Source: ui/gfx/geometry/rect.h and rect_f.h; each reads the translated
// class through its accessors.
impl Rect {
    /// gfx::Rect(x, y, width, height).
    pub fn FromXYWH(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self::new(Point::new(x, y), Size::new(width, height))
    }
    /// Source: ui/gfx/geometry/rect.cc:99-104 (SetByBounds with saturation).
    pub fn FromBounds(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        let mut rect = Self::default();
        rect.SetByBounds(left, top, right, bottom);
        rect
    }
    pub fn bottom_right(self) -> Point {
        Point::new(self.right(), self.bottom())
    }
    pub fn ToString(self) -> String {
        format!("{},{} {}x{}", self.x(), self.y(), self.width(), self.height())
    }
    // Source dependency semantics: ui/gfx/geometry/rect.cc:247-280.
    pub fn Subtract(&mut self, rect: Self) {
        if !self.Intersects(rect) {
            return;
        }
        if rect.Contains(*self) {
            *self = Self::default();
            return;
        }
        let mut rx = self.x();
        let mut ry = self.y();
        let mut rr = self.right();
        let mut rb = self.bottom();
        if rect.y() <= self.y() && rect.bottom() >= self.bottom() {
            if rect.x() <= self.x() {
                rx = rect.right();
            } else if rect.right() >= self.right() {
                rr = rect.x();
            }
        } else if rect.x() <= self.x() && rect.right() >= self.right() {
            if rect.y() <= self.y() {
                ry = rect.bottom();
            } else if rect.bottom() >= self.bottom() {
                rb = rect.y();
            }
        }
        *self = Self::FromBounds(rx, ry, rr, rb);
    }
    // Source dependency: ui/gfx/geometry/rect.cc:305-312.
    pub fn ManhattanInternalDistance(self, rect: Self) -> i32 {
        let mut c = self;
        c.Union(rect);
        let x = (c.width() - self.width() - rect.width() + 1).max(0);
        let y = (c.height() - self.height() - rect.height() + 1).max(0);
        x + y
    }
}
impl Add<Vector2d> for Rect {
    type Output = Self;
    fn add(self, offset: Vector2d) -> Self {
        Self::FromXYWH(
            self.x().saturating_add(offset.x()),
            self.y().saturating_add(offset.y()),
            self.width(),
            self.height(),
        )
    }
}
impl RectF {
    /// gfx::RectF(const SizeF&).
    pub fn FromSize(size: SizeF) -> Self {
        Self::new(PointF::default(), size)
    }
    /// gfx::RectF(x, y, width, height).
    pub fn FromXYWH(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self::new(PointF::new(x, y), SizeF::new(width, height))
    }
    pub fn CenterPoint(self) -> PointF {
        PointF::new(self.x() + self.width() / 2.0, self.y() + self.height() / 2.0)
    }
    pub fn bottom_right(self) -> PointF {
        PointF::new(self.right(), self.bottom())
    }
    pub fn set_width(&mut self, width: f32) {
        *self = Self::FromXYWH(self.x(), self.y(), width, self.height());
    }
    pub fn set_height(&mut self, height: f32) {
        *self = Self::FromXYWH(self.x(), self.y(), self.width(), height);
    }
    /// gfx::RectF::Inset(const InsetsF&) with the four edges spelled out.
    pub fn InsetTLBR(&mut self, top: f32, left: f32, bottom: f32, right: f32) {
        *self = Self::FromXYWH(
            self.x() + left,
            self.y() + top,
            self.width() - (left + right),
            self.height() - (top + bottom),
        );
    }
    /// gfx::RectF::Outset(const OutsetsF&).
    pub fn Outset(&mut self, outsets: OutsetsF) {
        self.OutsetEdges(outsets);
    }
    pub fn ToString(self) -> String {
        format!("{},{} {}x{}", self.x(), self.y(), self.width(), self.height())
    }
}
impl Add<Vector2dF> for RectF {
    type Output = Self;
    fn add(self, offset: Vector2dF) -> Self {
        Self::FromXYWH(self.x() + offset.x(), self.y() + offset.y(), self.width(), self.height())
    }
}
pub fn BoundingRect(first: PointF, second: PointF) -> RectF {
    RectF::FromXYWH(
        cpp_min(first.x(), second.x()),
        cpp_min(first.y(), second.y()),
        (first.x() - second.x()).abs(),
        (first.y() - second.y()).abs(),
    )
}
fn clamp_floor(value: f32) -> i32 {
    value.floor() as i32
}
fn clamp_ceil(value: f32) -> i32 {
    value.ceil() as i32
}
pub fn ToFlooredVector2d(vector: Vector2dF) -> Vector2d {
    Vector2d::new(clamp_floor(vector.x()), clamp_floor(vector.y()))
}
fn rounded_ignoring_error(value: f32, ignore_error: f32) -> f32 {
    let rounded = value.round();
    if (rounded - value).abs() < ignore_error {
        rounded
    } else {
        value
    }
}
pub fn ToEnclosingRectIgnoringError(rect: RectF, ignore_error: f32) -> Rect {
    let x = clamp_floor(rounded_ignoring_error(rect.x(), ignore_error));
    let y = clamp_floor(rounded_ignoring_error(rect.y(), ignore_error));
    let right = if rect.width() != 0.0 {
        clamp_ceil(rounded_ignoring_error(rect.right(), ignore_error))
    } else {
        x
    };
    let bottom = if rect.height() != 0.0 {
        clamp_ceil(rounded_ignoring_error(rect.bottom(), ignore_error))
    } else {
        y
    };
    Rect::FromBounds(x, y, right, bottom)
}
pub fn ToEnclosedRect(rect: RectF) -> Rect {
    let x = clamp_ceil(rect.x());
    let y = clamp_ceil(rect.y());
    Rect::FromBounds(x, y, clamp_floor(rect.right()), clamp_floor(rect.bottom()))
}
impl QuadF {
    pub fn FromRect(rect: RectF) -> Self {
        Self::new(rect.origin(), rect.top_right(), rect.bottom_right(), rect.bottom_left())
    }
}
impl AddAssign<Vector2dF> for QuadF {
    fn add_assign(&mut self, offset: Vector2dF) {
        let (p1, p2, p3, p4) = (*self.p1(), *self.p2(), *self.p3(), *self.p4());
        *self = Self::new(p1 + offset, p2 + offset, p3 + offset, p4 + offset);
    }
}

pub trait Transform: Sized {
    fn FromColMajor(matrix: &[f64; 16]) -> Self;
    fn rc(&self, row: usize, column: usize) -> f64;
    fn TransformVector4(&self, vector: &mut [f32; 4]);
    fn IsIdentityOrIntegerTranslation(&self) -> bool;
    fn IsIdentityOrTranslation(&self) -> bool;
    fn IsScaleOrTranslation(&self) -> bool;
    fn IsScale2d(&self) -> bool;
    fn Preserves2dAxisAlignment(&self) -> bool;
    fn IsFlat(&self) -> bool;
    fn GetCheckedInverse(&self) -> Self;
    fn To2dTranslation(&self) -> Vector2dF;
    fn To2dScale(&self) -> Vector2dF;
}
pub trait Matrix44 {
    fn rc(&self, row: usize, column: usize) -> f32;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i32),
    Double(f64),
    String(String),
    Binary(Vec<u8>),
    List(Vec<Value>),
    Dictionary(BTreeMap<String, Value>),
}
pub trait TracedValue {
    fn BeginDictionary(&mut self, name: &str);
    fn EndDictionary(&mut self);
    fn BeginArray(&mut self, name: &str);
    fn EndArray(&mut self);
    fn SetDouble(&mut self, name: &str, value: f64);
    fn SetInteger(&mut self, name: &str, value: i32);
    fn AppendDouble(&mut self, value: f64);
    fn AppendInteger(&mut self, value: i32);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoxF {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RRectF {
    pub rect: RectF,
    pub corner_radii: [Vector2dF; 4],
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStep {
    pub fraction: f32,
    pub alpha: u8,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinearGradient {
    pub angle: i16,
    pub steps: Vec<GradientStep>,
}

/// Typed live gfx::AxisTransform2d value operations. The geometry owner supplies
/// the actual scale/translation representation and its native mapping behavior.
/// Source dependency: ui/gfx/geometry/axis_transform2d.h.
pub trait AxisTransform2d: Clone + Default + PartialEq {
    // Native ui/gfx/geometry/axis_transform2d.h factory; actual value owner.
    fn FromScaleAndTranslation(scale: Vector2dF, translation: Vector2dF) -> Self;
    fn scale(&self) -> &Vector2dF;
    fn translation(&self) -> &Vector2dF;
    fn MapRect(&self, rect: RectF) -> RectF;
    fn InverseMapRect(&self, rect: RectF) -> RectF;
    fn PreScale(&mut self, scale: Vector2dF);
}

// Source dependency: ui/gfx/geometry/rect.h:308-324.
// Preserve edge scaling/rounding and the scale==1 integer-precision fast path.
pub fn ScaleToEnclosingRect(rect: Rect, scale: f32) -> Rect {
    if scale == 1.0 {
        return rect;
    }
    let x = clamp_floor(rect.x() as f32 * scale);
    let y = clamp_floor(rect.y() as f32 * scale);
    let right = if rect.width() == 0 { x } else { clamp_ceil(rect.right() as f32 * scale) };
    let bottom = if rect.height() == 0 { y } else { clamp_ceil(rect.bottom() as f32 * scale) };
    Rect::FromBounds(x, y, right, bottom)
}

// Source: ui/gfx/geometry/rect.h:350-363. ClampRound uses std::round then
// saturated_cast (base/numerics/safe_conversions.h:381-383).
pub fn ScaleToRoundedRect(rect: Rect, scale: f32) -> Rect {
    if scale == 1.0 {
        return rect;
    }
    let x = (rect.x() as f32 * scale).round() as i32;
    let y = (rect.y() as f32 * scale).round() as i32;
    let right = if rect.width() == 0 { x } else { (rect.right() as f32 * scale).round() as i32 };
    let bottom = if rect.height() == 0 { y } else { (rect.bottom() as f32 * scale).round() as i32 };
    Rect::FromBounds(x, y, right, bottom)
}

// External gfx primitive: ui/gfx/geometry/rect.cc:386-417.
pub fn MaximumCoveredRect(a: Rect, b: Rect) -> Rect {
    let area = |rect: Rect| rect.width() as u64 * rect.height() as u64;
    let mut maximum = a;
    let mut maximum_area = area(a);
    if area(b) > maximum_area {
        maximum = b;
        maximum_area = area(b);
    }
    let x = a.x().max(b.x());
    let y = a.y().max(b.y());
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    let intersection =
        if x <= right && y <= bottom { Rect::FromBounds(x, y, right, bottom) } else { Rect::default() };
    if intersection.width() != 0 || intersection.height() != 0 {
        let vertical = Rect::FromBounds(
            intersection.x(),
            a.y().min(b.y()),
            intersection.right(),
            a.bottom().max(b.bottom()),
        );
        if area(vertical) > maximum_area {
            maximum = vertical;
            maximum_area = area(vertical);
        }
        let horizontal = Rect::FromBounds(
            a.x().min(b.x()),
            intersection.y(),
            a.right().max(b.right()),
            intersection.bottom(),
        );
        if area(horizontal) > maximum_area {
            maximum = horizontal;
            maximum_area = area(horizontal);
        }
    }
    let _ = maximum_area;
    maximum
}

/// gfx::RectF inclusive intersection, preserving touching-edge intersections.
pub fn InclusiveIntersectRectF(rect: &mut RectF, other: RectF) -> bool {
    let left = cpp_max(rect.x(), other.x());
    let top = cpp_max(rect.y(), other.y());
    let right = cpp_min(rect.right(), other.right());
    let bottom = cpp_min(rect.bottom(), other.bottom());
    if left > right || top > bottom {
        *rect = RectF::default();
        return false;
    }
    *rect = RectF::FromXYWH(left, top, right - left, bottom - top);
    true
}
