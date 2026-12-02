#![allow(non_snake_case)]

//! The painter entry points the paint walk (and other painter families)
//! reach without naming a painter crate.
//!
//! Blink's core/paint is one build target: PaintLayerPainter calls
//! BoxFragmentPainter, BoxFragmentPainter calls TablePainter, and so on,
//! directly. Rechrom splits the painters into crates by Blink directory, so
//! a direct call from the walk (or across painter families) would be a
//! dependency cycle. As with `layout::CreateLayoutRegistry`, each painter
//! crate exposes one `registration::Register(&mut PainterRegistry)` that
//! fills its entries; the facade (`paint::CreatePainterRegistry`) calls them
//! once, in a fixed order, when it builds the PaintEngine, and binds the
//! registry into every recording's `PaintContext`. A caller dispatches
//! through the borrowed table (`PaintContext::Painters`,
//! `PaintInfo::Painters`): a plain fn-pointer call, no allocation, no
//! dynamic lookup. Calls inside one Blink painter family stay direct.
//!
//! Every entry starts as a function that panics naming the entry, so a
//! missing registration fails at the first call instead of painting
//! nothing.

use std::cell::RefCell;

use layout::input::NodeKind;
use paint_artifact::PaintRect;

use crate::paint_context::PaintContext;
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;

/// `fn(object, paint_info)`: a painter that paints `object` in
/// `paint_info.phase`.
pub type PaintObjectFn = for<'n, 'f, 'p, 'c, 'o> fn(PaintObject<'n, 'f>, &'p PaintInfo<'c, 'o>);
/// `fn(object, paint_info) -> bool`: a painter predicate on the phase.
pub type PaintObjectPredicateFn =
    for<'n, 'f, 'p, 'c, 'o> fn(PaintObject<'n, 'f>, &'p PaintInfo<'c, 'o>) -> bool;
/// `fn(object) -> bool`: a painter predicate on the object alone.
pub type ObjectPredicateFn = for<'n, 'f> fn(PaintObject<'n, 'f>) -> bool;
/// `fn(object, kind) -> bool`.
pub type ObjectKindPredicateFn = for<'n, 'f> fn(PaintObject<'n, 'f>, NodeKind) -> bool;
/// `fn(object, kind, paint_info) -> bool`.
pub type ObjectKindPaintPredicateFn =
    for<'n, 'f, 'p, 'c, 'o> fn(PaintObject<'n, 'f>, NodeKind, &'p PaintInfo<'c, 'o>) -> bool;
/// `fn(kind) -> bool`.
pub type KindPredicateFn = fn(NodeKind) -> bool;
/// `fn(object, context)`: a painter that records outside a PaintInfo scope
/// (after ScopedSVGPaintState released its effects).
pub type PaintWithContextFn =
    for<'n, 'f, 'c, 'o> fn(PaintObject<'n, 'f>, &'c RefCell<PaintContext<'o>>);
/// `fn(object) -> rect`.
pub type ObjectRectFn = for<'n, 'f> fn(PaintObject<'n, 'f>) -> PaintRect;

/// The registered painter entry points. A plain table of fn pointers,
/// filled by the painter crates' `registration::Register`.
#[derive(Clone, Copy)]
pub struct PainterRegistry {
    // --- BoxFragmentPainter (core/paint/box_fragment_painter.cc), called by
    // PaintLayerPainter for every painted object.
    /// BoxFragmentPainter::Paint through ScopedPaintState and ShouldPaint.
    pub paint_box_fragment: PaintObjectFn,
    /// paint_box_fragment for an object whose ShouldPaint already passed.
    pub paint_box_fragment_admitted: PaintObjectFn,
    /// BoxFragmentPainter::ShouldPaint of the object in the phase.
    pub should_paint_box_fragment: PaintObjectPredicateFn,
    /// The object's own phase work before its children (PaintObject).
    pub paint_box_fragment_before_children: PaintObjectFn,
    /// The object's own phase work after its children.
    pub paint_box_fragment_after_children: PaintObjectFn,
    /// Whether the object's FragmentItem children are not painted
    /// (MathML operators paint their own glyphs).
    pub suppresses_fragment_item_children: ObjectPredicateFn,
    /// The FragmentItem child cull test of PaintLineBoxes / PaintInlineItems.
    pub child_intersects_cull_rect: PaintObjectPredicateFn,
    /// BoxFragmentPainter::PaintSVGOutline (svg_model_object_painter.cc:55-71).
    pub paint_svg_outline: PaintWithContextFn,
    /// ScrollableAreaPainter::PaintOverflowControls
    /// (scrollable_area_painter.cc).
    pub paint_overflow_controls: PaintObjectFn,

    // --- SVG painters (core/paint/svg_*_painter.cc, scoped_svg_paint_state.cc).
    /// ScopedSVGPaintState owns the SVG object's paint scope.
    pub svg_owns_paint_scope_for_kind: ObjectKindPredicateFn,
    /// ScopedSVGPaintState::ApplyEffects admits painting.
    pub svg_should_paint_for_kind: ObjectKindPaintPredicateFn,
    /// The SVG object needs a property-bearing chunk for its reference filter.
    pub svg_needs_reference_filter_chunk_for_kind: ObjectKindPaintPredicateFn,
    /// ScopedSVGPaintState's mask/effect exit after the object's contents.
    pub svg_finish_effects_after_contents: PaintWithContextFn,
    /// SVGContainerPainter's object kinds.
    pub svg_container_is_container_kind: KindPredicateFn,
    /// SVGContainerPainter::Paint's subtree admission.
    pub svg_container_should_paint_subtree: ObjectPredicateFn,
    /// SVGContainerPainter's reference-filter chunk.
    pub svg_container_needs_reference_filter_chunk: ObjectPredicateFn,
    /// SVGContainerPainter's outline after its effects.
    pub svg_container_paint_outline_after_effects: PaintWithContextFn,
    /// SVGModelObjectPainter::PaintOutline.
    pub svg_model_object_paint_outline: PaintWithContextFn,
    /// SVGRootPainter's subtree admission (svg_root_painter.cc:28-33).
    pub svg_root_should_paint_subtree: PaintObjectPredicateFn,
    /// SVGShapePainter::Paint.
    pub paint_svg_shape: PaintObjectFn,

    // --- Other painter families BoxFragmentPainter dispatches to.
    /// ThemePainter::Paint; true when the theme painted the decoration.
    pub paint_theme: PaintObjectPredicateFn,
    /// TablePainter::PaintColumnBackgrounds.
    pub paint_table_column_backgrounds: PaintObjectFn,
    /// TablePainter::PaintCollapsedBorders.
    pub paint_table_collapsed_borders: PaintObjectFn,
    /// TablePainter's decoration rect.
    pub table_decoration_rect: ObjectRectFn,
    /// FieldsetPainter's decoration rect.
    pub fieldset_decoration_rect: ObjectRectFn,
    /// MathMLPainter::Paint.
    pub paint_mathml: PaintObjectFn,
    /// HTMLCanvasPainter::PaintReplaced.
    pub paint_canvas_replaced: PaintObjectFn,
    /// VideoPainter::PaintReplaced.
    pub paint_video_replaced: PaintObjectFn,
    /// FrameSetPainter::PaintBorders.
    pub paint_frame_set_borders: PaintObjectFn,
}

fn unregistered_object(name: &str) -> ! {
    panic!("PainterRegistry entry `{name}` is not registered")
}

impl PainterRegistry {
    /// The table before any painter crate registered: every entry panics
    /// with its name.
    pub const UNREGISTERED: PainterRegistry = PainterRegistry {
        paint_box_fragment: |_, _| unregistered_object("paint_box_fragment"),
        paint_box_fragment_admitted: |_, _| unregistered_object("paint_box_fragment_admitted"),
        should_paint_box_fragment: |_, _| unregistered_object("should_paint_box_fragment"),
        paint_box_fragment_before_children: |_, _| {
            unregistered_object("paint_box_fragment_before_children")
        },
        paint_box_fragment_after_children: |_, _| {
            unregistered_object("paint_box_fragment_after_children")
        },
        suppresses_fragment_item_children: |_| {
            unregistered_object("suppresses_fragment_item_children")
        },
        child_intersects_cull_rect: |_, _| unregistered_object("child_intersects_cull_rect"),
        paint_svg_outline: |_, _| unregistered_object("paint_svg_outline"),
        paint_overflow_controls: |_, _| unregistered_object("paint_overflow_controls"),
        svg_owns_paint_scope_for_kind: |_, _| {
            unregistered_object("svg_owns_paint_scope_for_kind")
        },
        svg_should_paint_for_kind: |_, _, _| unregistered_object("svg_should_paint_for_kind"),
        svg_needs_reference_filter_chunk_for_kind: |_, _, _| {
            unregistered_object("svg_needs_reference_filter_chunk_for_kind")
        },
        svg_finish_effects_after_contents: |_, _| {
            unregistered_object("svg_finish_effects_after_contents")
        },
        svg_container_is_container_kind: |_| {
            unregistered_object("svg_container_is_container_kind")
        },
        svg_container_should_paint_subtree: |_| {
            unregistered_object("svg_container_should_paint_subtree")
        },
        svg_container_needs_reference_filter_chunk: |_| {
            unregistered_object("svg_container_needs_reference_filter_chunk")
        },
        svg_container_paint_outline_after_effects: |_, _| {
            unregistered_object("svg_container_paint_outline_after_effects")
        },
        svg_model_object_paint_outline: |_, _| {
            unregistered_object("svg_model_object_paint_outline")
        },
        svg_root_should_paint_subtree: |_, _| {
            unregistered_object("svg_root_should_paint_subtree")
        },
        paint_svg_shape: |_, _| unregistered_object("paint_svg_shape"),
        paint_theme: |_, _| unregistered_object("paint_theme"),
        paint_table_column_backgrounds: |_, _| {
            unregistered_object("paint_table_column_backgrounds")
        },
        paint_table_collapsed_borders: |_, _| {
            unregistered_object("paint_table_collapsed_borders")
        },
        table_decoration_rect: |_| unregistered_object("table_decoration_rect"),
        fieldset_decoration_rect: |_| unregistered_object("fieldset_decoration_rect"),
        paint_mathml: |_, _| unregistered_object("paint_mathml"),
        paint_canvas_replaced: |_, _| unregistered_object("paint_canvas_replaced"),
        paint_video_replaced: |_, _| unregistered_object("paint_video_replaced"),
        paint_frame_set_borders: |_, _| unregistered_object("paint_frame_set_borders"),
    };
}

impl Default for PainterRegistry {
    fn default() -> Self {
        Self::UNREGISTERED
    }
}

/// The registry a recording uses until the facade binds its own.
pub static UNREGISTERED_PAINTERS: PainterRegistry = PainterRegistry::UNREGISTERED;
