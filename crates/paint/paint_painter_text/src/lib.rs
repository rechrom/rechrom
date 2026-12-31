#![allow(non_camel_case_types, non_snake_case)]

//! Blink core/paint text drawing, selection, decoration and IME markers.
//! The box painter dispatches here through the recording's PainterRegistry.

// The Layout assembly contains the selected inline provider modules, but these
// two source virtual-dispatch entry points are otherwise referenced only by
// `extern "Rust"` declarations in a painter-only test link. Retain their
// provider objects for that link without adding a production dependency or
// moving either implementation out of its owning Layout subpackage.
#[cfg(test)]
#[used]
static TEST_LAYOUT_TEXT_COMBINE_PROVIDER: extern "Rust" fn(&layout::testing::LayoutObject) -> bool =
    layout::object::DispatchIsLayoutTextCombine;
#[cfg(test)]
#[used]
static TEST_TEXT_OVERFLOW_PROVIDER: extern "Rust" fn(
    *const layout::testing::LayoutBlockFlow,
) -> bool = layout::testing::LayoutBlockFlowShouldTruncateOverflowingTextFromInline;

use layout::result::line_relative_rect;
use paint_artifact::{
    display_item_id, drawing_recorder, geometry_mapper, paint_chunker, DecorationPaintPass,
    DisplayItem, DisplayItemType, PaintRect,
};
use paint_painter_base::{
    box_painter_base, paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
    selection_bounds_recorder, svg_context_paints,
};
use prepaint::paint_shader_resolver;

mod decoration_line_painter;
pub mod registration;
mod text_decoration_painter;
mod text_decoration_pass;
mod text_fragment_painter;
