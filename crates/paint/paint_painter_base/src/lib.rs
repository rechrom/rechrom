#![allow(non_camel_case_types, non_snake_case)]

//! core/paint painter infrastructure: what every painter family and the
//! paint walk share.
//!
//! Source: third_party/blink/renderer/core/paint — PaintInfo, the painted
//! object (`PaintObject`: fragment cursor + FragmentData + walk state, the
//! DisplayItemClient of the recorders), the core/paint paint context around
//! the platform GraphicsContext, ScopedPaintState, the object-keyed
//! ScopedPaintChunkProperties scopes, auto dark mode, selection bounds,
//! caret painting, SVG context paints and the ObjectPainter helpers. It
//! also owns the [`PainterRegistry`]: the painter entry points the paint
//! walk and the painter families call each other through, and what more
//! than one painter family reads: BoxDecorationData, the box decoration
//! geometry helpers (`box_painter_base`) and TextDecorationPainter's pass
//! protocol (`text_decoration_pass`).
//!
//! Recording (PaintController, DisplayItems, chunks, the artifact) is
//! `paint_artifact`; PrePaint state is `prepaint`. This package records no
//! family's painting itself.

// Platform paint vocabulary the modules below name through the crate root,
// as they did inside the former paint_record.
use paint_artifact::{
    artifact_access, display_item_id, drawing_recorder, geometry_mapper,
    ignore_paint_timing_scope, paint_chunker, paint_property_tree, DisplayItem, DisplayItemType,
    PaintRecording, PaintRect,
};
use prepaint::{paint_shader_resolver, pre_paint_tree_walk};

pub mod box_decoration_data;
pub mod box_painter_base;
pub mod caret_display_item_client;
pub mod display_item_client_info;
pub mod object_painter;
pub mod paint_auto_dark_mode;
pub mod paint_context;
pub mod paint_info;
pub mod paint_object;
pub mod paint_record_builder;
pub mod painter_registry;
pub mod scoped_paint_state;
pub mod selection_bounds_recorder;
pub mod svg_context_paints;
pub mod text_decoration_pass;

/// The editing state a recording paints (FrameCaret, DragCaret,
/// FrameSelection): Layout's editing paint values, read by the caret and
/// selection painters.
pub use layout::values::CaretPaintState as CaretPosition;
pub use layout::values::EditingPaintState;

pub use display_item_client_info::FragmentDisplayItemClientInfo;
pub use paint_context::{ObjectPaintChunkProperties, PaintContext};
pub use paint_info::PaintInfo;
pub use paint_object::PaintObject;
pub use painter_registry::PainterRegistry;

/// ComputedStyle::VisitedDependentColor for the color longhands painters
/// read from `PaintObject::Style()` (core/style/computed_style.cc:2509-2563).
pub use layout_style_paint::visited_dependent_color;

/// The paint values painters name together (the former
/// `paint_record::paint_engine` topic).
pub mod paint_engine {
    pub use crate::{CaretPosition, EditingPaintState};
    pub use paint_artifact::{
        CaretGeometry, DecorationPaintPass, DisplayItem, DisplayItemType, DisplayMaskLayer,
        ForeignLayer, ForeignLayerDisplayItemData, ForeignLayerSize, PaintChunkBackgroundColorInfo,
        PaintHitTestData, PaintHitTestOpaqueness, PaintPhase, PaintRect, RasterEffectOutset,
        RecordedDisplayItem, RecordedDisplayItemKind, ResolveDocumentImageContainerKey,
        ScrollbarDisplayItemData,
    };
}
