//! The Skia values cc/paint records carry: the SkRegion of cc::Region (owned
//! by cc_base), SkPath and SkRRect. Thin bindings to public canonical Skia
//! value algorithms; no region boolean operations, scan conversion or path
//! algorithms live here. layerize::commit re-exports this module.
use compositor_tree::geometry::{RRectF, RectF, Vector2dF};
use skia::src::core::{
    SkPoint::SkPoint as TranslatedPoint, SkRRect::SkRRect as TranslatedRRect,
    SkRect::SkRect as TranslatedRect,
};

pub use compositor_tree::region_backend::{RegionRectIterator, SkRegion};
pub use paint_artifact::cc::paint::filter_operations::FilterOperations;
pub use skia::src::core::SkPath::SkPath;
pub use skia::src::core::SkPath::SkPath as BoundaryPath;

pub type SkRoundedRect = TranslatedRRect;
fn translated_rrect(value: &RRectF) -> TranslatedRRect {
    let rect = TranslatedRect::MakeLTRB(
        value.rect.x(),
        value.rect.y(),
        value.rect.right(),
        value.rect.bottom(),
    );
    let radii = value.corner_radii.map(|r| TranslatedPoint {
        fX: r.x(),
        fY: r.y(),
    });
    TranslatedRRect::MakeRectRadii(&rect, &radii)
}
pub fn MakeSkRoundedRect(value: &RRectF) -> SkRoundedRect {
    translated_rrect(value)
}
pub fn OffsetSkRoundedRect(value: &mut SkRoundedRect, offset: Vector2dF) {
    value.offset(offset.x(), offset.y());
}
pub fn SkRoundedRectValue(value: &SkRoundedRect) -> RRectF {
    let bounds = value.getBounds();
    RRectF {
        rect: RectF::FromXYWH(
            bounds.fLeft,
            bounds.fTop,
            bounds.fRight - bounds.fLeft,
            bounds.fBottom - bounds.fTop,
        ),
        corner_radii: std::array::from_fn(|index| {
            let radius = value.all_radii()[index];
            Vector2dF::new(radius.fX, radius.fY)
        }),
    }
}
