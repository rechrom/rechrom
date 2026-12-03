#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint box painter family.
//!
//! Source: third_party/blink/renderer/core/paint — BoxFragmentPainter,
//! BoxBorderPainter, NinePieceImagePainter, ScrollableAreaPainter. They turn
//! resolved paint inputs into backend-neutral operations through the
//! `paint_painter_base` infrastructure and record into `paint_artifact`.
//!
//! Like the Layout algorithm packages, the crate exposes only
//! `registration::Register`, which the facade (`paint::CreatePainterRegistry`)
//! calls once. The paint walk and the other painter families reach these
//! painters only through the `PainterRegistry`; BoxFragmentPainter reaches
//! the inline, table, SVG, forms, replaced and MathML families the same way.

// The Layout assembly contains the selected inline provider modules, but these
// two source virtual-dispatch entry points are otherwise referenced only by
// `extern "Rust"` declarations in a painter-only test link. Retain their
// provider objects for that link without adding a production dependency or
// moving either implementation out of its owning Layout subpackage.
#[cfg(test)]
#[used]
static TEST_LAYOUT_TEXT_COMBINE_PROVIDER: extern "Rust" fn(
    &layout::testing::LayoutObject,
) -> bool = layout::object::DispatchIsLayoutTextCombine;
#[cfg(test)]
#[used]
static TEST_TEXT_OVERFLOW_PROVIDER: extern "Rust" fn(
    *const layout::testing::LayoutBlockFlow,
) -> bool = layout::testing::LayoutBlockFlowShouldTruncateOverflowingTextFromInline;

/// The registry `paint::CreatePainterRegistry` builds, for painter unit
/// tests that call a cross-family helper directly. BoxFragmentPainter
/// dispatches to every family, so its tests register all of them, in the
/// facade's order.
#[cfg(test)]
pub(crate) fn TestPainters() -> &'static paint_painter_base::PainterRegistry {
    static REGISTRY: std::sync::OnceLock<paint_painter_base::PainterRegistry> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = paint_painter_base::PainterRegistry::UNREGISTERED;
        registration::Register(&mut registry);
        paint_painter_inline::registration::Register(&mut registry);
        paint_painter_table::registration::Register(&mut registry);
        paint_painter_svg::registration::Register(&mut registry);
        paint_painter_forms::registration::Register(&mut registry);
        paint_painter_replaced::registration::Register(&mut registry);
        paint_painter_mathml::registration::Register(&mut registry);
        registry
    })
}

// The PrePaint, painter-infrastructure and platform paint modules the
// painters name through the crate root, as they did inside the former
// paint_record. Some are named only by unit tests.
#[allow(unused_imports)]
use paint_artifact::{
    artifact_access, display_item_cache_skipper, display_item_id, drawing_recorder,
    geometry_mapper, ignore_paint_timing_scope, paint_chunker, paint_property_tree, DisplayItem,
    DisplayItemType, PaintPhase, PaintRecording, PaintRect, RasterEffectOutset,
    RecordedDisplayItem, RecordedDisplayItemKind,
};
#[allow(unused_imports)]
use paint_painter_base::{
    box_decoration_data, box_painter_base, caret_display_item_client, object_painter,
    paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
    scoped_paint_state, selection_bounds_recorder, svg_context_paints, text_decoration_pass,
};
#[allow(unused_imports)]
use prepaint::{
    background_geometry, contoured_border_geometry, nine_piece_image_grid, paint_shader_resolver,
    pre_paint_tree_walk,
};

mod line_relative_rect {
    pub use layout::result::line_relative_rect::*;
}

mod box_border_painter;
mod box_fragment_painter;
mod fragment_style;
mod nine_piece_image_painter;
pub mod registration;
mod scrollable_area_painter;
