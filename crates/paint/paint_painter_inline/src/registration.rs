//! Default implementation of the Inline painter family.
#![allow(non_snake_case)]

use crate::inline_box_fragment_painter::{InlineBoxFragmentPainter, LineBoxFragmentPainter};
use paint_painter_base::painter_registry::*;

pub struct InlinePainter;

impl IInlinePainter for InlinePainter {
    fn PaintInlineBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        InlineBoxFragmentPainter::new(node, info.context).Paint(info)
    }
    fn PaintLineBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        LineBoxFragmentPainter::new(node, info.context).Paint(info)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.inline = Some(Box::new(InlinePainter));
}
