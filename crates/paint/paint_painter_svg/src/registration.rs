//! The SVG painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::painter_registry::{PainterRegistry, SVGPainters};

use crate::scoped_svg_paint_state::ScopedSVGPaintState;
use crate::svg_container_painter::SVGContainerPainter;
use crate::svg_image_painter::SVGImagePainter;
use crate::svg_model_object_painter::SVGModelObjectPainter;
use crate::svg_root_painter::SVGRootPainter;
use crate::svg_shape_painter::SVGShapePainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    registry.svg = Some(&SVGPainters {
        owns_paint_scope_for_kind: |node, kind| ScopedSVGPaintState::OwnsPaintScopeForKind(node, kind),
        should_paint_for_kind: |node, kind, info| ScopedSVGPaintState::ShouldPaintForKind(node, kind, info),
        needs_reference_filter_chunk_for_kind: |node, kind, info| {
            ScopedSVGPaintState::NeedsReferenceFilterChunkForKind(node, kind, info)
        },
        finish_effects_after_contents: |node, context| ScopedSVGPaintState::FinishEffectsAfterContents(node, context),
        container_is_container_kind: SVGContainerPainter::IsContainerKind,
        container_should_paint_subtree: |node| SVGContainerPainter::ShouldPaintSubtree(node),
        container_needs_reference_filter_chunk: |node| SVGContainerPainter::NeedsReferenceFilterChunk(node),
        container_paint_outline_after_effects: |node, context| SVGContainerPainter::PaintOutlineAfterEffects(node, context),
        model_object_paint_outline: |node, context| SVGModelObjectPainter::PaintOutline(node, context),
        root_should_paint_subtree: |node, info| SVGRootPainter::ShouldPaintSubtree(node, info),
        paint_shape: |node, info| SVGShapePainter::new(node, info.context).Paint(info),
        paint_image: |node, info| SVGImagePainter::new(node, info.context).Paint(info),
    });
}
