//! Default implementation of the MathML painter family.
#![allow(non_snake_case)]

use crate::mathml_painter::MathMLPainter as BlinkMathMLPainter;
use paint_painter_base::painter_registry::*;

pub struct MathMLPainter;

impl IMathMLPainter for MathMLPainter {
    fn PaintMathML(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BlinkMathMLPainter::new(node, info.context).Paint(info)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.mathml = Some(Box::new(MathMLPainter));
}
