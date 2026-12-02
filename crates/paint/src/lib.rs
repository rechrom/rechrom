//! Public Paint facade.
//!
//! `paint` is the only Paint package other engines depend on (besides the
//! shared roots `paint_model` and `paint_skia`). It owns the lifecycle
//! orchestration of `prepaint` → `paint_walk` → `paint_reuse` →
//! `paint_record` → `paint_chunk` → `paint_commit`; none of those packages is
//! re-exported whole.
//!
//! # Module scheme
//!
//! | Module | Contents |
//! |---|---|
//! | crate root | the doors: [`PaintEngine`] (`Apply`, `Update`, `Artifact`, `Query`), [`PaintMutation`], [`PaintUpdateInput`], [`Until`], [`PaintUpdateResult`], [`PaintOutput`], [`LocalFrameViewPaintInput`], [`PaintLifecycleObserver`], [`PaintLifecyclePhase`], [`EditingPaintState`] |
//! | [`mutation`] | `PaintMutation` and the values its variants carry |
//! | [`artifact`] | the committed `PaintArtifact` and everything its readers (Layerize, Page, document images) name: chunks, display items, records, property-tree modules, composited-animation values |
//! | [`queries`] | Interaction's borrowed hit-test view `PaintQuery` and its values |
//! | `testing` | hidden: Paint internals for `#[cfg(test)]` code and integration tests only |

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

// Dead translated slices kept with their owning sources until a caller
// connects them.
#[allow(dead_code)]
mod layout_object_counter;
#[allow(dead_code)]
mod paint_event;
#[allow(dead_code)]
mod paint_timing;
mod paint_engine;
mod performance;

pub mod mutation;
pub mod queries;

pub(crate) use paint_commit::scroll_paint_update;
pub(crate) use paint_model::display_item_id;
pub(crate) use paint_record::PaintController;
pub(crate) use paint_walk::paint_layer_painter;
pub(crate) use prepaint::client_rects;
pub(crate) use prepaint::pre_paint_tree_walk;
pub(crate) use paint_engine::PaintArtifact;

pub use mutation::PaintMutation;
pub use paint_engine::{
    EditingPaintState, LocalFrameViewPaintInput, PaintEngine, PaintLifecycleObserver,
    PaintLifecyclePhase, PaintOutput, PaintUpdateInput, PaintUpdateResult, Until,
};

/// The committed `PaintArtifact` (PaintController's output,
/// paint_controller.h) and the values its readers name.
pub mod artifact {
    pub use crate::paint_engine::drag_image;
    pub use crate::paint_engine::{
        artifact_access, downcast_document_paint_record, ArtifactAccess, ArtifactAccessScope,
        CaretGeometry, CaretPosition, CompositedAnimationPropertyUpdate, DecorationPaintPass,
        DisplayItem, DisplayItemType, DocumentPaintArtifactRecord, DocumentRecordArtifact,
        ForeignLayer, ForeignLayerSize, ImageMetadataUnavailable, NewDocumentPaintArtifactRecord,
        PaintArtifact, PaintChunk, PaintChunkBackgroundColorInfo, PaintChunkCompositorData,
        PaintChunkId, PaintChunks, PaintCompositorViewport, PaintCompositorViewportMode,
        PaintFrameToken, PaintHitTestData, PaintHitTestOpaqueness, PaintImageContent,
        PaintLayerSelectionData, PaintRecordForArtifact, PaintRecordForItem, PaintRect,
        PaintRegionCaptureData, PaintResources, PaintSelectionBound, PaintSelectionBoundType,
        PaintTrackedElementRect, PaintTrackedElementRects, PaintTrackedElementRelativeRect,
        PaintTrackedElementSubRect, PaintTrackedElementSubRectType, RasterEffectOutset,
        RecordedDisplayItem, RecordedDisplayItemKind, ScrollbarDisplayItemData,
    };
    pub use paint_model::{
        cc, display_item_id, paint_clip_path, paint_property_tree, property_cell,
        property_node_geometry,
    };
    pub use prepaint::{CompositedAnimationProperty, CompositedAnimationPropertyBinding};
}

/// Paint internals for `#[cfg(test)]` code and integration tests only.
#[doc(hidden)]
pub mod testing {
    pub use crate::paint_engine::FragmentClientRectsByNode;
    pub use crate::performance::PaintPerformanceSnapshot;
    pub use paint_model::geometry_mapper;
    pub use prepaint::pre_paint_tree_walk::PrePaintUpdateStats;
    pub use prepaint::CullRectUpdater;
}
