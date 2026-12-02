//! The table painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::table_painters::TablePainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    // TablePainter (core/paint/table_painters.cc), which BoxFragmentPainter
    // dispatches to and BoxPainterBase::DecorationRect reads.
    registry.paint_table_column_backgrounds =
        |node, info| TablePainter::new(node, info.context).PaintColumnBackgrounds(info);
    registry.paint_table_collapsed_borders =
        |node, info| TablePainter::new(node, info.context).PaintCollapsedBorders(info);
    registry.table_decoration_rect = |node| TablePainter::DecorationRect(node);
}
