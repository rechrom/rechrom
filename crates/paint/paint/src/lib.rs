//! Public Paint facade.
//!
//! `paint` is the only Paint package other engines depend on (besides the
//! shared roots `paint_artifact`, `paint_shape`, `paint_skia` and
//! `paint_chunk_conversion`, PaintChunksToCcLayer's drawing half). It owns
//! the lifecycle orchestration of `prepaint` → `paint_walk` → the painters
//! (the `paint_painter_{box,inline,table,svg,forms,replaced,mathml}` family
//! crates over `paint_painter_base`, each registering itself into the
//! `PainterRegistry` built once by [`CreatePainterRegistry`]) → recording
//! into `paint_artifact`, and completes and publishes the artifact
//! (`paint_commit`, the former commit package). None of those packages is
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
mod paint_commit;
mod paint_engine;
mod link_highlight_impl;
mod performance;
mod scroll_paint_update;

pub mod mutation;
pub mod queries;

pub(crate) use paint_artifact::display_item_id;
pub(crate) use paint_artifact::PaintController;
pub(crate) use paint_walk::paint_layer_painter;
pub(crate) use prepaint::client_rects;
pub(crate) use prepaint::pre_paint_tree_walk;
pub(crate) use paint_engine::PaintArtifact;

pub use mutation::PaintMutation;
pub use paint_engine::{
    EditingPaintState, LocalFrameViewPaintInput, PaintEngine, PaintLifecycleObserver,
    PaintLifecyclePhase, PaintOutput, PaintUpdateInput, PaintUpdateResult, ScrollCullRectAdmission,
    Until,
};

/// The committed `PaintArtifact` (PaintController's output,
/// paint_controller.h) and the values its readers name.
pub mod artifact {
    pub use crate::paint_commit::DocumentImageContainerRecords;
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
    pub use paint_artifact::{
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
    pub use paint_artifact::geometry_mapper;
    pub use prepaint::pre_paint_tree_walk::PrePaintUpdateStats;
    pub use prepaint::CullRectUpdater;
}

/// Painter families for embedders that supply a restricted document vocabulary.
/// An unregistered entry is a missing capability and retains its named panic.
pub mod registry {
    pub use paint_painter_base::PainterRegistry;

    /// All painter families enabled in this build, in the normal dispatch order.
    pub fn Full() -> PainterRegistry {
        let svg = foundation::WEB_MODULES.svg.map(|_| RegisterSVG as _);
        super::CreatePainterRegistry(svg)
    }

    pub use paint_painter_box::registration::Register as RegisterBox;
    pub use paint_painter_inline::registration::Register as RegisterInline;
    pub use paint_painter_table::registration::Register as RegisterTable;
    pub use paint_painter_svg::registration::Register as RegisterSVG;
    pub use paint_painter_forms::registration::Register as RegisterForms;
    pub use paint_painter_replaced::registration::Register as RegisterReplaced;
    pub use paint_painter_mathml::registration::Register as RegisterMathML;
}

/// The painter table every recording dispatches through: each painter
/// family crate's `registration::Register`, called once in a fixed order
/// (box, inline, table, svg, forms, replaced, mathml), as
/// `layout::CreateLayoutRegistry` registers the Layout algorithms. Each
/// family fills only its own entries, so the order does not change the
/// result; it is fixed so the table is built the same way every time. The
/// PaintEngine builds it at construction.
pub(crate) fn CreatePainterRegistry(
    svg: Option<fn(&mut paint_painter_base::PainterRegistry)>,
) -> paint_painter_base::PainterRegistry {
    let mut registry = paint_painter_base::PainterRegistry::default();
    registry::RegisterBox(&mut registry);
    registry::RegisterInline(&mut registry);
    registry::RegisterTable(&mut registry);
    if let Some(register) = svg {
        register(&mut registry);
    }
    registry::RegisterForms(&mut registry);
    registry::RegisterReplaced(&mut registry);
    registry::RegisterMathML(&mut registry);
    registry
}
