//! Default implementation of the Table painter family.
#![allow(non_snake_case)]

use crate::table_painters::TablePainter as BlinkTablePainter;
use paint_painter_base::painter_registry::*;

pub struct TablePainter;

impl ITablePainter for TablePainter {
    fn PaintTableColumnBackgrounds(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BlinkTablePainter::new(node, info.context).PaintColumnBackgrounds(info)
    }
    fn PaintTableCollapsedBorders(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BlinkTablePainter::new(node, info.context).PaintCollapsedBorders(info)
    }
    fn TableDecorationRect(&self, node: PaintObject<'_, '_>) -> PaintRect {
        BlinkTablePainter::DecorationRect(node)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.table = Some(Box::new(TablePainter));
}
