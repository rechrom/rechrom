#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint painter families, in one crate for this round.
//!
//! Source: third_party/blink/renderer/core/paint — BoxFragmentPainter,
//! BoxBorderPainter, NinePieceImagePainter, ScrollableAreaPainter (box);
//! InlineBoxFragmentPainter, TextDecorationPainter, DecorationLinePainter
//! (inline); TablePainter (table); the SVG painters and ScopedSVGPaintState
//! (svg); ThemePainter, FieldsetPainter (forms); HTMLCanvasPainter,
//! VideoPainter, FrameSetPainter (replaced); MathMLPainter (mathml). They
//! turn resolved paint inputs into backend-neutral operations through the
//! `paint_painter_base` infrastructure and record into `paint_artifact`.
//!
//! The paint walk reaches them only through the `PainterRegistry` this
//! crate fills (`registration::Register`). Each module belongs to one
//! family (its header says which) and names only modules of its own family,
//! `paint_painter_base`, `paint_artifact`, `prepaint`, `layout` and value
//! roots; every call into another family goes through the PainterRegistry,
//! so the next round can move each family into its own crate unchanged.
//!
//! | family   | modules |
//! |----------|---------|
//! | box      | box_fragment_painter, box_border_painter, nine_piece_image_painter, scrollable_area_painter |
//! | inline   | inline_box_fragment_painter, text_decoration_painter, decoration_line_painter |
//! | table    | table_painters |
//! | svg      | svg_container_painter, svg_mask_painter, svg_model_object_painter, svg_root_painter, svg_shape_painter, scoped_svg_paint_state |
//! | forms    | theme_painter, fieldset_painter |
//! | replaced | html_canvas_painter, video_painter, frame_set_painter |
//! | mathml   | mathml_painter |
//!
//! The `decorating_box`, `inline_paint_context`, `line_relative_rect` and
//! `text_decoration_info` modules are Layout re-exports any family may name.

// The Layout assembly contains the selected inline provider modules, but these
// two source virtual-dispatch entry points are otherwise referenced only by
// `extern "Rust"` declarations in a painter-only test link. Retain their
// provider objects for that link without adding a production dependency or
// moving either implementation out of its owning Layout subpackage.
#[cfg(test)]
#[used]
static TEST_LAYOUT_TEXT_COMBINE_PROVIDER: extern "Rust" fn(
    &layout::testing::LayoutObject,
) -> bool = layout::fragment::DispatchIsLayoutTextCombine;
#[cfg(test)]
#[used]
static TEST_TEXT_OVERFLOW_PROVIDER: extern "Rust" fn(
    *const layout::testing::LayoutBlockFlow,
) -> bool = layout::testing::LayoutBlockFlowShouldTruncateOverflowingTextFromInline;

/// The registry `paint::CreatePainterRegistry` builds, for painter unit
/// tests that call a cross-family helper directly.
#[cfg(test)]
pub(crate) fn TestPainters() -> &'static paint_painter_base::PainterRegistry {
    static REGISTRY: std::sync::OnceLock<paint_painter_base::PainterRegistry> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = paint_painter_base::PainterRegistry::UNREGISTERED;
        registration::Register(&mut registry);
        registry
    })
}

// The PrePaint, painter-infrastructure and platform paint modules the
// painters name through the crate root, as they did inside the former
// paint_record.
use paint_artifact::{
    artifact_access, display_item_cache_skipper, display_item_id, drawing_recorder,
    foreign_layer_display_item, geometry_mapper, ignore_paint_timing_scope, paint_chunker,
    paint_property_tree, wavy_geometry, DecorationPaintPass, DisplayItem, DisplayItemType,
    ForeignLayer, RasterEffectOutset, RecordedDisplayItem, RecordedDisplayItemKind,
    ForeignLayerSize, PaintPhase, PaintRecording, PaintRect,
};
use paint_painter_base::{
    box_decoration_data, box_painter_base, caret_display_item_client, object_painter,
    paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
    scoped_paint_state, selection_bounds_recorder, svg_context_paints, text_decoration_pass,
};
use prepaint::{
    background_geometry, contoured_border_geometry, nine_piece_image_grid, paint_shader_resolver,
    pre_paint_tree_walk,
};

pub mod box_border_painter;
pub mod box_fragment_painter;
pub mod decorating_box {
    pub use layout::paint::decorating_box::*;
}
pub mod decoration_line_painter;
pub mod fieldset_painter;
pub mod frame_set_painter;
pub mod html_canvas_painter;
pub mod inline_box_fragment_painter;
pub mod inline_paint_context {
    pub use layout::paint::inline_paint_context::*;
}
pub mod line_relative_rect {
    pub use layout::paint::line_relative_rect::*;
}
pub mod mathml_painter;
pub mod nine_piece_image_painter;
pub mod registration;
pub mod scoped_svg_paint_state;
pub mod scrollable_area_painter;
pub mod svg_container_painter;
pub mod svg_mask_painter;
pub mod svg_model_object_painter;
pub mod svg_root_painter;
pub mod svg_shape_painter;
pub mod table_painters;
pub mod text_decoration_info {
    pub use layout::paint::text_decoration_info::*;
}
pub mod text_decoration_painter;
pub mod theme_painter;
pub mod video_painter;
