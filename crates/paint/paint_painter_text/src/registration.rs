//! Default implementation of the text painter family.
use crate::text_fragment_painter::TextFragmentPainter;
use paint_painter_base::painter_registry::{ITextPainter, PaintInfo, PaintObject, PainterRegistry};

pub struct TextPainter;

impl ITextPainter for TextPainter {
    fn PaintText(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        TextFragmentPainter::new(node, info.context).PaintText(info)
    }

    fn PaintTextCombine(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        TextFragmentPainter::new(node, info.context).PaintTextCombine(info)
    }

    fn PaintBackplate(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        TextFragmentPainter::new(node, info.context).PaintBackplate()
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.text = Some(Box::new(TextPainter));
}
