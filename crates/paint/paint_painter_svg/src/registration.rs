//! The SVG painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::scoped_svg_paint_state::ScopedSVGPaintState;
use crate::svg_container_painter::SVGContainerPainter;
use crate::svg_image_painter::SVGImagePainter;
use crate::svg_model_object_painter::SVGModelObjectPainter;
use crate::svg_root_painter::SVGRootPainter;
use crate::svg_shape_painter::SVGShapePainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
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
    registry.paint_svg_image = |node, info| SVGImagePainter::new(node, info.context).Paint(info);
}
