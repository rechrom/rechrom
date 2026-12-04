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
/// detached fixture without a live style has no border radius.
pub fn GetHitTestOpaqueness(fragment: &FragmentPaintData) -> PaintHitTestOpaqueness {
    if !fragment.paint.VisibleToHitTesting() {
        return PaintHitTestOpaqueness::Transparent;
    }
    let has_border_radius = match fragment.Style() {
        Some(style) => {
            if style.Visibility() != style_values::EVisibility::kVisible
                || style.PointerEvents() == style_values::EPointerEvents::kNone
            {
                return PaintHitTestOpaqueness::Transparent;
            }
            style.HasBorderRadius()
        }
        None => false,
    };
    if has_border_radius || fragment.paint.IsSVGChild() {
        PaintHitTestOpaqueness::Mixed
    } else {
        PaintHitTestOpaqueness::Opaque
    }
}
