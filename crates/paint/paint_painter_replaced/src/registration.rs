//! The replaced-content painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::frame_set_painter::FrameSetPainter;
use crate::html_canvas_painter::HTMLCanvasPainter;
use crate::video_painter::VideoPainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    // HTMLCanvasPainter, VideoPainter and FrameSetPainter
    // (core/paint/html_canvas_painter.cc, video_painter.cc,
    // frame_set_painter.cc), which BoxFragmentPainter dispatches to.
    registry.paint_canvas_replaced =
        |node, info| HTMLCanvasPainter::new(node, info.context).PaintReplaced(info);
    registry.paint_video_replaced =
        |node, info| VideoPainter::new(node, info.context).PaintReplaced(info);
    registry.paint_frame_set_borders =
        |node, info| FrameSetPainter::new(node, info.context).PaintBorders(info);
}
