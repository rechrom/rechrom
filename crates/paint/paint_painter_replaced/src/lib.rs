#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint replaced-content painter family.
//!
//! Source: third_party/blink/renderer/core/paint — HTMLCanvasPainter,
//! VideoPainter, FrameSetPainter. They turn resolved paint inputs into
//! backend-neutral operations through the `paint_painter_base`
//! infrastructure and record into `paint_artifact`.
//!
//! Like the Layout algorithm packages, the crate exposes only
//! `registration::Register`, which the facade (`paint::CreatePainterRegistry`)
//! calls once. BoxFragmentPainter reaches these painters only through the
//! `PainterRegistry`.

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

/// The registry painter unit tests bind. The replaced painters call no other
/// family, so it holds this family's entries only.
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

// The painter-infrastructure and platform paint modules the painters name
// through the crate root. Some are named only by unit tests.
#[allow(unused_imports)]
use paint_artifact::{
    artifact_access, display_item_id, drawing_recorder, foreign_layer_display_item,
    ignore_paint_timing_scope, ForeignLayer, ForeignLayerSize, PaintPhase, PaintRecording,
    PaintRect,
};
#[allow(unused_imports)]
use paint_painter_base::{
    box_painter_base, paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
};
// The painter tests build PrePaint fixture nodes.
#[cfg(test)]
use prepaint::pre_paint_tree_walk;

mod frame_set_painter;
mod html_canvas_painter;
pub mod registration;
mod video_painter;
