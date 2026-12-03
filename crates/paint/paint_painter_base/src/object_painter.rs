#![allow(non_snake_case)]

//! ObjectPainter helpers every painter family and the paint walk call
//! directly (core/paint/object_painter.cc).

#[allow(unused_imports)]
use layout::result::FragmentPaintData;
use paint_artifact::PaintHitTestOpaqueness;

/// The exported subset of ObjectPainter::GetHitTestOpaqueness() used by both
/// scroll-container metadata and source scrollbar recording.
///
/// Reads the fragment's live `ComputedStyle` (`FragmentPaintData::Style()`;
/// the LayoutObject's `StyleRef()` in core/paint/object_painter.cc). A
/// detached fixture without a live style keeps its exported projection.
pub fn GetHitTestOpaqueness(fragment: &FragmentPaintData) -> PaintHitTestOpaqueness {
    if !fragment.paint.VisibleToHitTesting() {
        return PaintHitTestOpaqueness::Transparent;
    }
    let has_border_radius = match fragment.Style() {
        Some(style) => {
            if style.Visibility() != foundation::EVisibility::kVisible
                || style.PointerEvents() == foundation::EPointerEvents::kNone
            {
                return PaintHitTestOpaqueness::Transparent;
            }
            style.HasBorderRadius()
        }
        None => {
            let style = &fragment.paint.style;
            if !style.visible() || style.pointer_events_none() {
                return PaintHitTestOpaqueness::Transparent;
            }
            style.border_radius > 0.0 || style.border_radii().is_some()
        }
    };
    if has_border_radius || fragment.paint.IsSVGChild() {
        PaintHitTestOpaqueness::Mixed
    } else {
        PaintHitTestOpaqueness::Opaque
    }
}
