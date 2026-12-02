#![allow(non_snake_case)]

//! ObjectPainter helpers every painter family and the paint walk call
//! directly (core/paint/object_painter.cc).

#[allow(unused_imports)]
use layout::fragment::ResidentBoxGeometry as _;
use layout::paint::FragmentPaintData;
use paint_artifact::PaintHitTestOpaqueness;

/// The exported subset of ObjectPainter::GetHitTestOpaqueness() used by both
/// scroll-container metadata and source scrollbar recording.
pub fn GetHitTestOpaqueness(fragment: &FragmentPaintData) -> PaintHitTestOpaqueness {
    let style = &fragment.paint.style;
    if !fragment.paint.VisibleToHitTesting() || !style.visible() || style.pointer_events_none() {
        return PaintHitTestOpaqueness::Transparent;
    }
    // ObjectPainter::GetHitTestOpaqueness reads StyleRef().HasBorderRadius()
    // (core/paint/object_painter.cc); a live source answers that directly
    // instead of projecting all four corner radii. Detached projections keep
    // their exported radius values.
    let has_border_radius = match style.Source() {
        Some(computed) => computed.HasBorderRadius(),
        None => style.border_radius > 0.0 || style.border_radii().is_some(),
    };
    if has_border_radius || fragment.paint.IsSVGChild() {
        PaintHitTestOpaqueness::Mixed
    } else {
        PaintHitTestOpaqueness::Opaque
    }
}
