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

use layout::values::NodeKind;
use layout::values::BackgroundBleedAvoidance;
use paint_artifact::display_item_id::DisplayItemIdType;
use paint_artifact::{PaintPhase, PaintRect};

use crate::box_decoration_data::BoxDecorationData;
use crate::paint_context::PaintContext;
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::text_decoration_pass::TextDecorationPainter;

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
/// `fn(object, paint_info, decoration_data)`: a box decoration painter that
/// paints the decision the caller's BoxDecorationData made.
pub type PaintDecorationFn = for<'n, 'f, 'p, 'c, 'o, 'd> fn(
    PaintObject<'n, 'f>,
    &'p PaintInfo<'c, 'o>,
    &'d BoxDecorationData,
);
/// `fn(object, paint_info, bleed_avoidance)`.
pub type PaintWithBleedAvoidanceFn = for<'n, 'f, 'p, 'c, 'o> fn(
    PaintObject<'n, 'f>,
    &'p PaintInfo<'c, 'o>,
    BackgroundBleedAvoidance,
);
/// `fn(object, context, phase, bleed_avoidance)`.
pub type PaintPhaseWithBleedAvoidanceFn = for<'n, 'f, 'c, 'o> fn(
    PaintObject<'n, 'f>,
    &'c RefCell<PaintContext<'o>>,
    PaintPhase,
    BackgroundBleedAvoidance,
);
/// `fn(object, context, phase, flag)`.
pub type PaintPhaseFlagFn =
    for<'n, 'f, 'c, 'o> fn(PaintObject<'n, 'f>, &'c RefCell<PaintContext<'o>>, PaintPhase, bool);
/// `fn(object, context, item_type)`: a mask painter for one display item id.
pub type PaintMaskFn = for<'n, 'f, 'c, 'o> fn(
    PaintObject<'n, 'f>,
    &'c RefCell<PaintContext<'o>>,
    DisplayItemIdType,
);
/// `fn(object, context, item_type, reference_rect)`.
pub type PaintMaskImagesFn = for<'n, 'f, 'c, 'o> fn(
    PaintObject<'n, 'f>,
    &'c RefCell<PaintContext<'o>>,
    DisplayItemIdType,
    Option<PaintRect>,
);
/// `fn(text_decoration_painter, line_through)`: one decoration line pass.
pub type TextDecorationLinesFn =
    for<'p, 'n, 'f, 'c, 'o> fn(&'p TextDecorationPainter<'n, 'f, 'c, 'o>, bool);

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

    // --- BoxFragmentPainter / BoxPainterBase decoration steps the inline and
    // forms families call back into (Blink's InlineBoxFragmentPainter and
    // FieldsetPainter hold the BoxFragmentPainter, or derive from
    // BoxPainterBase, inside one target). Each builds the object's box painter
    // (a borrow of the object, its FragmentData and the context) and runs
    // the one step.
    /// BoxFragmentPainter::PaintBoxDecorationBackgroundWithRectImpl's CSS
    /// decoration sequence (box_fragment_painter.cc:1645-1743), as
    /// InlineBoxFragmentPainter::PaintBoxDecorationBackground
    /// (inline_box_fragment_painter.cc:152-214) delegates it.
    pub paint_box_css_decoration: PaintDecorationFn,
    /// BoxPainter::RecordRegionCaptureData / RecordTrackedElementData
    /// (box_painter.cc:18-35, box_fragment_painter.cc:3032-3048), which
    /// BoxFragmentPainter::PaintLineBox publishes before LineBoxFragmentPainter
    /// tests for a ::first-line decoration (inline_box_fragment_painter.cc:223-275).
    pub record_region_capture_and_tracked_element_data: PaintWithContextFn,
    /// BoxPainterBase::PaintNormalBoxShadow / PaintInsetBoxShadowWithBorderRect
    /// (box_painter_base.cc:168-568); the flag selects the inset pass.
    pub paint_box_shadows: PaintPhaseFlagFn,
    /// BoxPainterBase::PaintFillLayers (box_painter_base.cc:58-84,579-692,
    /// 1152-1561; box_fragment_painter.cc:1771-1803).
    pub paint_box_background: PaintWithBleedAvoidanceFn,
    /// BoxPainterBase::PaintBorder (box_painter_base.cc:1745-1775;
    /// box_fragment_painter.cc:1721-1737).
    pub paint_box_border: PaintPhaseWithBleedAvoidanceFn,
    /// BoxPainterBase::PaintMaskImages (box_painter_base.cc:1777-1795) with an
    /// optional mask reference rect (fieldset_painter.cc:153-166).
    pub paint_box_mask_images: PaintMaskImagesFn,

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
    /// SVGImagePainter::Paint (svg_image_painter.cc:40-92).
    pub paint_svg_image: PaintObjectFn,

    // --- Other painter families BoxFragmentPainter dispatches to.
    /// ThemePainter::Paint (theme_painter.cc:94-207); true when the box
    /// still needs CSS background painting (and PaintBorderOnly), false when
    /// the theme painted the control.
    pub paint_theme: PaintObjectPredicateFn,
    /// ThemePainter::PaintBorderOnly (theme_painter.cc:209-265); true when
    /// the box still needs CSS border painting.
    pub paint_theme_border_only: PaintObjectPredicateFn,
    /// ThemePainter::PaintDecorations (theme_painter.cc:267-300), painted
    /// after the CSS background of a control the theme did not paint.
    pub paint_theme_decorations: PaintObjectPredicateFn,
    /// TablePainter::PaintColumnBackgrounds.
    pub paint_table_column_backgrounds: PaintObjectFn,
    /// TablePainter::PaintCollapsedBorders.
    pub paint_table_collapsed_borders: PaintObjectFn,
    /// TablePainter's decoration rect.
    pub table_decoration_rect: ObjectRectFn,
    /// FieldsetPainter's decoration rect.
    pub fieldset_decoration_rect: ObjectRectFn,
    /// FieldsetPainter::PaintBoxDecorationBackground
    /// (fieldset_painter.cc:75-151), called by BoxFragmentPainter
    /// (box_fragment_painter.cc:1645-1743) for a fieldset.
    pub paint_fieldset_box_decoration_background: PaintDecorationFn,
    /// FieldsetPainter::PaintMask (fieldset_painter.cc:153-166), called by
    /// BoxFragmentPainter::PaintMask (box_fragment_painter.cc:1343-1369).
    pub paint_fieldset_mask: PaintMaskFn,
    /// InlineBoxFragmentPainter::Paint (inline_box_fragment_painter.cc:61-94,
    /// 152-214), called by BoxFragmentPainter::PaintBoxItem
    /// (box_fragment_painter.cc) for an inline box item.
    pub paint_inline_box_fragment: PaintObjectFn,
    /// LineBoxFragmentPainter::Paint (inline_box_fragment_painter.cc:223-275),
    /// called by BoxFragmentPainter::PaintLineBox (box_fragment_painter.cc).
    pub paint_line_box_fragment: PaintObjectFn,
    /// TextDecorationPainter's line pass (text_decoration_painter.cc:149-285):
    /// PaintExceptLineThrough (false) or PaintOnlyLineThrough (true), driven
    /// by TextFragmentPainter / TextCombinePainter through
    /// `text_decoration_pass::TextDecorationPainter`.
    pub paint_text_decoration_lines: TextDecorationLinesFn,
    /// StyleableMarkerPainter::PaintUnderline for a single composition clause.
    pub paint_composition_underline:
        fn(foundation::StrokeStyle, paint_artifact::DisplayItem) -> Vec<paint_artifact::DisplayItem>,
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
        paint_box_css_decoration: |_, _, _| unregistered_object("paint_box_css_decoration"),
        record_region_capture_and_tracked_element_data: |_, _| {
            unregistered_object("record_region_capture_and_tracked_element_data")
        },
        paint_box_shadows: |_, _, _, _| unregistered_object("paint_box_shadows"),
        paint_box_background: |_, _, _| unregistered_object("paint_box_background"),
        paint_box_border: |_, _, _, _| unregistered_object("paint_box_border"),
        paint_box_mask_images: |_, _, _, _| unregistered_object("paint_box_mask_images"),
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
        paint_svg_image: |_, _| unregistered_object("paint_svg_image"),
        paint_theme: |_, _| unregistered_object("paint_theme"),
        paint_theme_border_only: |_, _| unregistered_object("paint_theme_border_only"),
        paint_theme_decorations: |_, _| unregistered_object("paint_theme_decorations"),
        paint_table_column_backgrounds: |_, _| {
            unregistered_object("paint_table_column_backgrounds")
        },
        paint_table_collapsed_borders: |_, _| {
            unregistered_object("paint_table_collapsed_borders")
        },
        table_decoration_rect: |_| unregistered_object("table_decoration_rect"),
        fieldset_decoration_rect: |_| unregistered_object("fieldset_decoration_rect"),
        paint_fieldset_box_decoration_background: |_, _, _| {
            unregistered_object("paint_fieldset_box_decoration_background")
        },
        paint_fieldset_mask: |_, _, _| unregistered_object("paint_fieldset_mask"),
        paint_inline_box_fragment: |_, _| unregistered_object("paint_inline_box_fragment"),
        paint_line_box_fragment: |_, _| unregistered_object("paint_line_box_fragment"),
        paint_text_decoration_lines: |_, _| unregistered_object("paint_text_decoration_lines"),
        paint_composition_underline: |_, _| unregistered_object("paint_composition_underline"),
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
