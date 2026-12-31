//! Default implementation of the SVG painter family.
#![allow(non_snake_case)]

use crate::scoped_svg_paint_state::ScopedSVGPaintState;
use crate::svg_container_painter::SVGContainerPainter;
use crate::svg_image_painter::SVGImagePainter;
use crate::svg_model_object_painter::SVGModelObjectPainter;
use crate::svg_root_painter::SVGRootPainter;
use crate::svg_shape_painter::SVGShapePainter;
use paint_painter_base::painter_registry::*;
use std::cell::RefCell;

pub struct SVGPainter;

impl ISVGPainter for SVGPainter {
    fn OwnsPaintScopeForKind(&self, node: PaintObject<'_, '_>, kind: NodeKind) -> bool {
        ScopedSVGPaintState::OwnsPaintScopeForKind(node, kind)
    }
    fn ShouldPaintForKind(
        &self,
        node: PaintObject<'_, '_>,
        kind: NodeKind,
        info: &PaintInfo<'_, '_>,
    ) -> bool {
        ScopedSVGPaintState::ShouldPaintForKind(node, kind, info)
    }
    fn NeedsReferenceFilterChunkForKind(
        &self,
        node: PaintObject<'_, '_>,
        kind: NodeKind,
        info: &PaintInfo<'_, '_>,
    ) -> bool {
        ScopedSVGPaintState::NeedsReferenceFilterChunkForKind(node, kind, info)
    }
    fn FinishEffectsAfterContents(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    ) {
        ScopedSVGPaintState::FinishEffectsAfterContents(node, context)
    }
    fn IsContainerKind(&self, kind: NodeKind) -> bool {
        SVGContainerPainter::IsContainerKind(kind)
    }
    fn ShouldPaintContainerSubtree(&self, node: PaintObject<'_, '_>) -> bool {
        SVGContainerPainter::ShouldPaintSubtree(node)
    }
    fn ContainerNeedsReferenceFilterChunk(&self, node: PaintObject<'_, '_>) -> bool {
        SVGContainerPainter::NeedsReferenceFilterChunk(node)
    }
    fn PaintContainerOutlineAfterEffects(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    ) {
        SVGContainerPainter::PaintOutlineAfterEffects(node, context)
    }
    fn PaintModelObjectOutline(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    ) {
        SVGModelObjectPainter::PaintOutline(node, context)
    }
    fn ShouldPaintRootSubtree(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool {
        SVGRootPainter::ShouldPaintSubtree(node, info)
    }
    fn PaintShape(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        SVGShapePainter::new(node, info.context).Paint(info)
    }
    fn PaintImage(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        SVGImagePainter::new(node, info.context).Paint(info)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.svg = Some(Box::new(SVGPainter));
}
