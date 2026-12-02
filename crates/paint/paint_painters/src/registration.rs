//! The painters' PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::box_fragment_painter::BoxFragmentPainter;
use crate::fieldset_painter::FieldsetPainter;
use crate::frame_set_painter::FrameSetPainter;
use crate::html_canvas_painter::HTMLCanvasPainter;
use crate::inline_box_fragment_painter::{InlineBoxFragmentPainter, LineBoxFragmentPainter};
use crate::mathml_painter::MathMLPainter;
use crate::text_decoration_painter::PaintTextDecorationLines;
use crate::scoped_svg_paint_state::ScopedSVGPaintState;
use crate::scrollable_area_painter::ScrollableAreaPainter;
use crate::svg_container_painter::SVGContainerPainter;
use crate::svg_model_object_painter::SVGModelObjectPainter;
use crate::svg_root_painter::SVGRootPainter;
use crate::svg_shape_painter::SVGShapePainter;
use crate::table_painters::TablePainter;
use crate::theme_painter::ThemePainter;
use crate::video_painter::VideoPainter;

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

    // Inline painters (core/paint/inline_box_fragment_painter.cc,
    // text_decoration_painter.cc) BoxFragmentPainter dispatches to.
    registry.paint_inline_box_fragment =
        |node, info| InlineBoxFragmentPainter::new(node, info.context).Paint(info);
    registry.paint_line_box_fragment =
        |node, info| LineBoxFragmentPainter::new(node, info.context).Paint(info);
    registry.paint_text_decoration_lines = PaintTextDecorationLines;

    // SVG painters (core/paint/svg_*_painter.cc, scoped_svg_paint_state.cc).
    registry.svg_owns_paint_scope_for_kind =
        |node, kind| ScopedSVGPaintState::OwnsPaintScopeForKind(node, kind);
    registry.svg_should_paint_for_kind =
        |node, kind, info| ScopedSVGPaintState::ShouldPaintForKind(node, kind, info);
    registry.svg_needs_reference_filter_chunk_for_kind = |node, kind, info| {
        ScopedSVGPaintState::NeedsReferenceFilterChunkForKind(node, kind, info)
    };
    registry.svg_finish_effects_after_contents =
        |node, context| ScopedSVGPaintState::FinishEffectsAfterContents(node, context);
    registry.svg_container_is_container_kind = SVGContainerPainter::IsContainerKind;
    registry.svg_container_should_paint_subtree =
        |node| SVGContainerPainter::ShouldPaintSubtree(node);
    registry.svg_container_needs_reference_filter_chunk =
        |node| SVGContainerPainter::NeedsReferenceFilterChunk(node);
    registry.svg_container_paint_outline_after_effects =
        |node, context| SVGContainerPainter::PaintOutlineAfterEffects(node, context);
    registry.svg_model_object_paint_outline =
        |node, context| SVGModelObjectPainter::PaintOutline(node, context);
    registry.svg_root_should_paint_subtree =
        |node, info| SVGRootPainter::ShouldPaintSubtree(node, info);
    registry.paint_svg_shape = |node, info| SVGShapePainter::new(node, info.context).Paint(info);

    // Forms, table, replaced and MathML painters BoxFragmentPainter
    // dispatches to.
    registry.paint_theme = |node, info| ThemePainter::new(node, info.context).Paint(info);
    registry.paint_table_column_backgrounds =
        |node, info| TablePainter::new(node, info.context).PaintColumnBackgrounds(info);
    registry.paint_table_collapsed_borders =
        |node, info| TablePainter::new(node, info.context).PaintCollapsedBorders(info);
    registry.table_decoration_rect = |node| TablePainter::DecorationRect(node);
    registry.fieldset_decoration_rect = |node| FieldsetPainter::DecorationRect(node);
    registry.paint_fieldset_box_decoration_background = |node, info, decoration_data| {
        FieldsetPainter::new(node, info.context).PaintBoxDecorationBackground(info, decoration_data)
    };
    registry.paint_fieldset_mask =
        |node, context, item_type| FieldsetPainter::new(node, context).PaintMask(item_type);
    registry.paint_mathml = |node, info| MathMLPainter::new(node, info.context).Paint(info);
    registry.paint_canvas_replaced =
        |node, info| HTMLCanvasPainter::new(node, info.context).PaintReplaced(info);
    registry.paint_video_replaced =
        |node, info| VideoPainter::new(node, info.context).PaintReplaced(info);
    registry.paint_frame_set_borders =
        |node, info| FrameSetPainter::new(node, info.context).PaintBorders(info);
}
