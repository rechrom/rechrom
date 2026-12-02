//! The initial static block slice of //src/paint. Unsupported paint features
//! fail explicitly until their source painters are translated.
//!
//! The facade over the Paint packages: `prepaint` (PrePaint), `paint_walk`
//! (PaintLayerPainter), `paint_painter_base` (core/paint painter
//! infrastructure and the PainterRegistry), `paint_painters` (the painter
//! families) and `paint_artifact` (platform/graphics/paint). It builds the
//! PainterRegistry once (`CreatePainterRegistry`), runs the lifecycle and
//! publishes the artifact (`paint_commit`, the former commit package).

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

pub use paint_artifact::paint_chunker;
pub use paint_artifact::display_item_id;
pub use paint_artifact::paint_clip_path;
pub use paint_shape::path_hit_test;
pub use paint_shape::basic_shape_path;
pub use paint_artifact::contoured_rect;
pub use prepaint::contoured_border_geometry;
pub use paint_artifact::{geometry_mapper, geometry_mapper_source};
pub use prepaint::background_geometry;
pub(crate) use prepaint::client_rects;
pub mod layout_object_counter;
pub mod mutation;
pub mod paint_commit;
pub mod paint_engine;
pub mod paint_event;
pub mod paint_timing;
pub(crate) use paint_walk::paint_layer_painter;
pub mod performance;
pub mod scroll_paint_update;
pub use prepaint::paint_order;
pub use paint_artifact::paint_property_tree;
pub use paint_artifact::property_cell;
pub use paint_artifact::property_filter_operations;
pub use paint_artifact::svg_filter_geometry;
pub use paint_artifact::{
    PaintCompositorViewport, PaintCompositorViewportMode, PaintVisualViewportState,
};
pub(crate) use prepaint::pre_paint_tree_walk;
pub use prepaint::{clip_path_clipper, resident_hit_test, resident_layer_clipper};

pub use layout_object_counter::LayoutObjectCounter;
pub use paint_engine::PaintRect;
pub use paint_engine::{artifact_access, ArtifactAccess, ArtifactAccessScope};
pub use paint_engine::{
    CompositedAnimationPropertyUpdate, ForeignLayer, LocalFrameViewPaintInput, PaintArtifact,
    PaintLayerQueries, PaintLifecycle, PaintPropertyUpdates, PaintEngine, PaintUpdateInput,
    PaintUpdateResult, Until,
};
pub use mutation::PaintMutation;
pub use paint_commit::DocumentImageContainerRecords;
pub use paint_event::PaintEvent;
pub use performance::PaintPerformanceSnapshot;

pub use paint_artifact::cc;
pub use paint_artifact::property_node_geometry;
pub use paint_painter_base::paint_auto_dark_mode;
pub use paint_artifact::{PaintController, PaintControllerPersistentData};
pub use prepaint::{
    BlockPaintInvalidator, BoxPaintInvalidator, CompositedAnimationProperty,
    CompositedAnimationPropertyBinding, CompositingReasonFinder, CullRectUpdater,
    ObjectPaintInvalidator, PaintInvalidator, PaintInvalidatorContext, TableCellPaintInvalidator,
};

/// Selected DecorationLinePainter pure source value dependency.
pub use paint_artifact::wavy_geometry;

pub use paint_engine::drag_image;

/// The painter table every recording dispatches through: each painter
/// crate's `registration::Register`, called once in a fixed order (as
/// `layout::CreateLayoutRegistry` registers the Layout algorithms). The
/// PaintEngine builds it at construction.
pub fn CreatePainterRegistry() -> paint_painter_base::PainterRegistry {
    let mut registry = paint_painter_base::PainterRegistry::default();
    paint_painters::registration::Register(&mut registry);
    registry
}
