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
//! crate fills (`registration::Register`). Calls between the families stay
//! direct while they share this crate.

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
    caret_display_item_client, object_painter, paint_auto_dark_mode, paint_context, paint_engine,
    paint_info, paint_object, scoped_paint_state, selection_bounds_recorder, svg_context_paints,
};
use prepaint::{
    background_geometry, contoured_border_geometry, nine_piece_image_grid, paint_shader_resolver,
    pre_paint_tree_walk,
};

pub mod box_border_painter;
pub mod box_decoration_data;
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
