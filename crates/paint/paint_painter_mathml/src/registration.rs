//! The MathML painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::mathml_painter::MathMLPainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    // MathMLPainter (core/paint/mathml_painter.cc), which
    // BoxFragmentPainter dispatches to.
    registry.paint_mathml = |node, info| MathMLPainter::new(node, info.context).Paint(info);
}
