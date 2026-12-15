//! The forms painter family's PainterRegistry entries.
//!
//! Same shape as the Layout algorithm packages'
//! `registration::Register(&mut LayoutRegistry)`: the facade
//! (`paint::CreatePainterRegistry`) calls `Register` once when it builds the
//! PaintEngine. Each entry is the Blink entry point it names, unchanged.

use paint_painter_base::PainterRegistry;

use crate::fieldset_painter::FieldsetPainter;
use crate::theme_painter::ThemePainter;

#[allow(non_snake_case)]
pub fn Register(registry: &mut PainterRegistry) {
    // ThemePainter and FieldsetPainter (core/paint/theme_painter.cc,
    // fieldset_painter.cc), which BoxFragmentPainter dispatches to and
    // BoxPainterBase::DecorationRect reads.
    registry.paint_theme = |node, info| ThemePainter::new(node, info.context).Paint(info);
    registry.paint_theme_border_only =
        |node, info| ThemePainter::new(node, info.context).PaintBorderOnly(info);
    registry.paint_theme_decorations =
        |node, info| ThemePainter::new(node, info.context).PaintDecorations(info);
    registry.fieldset_decoration_rect = |node| FieldsetPainter::DecorationRect(node);
    registry.paint_fieldset_box_decoration_background = |node, info, decoration_data| {
        FieldsetPainter::new(node, info.context).PaintBoxDecorationBackground(info, decoration_data)
    };
    registry.paint_fieldset_mask =
        |node, context, item_type| FieldsetPainter::new(node, context).PaintMask(item_type);
}
