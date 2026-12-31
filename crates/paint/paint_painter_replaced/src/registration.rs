//! Default implementation of the Replaced painter family.
#![allow(non_snake_case)]

use crate::frame_set_painter::FrameSetPainter;
use crate::html_canvas_painter::HTMLCanvasPainter;
use crate::video_painter::VideoPainter;
use paint_painter_base::painter_registry::*;

pub struct ReplacedPainter;

impl IReplacedPainter for ReplacedPainter {
    fn PaintCanvasReplaced(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        HTMLCanvasPainter::new(node, info.context).PaintReplaced(info)
    }
    fn PaintVideoReplaced(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        VideoPainter::new(node, info.context).PaintReplaced(info)
    }
    fn PaintFrameSetBorders(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        FrameSetPainter::new(node, info.context).PaintBorders(info)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.replaced = Some(Box::new(ReplacedPainter));
}
