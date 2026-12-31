//! Default implementation of the Forms painter family.
#![allow(non_snake_case)]

use crate::fieldset_painter::FieldsetPainter;
use crate::theme_painter::ThemePainter;
use paint_painter_base::painter_registry::*;
use std::cell::RefCell;

pub struct FormsPainter;

impl IFormsPainter for FormsPainter {
    fn PaintTheme(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool {
        ThemePainter::new(node, info.context).Paint(info)
    }
    fn PaintThemeBorderOnly(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool {
        ThemePainter::new(node, info.context).PaintBorderOnly(info)
    }
    fn PaintThemeDecorations(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool {
        ThemePainter::new(node, info.context).PaintDecorations(info)
    }
    fn FieldsetDecorationRect(&self, node: PaintObject<'_, '_>) -> PaintRect {
        FieldsetPainter::DecorationRect(node)
    }
    fn PaintFieldsetBoxDecorationBackground(
        &self,
        node: PaintObject<'_, '_>,
        info: &PaintInfo<'_, '_>,
        decoration_data: &BoxDecorationData,
    ) {
        FieldsetPainter::new(node, info.context).PaintBoxDecorationBackground(info, decoration_data)
    }
    fn PaintFieldsetMask(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        item_type: DisplayItemIdType,
    ) {
        FieldsetPainter::new(node, context).PaintMask(item_type)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.forms = Some(Box::new(FormsPainter));
}
