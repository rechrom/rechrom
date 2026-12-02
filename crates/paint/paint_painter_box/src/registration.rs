//! The box painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::box_fragment_painter::BoxFragmentPainter;
use crate::scrollable_area_painter::ScrollableAreaPainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    // BoxFragmentPainter (core/paint/box_fragment_painter.cc).
    registry.paint_box_fragment = |node, info| BoxFragmentPainter::PaintFragment(node, info);
    registry.paint_box_fragment_admitted =
        |node, info| BoxFragmentPainter::PaintFragmentAdmitted(node, info);
    registry.should_paint_box_fragment =
        |node, info| BoxFragmentPainter::ShouldPaintFragment(node, info);
    registry.paint_box_fragment_before_children =
        |node, info| BoxFragmentPainter::PaintFragmentBeforeChildren(node, info);
    registry.paint_box_fragment_after_children =
        |node, info| BoxFragmentPainter::PaintFragmentAfterChildren(node, info);
    registry.suppresses_fragment_item_children =
        |node| BoxFragmentPainter::SuppressesFragmentItemChildren(node);
    registry.child_intersects_cull_rect =
        |node, info| BoxFragmentPainter::ChildIntersectsCullRect(node, info);
    registry.paint_svg_outline =
        |node, context| BoxFragmentPainter::PaintSVGOutline(node, context);
    // ScrollableAreaPainter (core/paint/scrollable_area_painter.cc).
    registry.paint_overflow_controls = |node, info| {
        ScrollableAreaPainter::new(node, info.context).PaintOverflowControls(info)
    };
    // BoxFragmentPainter / BoxPainterBase decoration steps the inline and
    // forms families call back into (box_fragment_painter.cc,
    // box_painter_base.cc, box_painter.cc).
    registry.paint_box_css_decoration = |node, info, decoration_data| {
        BoxFragmentPainter::new(node, info.context).PaintCssBoxDecoration(info, decoration_data)
    };
    registry.record_region_capture_and_tracked_element_data = |node, context| {
        BoxFragmentPainter::new(node, context).RecordRegionCaptureAndTrackedElementData()
    };
    registry.paint_box_shadows = |node, context, phase, inset| {
        BoxFragmentPainter::new(node, context).PaintBoxShadows(phase, inset)
    };
    registry.paint_box_background = |node, info, bleed_avoidance| {
        BoxFragmentPainter::new(node, info.context).PaintBackground(info, bleed_avoidance)
    };
    registry.paint_box_border = |node, context, phase, bleed_avoidance| {
        BoxFragmentPainter::new(node, context).PaintBorder(phase, bleed_avoidance)
    };
    registry.paint_box_mask_images = |node, context, item_type, reference_rect| {
        BoxFragmentPainter::new(node, context).PaintMaskImages(item_type, reference_rect)
    };
}
