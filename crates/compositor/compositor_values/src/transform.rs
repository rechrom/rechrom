//! Concrete external gfx value mapping (ui/gfx/geometry/transform.h).
//! Foundation owns matrix arithmetic; Skia owns the SkRRect operations. No trees are stored here. the commit vocabulary names this
//! type in both halves, so it lives in the shared root with the impls of the
//! shared gfx, property-tree and geometry-mapper facets. The impl packages
//! implement their own facets (occlusion, damage, scrollbar) for it;
//! `layerize_commit::transform` re-exports it.
use compositor_tree::geometry::{self, PointF, RRectF, RectF, Vector2dF};
use skia::src::core::{SkMatrix::SkMatrix, SkPoint::SkPoint, SkRRect::SkRRect, SkRect::SkRect};
// Source: ui/gfx/geometry/mask_filter_info.cc:15-47 delegates the rounded
// rect to SkRRect: exactly SkRRect(source).transform(SkMatrix::MakeAll(matrix),
// &output).
fn TransformRoundedRect(matrix: [f32; 9], source: &RRectF, output: &mut RRectF) -> bool {
    let matrix = SkMatrix::MakeAll(
        matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5], matrix[6], matrix[7],
        matrix[8],
    );
    let Some(result) = sk_rrect(source).transform(&matrix) else {
        return false;
    };
    let rect = result.getBounds();
    *output = RRectF {
        rect: RectF::FromXYWH(rect.fLeft, rect.fTop, rect.fRight - rect.fLeft, rect.fBottom - rect.fTop),
        corner_radii: std::array::from_fn(|i| {
            let radius = result.all_radii()[i];
            Vector2dF::new(radius.fX, radius.fY)
        }),
    };
    true
}
// Exactly SkRRect(value).isValid().
fn IsRoundedRectValid(value: &RRectF) -> bool {
    sk_rrect(value).isValid()
}
fn sk_rrect(value: &RRectF) -> SkRRect {
    let rect = SkRect::MakeLTRB(value.rect.x(), value.rect.y(), value.rect.right(), value.rect.bottom());
    let radii = value.corner_radii.map(|r| SkPoint { fX: r.x(), fY: r.y() });
    SkRRect::MakeRectRadii(&rect, &radii)
}
pub struct Transform {
    source: gfx::Transform,
}
impl Clone for Transform {
    fn clone(&self) -> Self {
        Self {
            source: self.source.clone(),
        }
    }
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            source: Default::default(),
        }
    }
}
impl PartialEq for Transform {
    fn eq(&self, rhs: &Self) -> bool {
        self.source == rhs.source
    }
}
impl std::fmt::Debug for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.source.fmt(f)
    }
}
impl Transform {
    pub fn FromColMajor(matrix: &[f64; 16]) -> Self {
        Self {
            source: gfx::Transform::ColMajor(matrix),
        }
    }
    pub fn FromSource(source: gfx::Transform) -> Self {
        Self {
            source,
        }
    }
    pub fn as_source(&self) -> &gfx::Transform {
        &self.source
    }
    pub fn transform_mut(&mut self) -> &mut gfx::Transform {
        &mut self.source
    }
    // Source: ui/gfx/geometry/transform.h ToString (debug form).
    pub fn ToString(&self) -> String {
        format!("{:?}", self.as_source())
    }
    pub fn GetInverse(&self, result: &mut Self) -> bool {
        self.source.GetInverse(&mut result.source)
    }
    // Source: ui/gfx/geometry/transform.h NonDegeneratePreserves2dAxisAlignment
    // (read by cc occlusion and the viz OcclusionCuller).
    pub fn NonDegeneratePreserves2dAxisAlignment(&self) -> bool {
        self.source.NonDegeneratePreserves2dAxisAlignment()
    }
    pub fn MapPoint(&self, point: PointF) -> PointF {
        let p = self
            .source
            .MapPoint(gfx::PointF::new(point.x(), point.y()));
        PointF::new(p.x(), p.y())
    }
    pub fn MapRect(&self, rect: RectF) -> RectF {
        let r = self.source.MapRect(gfx::RectF::new(
            gfx::PointF::new(rect.x(), rect.y()),
            gfx::SizeF::new(rect.width(), rect.height()),
        ));
        RectF::FromXYWH(r.x(), r.y(), r.width(), r.height())
    }
    pub fn FlattenedSkMatrix(&self) -> [f32; 9] {
        // Source: ui/gfx/geometry/skia_conversions.cc:122-128
        let m = &self.source;
        [
            m.rc(0, 0) as f32,
            m.rc(0, 1) as f32,
            m.rc(0, 3) as f32,
            m.rc(1, 0) as f32,
            m.rc(1, 1) as f32,
            m.rc(1, 3) as f32,
            m.rc(3, 0) as f32,
            m.rc(3, 1) as f32,
            m.rc(3, 3) as f32,
        ]
    }
    // Source: ui/gfx/geometry/transform.h IsIdentity.
    pub fn IsIdentity(&self) -> bool {
        self.source.IsIdentity()
    }
    // Source: ui/gfx/geometry/transform.h InverseOrIdentity.
    pub fn InverseOrIdentity(&self) -> Self {
        Self::FromSource(self.source.InverseOrIdentity())
    }
    // Source: ui/gfx/geometry/transform.h MapRect(const Rect&) (enclosing).
    pub fn MapRectInt(&self, rect: geometry::Rect) -> geometry::Rect {
        geometry::ToEnclosingRect(self.MapRect(RectF::from(rect)))
    }
    // Source: ui/gfx/geometry/transform.h MapPoint(const Point3F&).
    pub fn MapPoint3D(&self, point: geometry::Point3F) -> geometry::Point3F {
        let p = self.source.MapPoint3d([point.x, point.y, point.z]);
        geometry::Point3F {
            x: p[0],
            y: p[1],
            z: p[2],
        }
    }
    // Source: ui/gfx/geometry/mask_filter_info.cc:15-47 (ApplyTransform).
    pub fn ApplyMaskFilterInfo(&self, info: &mut compositor_tree::property_types::MaskFilterInfo) {
        if info.rounded_corner_bounds.rect.IsEmpty() {
            return;
        }
        let mut rounded = self.FlattenedSkMatrix();
        for index in [0, 1, 3, 4] {
            if rounded[index].abs() < f32::EPSILON {
                rounded[index] = 0.;
            }
        }
        let mut new_rect = RRectF::default();
        if !TransformRoundedRect(rounded, &info.rounded_corner_bounds, &mut new_rect)
            || !IsRoundedRectValid(&new_rect)
        {
            info.rounded_corner_bounds = RRectF::default();
            return;
        }
        info.rounded_corner_bounds = new_rect;
        if let Some(gradient) = info.gradient_mask.as_mut().filter(|g| !g.steps.is_empty()) {
            // Source: ui/gfx/geometry/linear_gradient.cc:52-64
            if self.as_source().IsIdentityOrTranslation() {
                return;
            }
            let radian = (gradient.angle as f32).to_radians();
            let y = -radian.sin();
            let x = radian.cos();
            let origin = self.MapPoint(PointF::default());
            let end = self.MapPoint(PointF::new(x, y));
            let new_angle = (end.y() - origin.y())
                .atan2(end.x() - origin.x())
                .to_degrees();
            gradient.angle = -(new_angle.round() as i16);
        }
    }
}
impl geometry::Transform for Transform {
    fn FromColMajor(matrix: &[f64; 16]) -> Self {
        Self::FromColMajor(matrix)
    }
    fn rc(&self, row: usize, column: usize) -> f64 {
        self.source.rc(row, column)
    }
    fn TransformVector4(&self, vector: &mut [f32; 4]) {
        self.source.TransformVector4(vector);
    }
    fn IsIdentityOrIntegerTranslation(&self) -> bool {
        self.source.IsIdentityOrIntegerTranslation()
    }
    fn IsIdentityOrTranslation(&self) -> bool {
        self.source.IsIdentityOrTranslation()
    }
    fn IsScaleOrTranslation(&self) -> bool {
        self.source.IsScaleOrTranslation()
    }
    fn IsScale2d(&self) -> bool {
        self.source.IsScale2d()
    }
    fn Preserves2dAxisAlignment(&self) -> bool {
        self.source.Preserves2dAxisAlignment()
    }
    fn IsFlat(&self) -> bool {
        self.source.IsFlat()
    }
    fn GetCheckedInverse(&self) -> Self {
        Self {
            source: self.source.GetCheckedInverse(),
        }
    }
    fn To2dTranslation(&self) -> Vector2dF {
        let v = self.source.To2dTranslation();
        Vector2dF::new(v.x(), v.y())
    }
    fn To2dScale(&self) -> Vector2dF {
        let v = self.source.To2dScale();
        Vector2dF::new(v.x(), v.y())
    }
}
impl compositor_tree::property_types::PropertyTransform
    for Transform
{
    fn IsInvertible(&self) -> bool {
        self.source.IsInvertible()
    }
}
impl compositor_tree::transform::PropertyTreeTransform
    for Transform
{
    fn PostConcat(&mut self, other: &Self) {
        self.source.PostConcat(&other.source);
    }
    fn PreConcat(&mut self, other: &Self) {
        self.source.PreConcat(&other.source);
    }
    fn MultiplyAssign(&mut self, other: &Self) {
        self.source.PreConcat(&other.source);
    }
    fn Flatten(&mut self) {
        self.source.Flatten();
    }
    fn GetInverse(&self, result: &mut Self) -> bool {
        self.GetInverse(result)
    }
    fn Translate(&mut self, x: f32, y: f32) {
        self.source.Translate(x, y);
    }
    fn Translate3d(&mut self, x: f32, y: f32, z: f32) {
        self.source.Translate3d(x, y, z);
    }
    fn Scale(&mut self, x: f32, y: f32) {
        self.source.Scale(x, y);
    }
    fn PostTranslate(&mut self, offset: Vector2dF) {
        self.source.PostTranslate(offset.x(), offset.y());
    }
    fn MapPoint(&self, point: PointF) -> PointF {
        self.MapPoint(point)
    }
    fn Round2dTranslationComponents(&mut self) {
        self.source.Round2dTranslationComponents();
    }
    fn IsApproximatelyIdentityOrTranslation(&self, tolerance: f32) -> bool {
        self.source
            .IsApproximatelyIdentityOrTranslation(tolerance as f64)
    }
    fn IsApproximatelyIdentityOrIntegerTranslation(&self, tolerance: f32) -> bool {
        self.source
            .IsApproximatelyIdentityOrIntegerTranslation(tolerance as f64)
    }
    fn RoundToIdentityOrIntegerTranslation(&mut self) {
        self.source.RoundToIdentityOrIntegerTranslation();
    }
    fn IsBackFaceVisible(&self) -> bool {
        self.source.IsBackFaceVisible()
    }
    fn ComputeTransform2dScaleComponents(&self, fallback: f32) -> Vector2dF {
        let v = self.source.ComputeTransform2dScaleComponents(fallback);
        Vector2dF::new(v.x(), v.y())
    }
    fn IsPositiveScaleOrTranslation(&self) -> bool {
        self.source.IsPositiveScaleOrTranslation()
    }
    fn MapRect(&self, rect: RectF) -> RectF {
        self.MapRect(rect)
    }
    fn HasPerspective(&self) -> bool {
        self.source.HasPerspective()
    }
    fn PostScale(&mut self, x: f32, y: f32) {
        self.source.PostScale(x, y);
    }
}
impl paint_artifact::geometry_mapper_source::matrix::GeometryMapperMatrix for Transform
{
    fn ToGeometryMapperMatrix(
        &self,
    ) -> paint_artifact::geometry_mapper_source::matrix::SharedGeometryTransform {
        paint_artifact::geometry_mapper_source::matrix::SharedGeometryTransform::FromSource(
            self.source.clone(),
        )
    }
    fn FromGeometryMapperMatrix(
        value: paint_artifact::geometry_mapper_source::matrix::SharedGeometryTransform,
    ) -> Self {
        Self {
            source: value.into_source(),
        }
    }
}
