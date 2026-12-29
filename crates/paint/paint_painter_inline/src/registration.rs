//! The inline painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::inline_box_fragment_painter::{InlineBoxFragmentPainter, LineBoxFragmentPainter};
use crate::text_decoration_painter::PaintTextDecorationLines;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    // Inline painters (core/paint/inline_box_fragment_painter.cc,
    // text_decoration_painter.cc) BoxFragmentPainter dispatches to.
    registry.paint_inline_box_fragment =
        |node, info| InlineBoxFragmentPainter::new(node, info.context).Paint(info);
    registry.paint_line_box_fragment =
        |node, info| LineBoxFragmentPainter::new(node, info.context).Paint(info);
    registry.paint_text_decoration_lines = PaintTextDecorationLines;
    registry.paint_composition_underline = crate::decoration_line_painter::PaintCompositionUnderline;
}
