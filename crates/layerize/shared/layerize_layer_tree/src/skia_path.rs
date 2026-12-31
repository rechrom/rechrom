//! The SkPath value cc::Layer builds from a gfx::RRectF. Moved from
//! compositor/src/runtime/skia.rs.
use crate::geometry::RRectF;
use skia::src::core::SkPath::SkPath;

/// `SkPath::RRect(SkRRect(bounds))`: the backdrop-filter bounds path of
/// Layer::SetBackdropFilterBounds (cc/layers/layer.cc:704-706).
pub fn SkPathFromRRect(value: &RRectF) -> SkPath {
    use skia::{
        include::core::SkPathTypes::SkPathDirection,
        src::core::{SkPoint::SkPoint, SkRRect::SkRRect, SkRect::SkRect},
    };
    let rect = SkRect::MakeLTRB(
        value.rect.x(),
        value.rect.y(),
        value.rect.right(),
        value.rect.bottom(),
    );
    let radii = value.corner_radii.map(|r| SkPoint {
        fX: r.x(),
        fY: r.y(),
    });
    SkPath::RRectDefault(&SkRRect::MakeRectRadii(&rect, &radii), SkPathDirection::kCW)
}
