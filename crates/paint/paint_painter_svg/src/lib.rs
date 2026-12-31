#![allow(non_camel_case_types, non_snake_case)]

//! The core/paint SVG painter family.
//!
//! Source: third_party/blink/renderer/core/paint — SVGContainerPainter,
//! SVGMaskPainter, SVGModelObjectPainter, SVGObjectPainter, SVGRootPainter,
//! SVGShapePainter, ScopedSVGPaintState. They read the painted object's live
//! `ComputedStyle` (`PaintObject::Style()`), turn it into backend-neutral
//! operations through the `paint_painter_base` infrastructure and record
//! into `paint_artifact`.
//!
//! Like the Layout algorithm packages, the crate exposes only
//! `registration::Register`, which the facade (`paint::registry::Full`)
//! calls once. The paint walk and other families reach these painters, and
//! these painters reach the box family's SVG outline, only through the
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
) -> bool = layout::object::DispatchIsLayoutTextCombine;
#[cfg(test)]
#[used]
static TEST_TEXT_OVERFLOW_PROVIDER: extern "Rust" fn(
    *const layout::testing::LayoutBlockFlow,
) -> bool = layout::testing::LayoutBlockFlowShouldTruncateOverflowingTextFromInline;

/// The registry painter unit tests bind: the box family, whose SVG outline
/// painter the SVG painters call through the registry, and this family, in
/// the facade's order.
#[cfg(test)]
pub(crate) fn TestPainters() -> &'static paint_painter_base::PainterRegistry {
    static REGISTRY: std::sync::OnceLock<paint_painter_base::PainterRegistry> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = paint_painter_base::PainterRegistry::UNREGISTERED;
        paint_painter_box::registration::Register(&mut registry);
        registration::Register(&mut registry);
        registry
    })
}

// The PrePaint, painter-infrastructure and platform paint modules the
// painters name through the crate root. Some are named only by unit tests.
#[allow(unused_imports)]
use paint_artifact::{
    artifact_access, display_item_id, drawing_recorder, geometry_mapper, PaintPhase,
    PaintRecording, PaintRect,
};
#[allow(unused_imports)]
use paint_painter_base::{
    paint_auto_dark_mode, paint_context, paint_engine, paint_info, paint_object,
    svg_context_paints,
};
#[allow(unused_imports)]
use prepaint::{paint_shader_resolver, pre_paint_tree_walk};

pub mod registration;
mod scoped_svg_paint_state;
mod svg_container_painter;
mod svg_image_painter;
mod svg_mask_painter;
mod svg_model_object_painter;
mod svg_object_painter;
mod svg_root_painter;
mod svg_shape_painter;

#[cfg(test)]
fn reference_filter_style() -> *const layout_style::style::computed_style::ComputedStyle {
    use foundation::{MakeGarbageCollected, Member};
    use layout_style::style::{
        computed_style::{ComputedStyle, ComputedStyleBuilder},
        filter_operation::{FilterOperation, ReferenceFilterOperation},
    };
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    let mut builder = ComputedStyleBuilder::from_style(initial);
    let reference = MakeGarbageCollected(ReferenceFilterOperation::new("#filter".into()));
    builder
        .MutableFilterOperations()
        .push(Member::from_ptr(reference.cast::<FilterOperation>()));
    builder.TakeStyle()
}
