//! Source BorderShapePainter::OuterPath/RelevantSideForBorderShape.
//! Source: core/paint/border_shape_painter.cc:42-102;
//! core/paint/border_shape_utils.cc:54-80.
use crate::basic_shape_path::InvalidBasicShape;
use gfx::RectF;
use layout_style::style::{
    basic_shapes::{BasicShape, BasicShapePolygon, ShapeType},
    computed_style::ComputedStyle,
};
use style_values::EBorderStyle;
pub trait BorderShapePathSink {
    type Path;
    fn BasicShape(
        &self,
        shape: &dyn BasicShape,
        reference: RectF,
        zoom: f32,
    ) -> Result<Self::Path, InvalidBasicShape>;
    fn SegmentMasks(&self, path: &Self::Path) -> u32;
    fn StrokeUnion(
        &self,
        path: Self::Path,
        thickness: f32,
        miter_limit: f32,
        round_join: bool,
    ) -> Self::Path;
}
pub fn OuterPath<S: BorderShapePathSink>(
    style: &ComputedStyle,
    reference: RectF,
    sink: &S,
) -> Result<S::Path, InvalidBasicShape> {
    let shape =
        unsafe { style.BorderShape().Get().as_ref() }.expect("source requires border-shape");
    let path = sink.BasicShape(shape.OuterShape(), reference, style.EffectiveZoom())?;
    if shape.HasSeparateInnerShape() {
        return Ok(path);
    }
    let (_, thickness) = RelevantSideForBorderShape(style);
    if thickness == 0. {
        return Ok(path);
    }
    let (miter, round) = StrokeParameters(shape.OuterShape(), sink.SegmentMasks(&path));
    Ok(sink.StrokeUnion(path, thickness, miter, round))
}

/// border_shape_utils.cc:54-80. Keep paint color and stroke geometry on
/// the same physical edge, including vertical and right-to-left writing.
pub fn RelevantSideForBorderShape(style: &ComputedStyle) -> (usize, f32) {
    let edges = foundation::PhysicalToLogical::new(style.GetWritingDirection(), 0, 1, 2, 3);
    let widths = style.PhysicalBorderWidthToLogical();
    let styles = style.PhysicalBorderStyleToLogical();
    let sides = [
        (styles.BlockStart(), edges.BlockStart(), widths.BlockStart()),
        (
            styles.InlineStart(),
            edges.InlineStart(),
            widths.InlineStart(),
        ),
        (styles.BlockEnd(), edges.BlockEnd(), widths.BlockEnd()),
        (styles.InlineEnd(), edges.InlineEnd(), widths.InlineEnd()),
    ];
    let &(_, edge, width) = sides
        .iter()
        .find(|side| side.0 != EBorderStyle::kNone)
        .unwrap_or(&sides[0]);
    (edge, width as f32)
}

/// border_shape_painter.cc:48-75, GetStrokeData.
pub fn StrokeParameters(outer: &dyn BasicShape, masks: u32) -> (f32, bool) {
    let miter = if masks & !1 == 0 { 1e10 } else { 4. };
    let round = outer.GetType() == ShapeType::kBasicShapePolygonType
        && unsafe { &*(outer as *const dyn BasicShape as *const BasicShapePolygon) }
            .HasRoundingRadius();
    (miter, round)
}
