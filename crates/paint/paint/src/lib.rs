//! Public Paint facade.
//!
//! `paint` is the only Paint package other engines depend on (besides the
//! shared roots `paint_artifact`, `paint_shape`, `paint_skia` and
//! `paint_chunk_conversion`, PaintChunksToCcLayer's drawing half). It owns
//! the lifecycle orchestration of `prepaint` → `paint_walk` → the painters
//! (the `paint_painter_{box,inline,text,table,svg,forms,replaced,mathml}` family
//! crates over `paint_painter_base`, each registering itself into the
//! `PainterRegistry` built once by [`registry::Full`]) → recording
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
mod pre_paint_engine;
mod link_highlight_impl;
mod performance;
mod scroll_paint_update;

pub mod mutation;
pub mod queries;

pub(crate) use paint_artifact::display_item_id;
pub(crate) use paint_artifact::PaintController;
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
    pub use crate::paint_commit::{CanvasRecordBuilder, DocumentImageContainerRecords, PaintRecordForCanvas};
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
}

/// Painter families for embedders that supply a restricted document vocabulary.
/// Required families fail by name if reached without an instance. SVG is optional.
pub mod registry {
    pub use crate::pre_paint_engine::{IPrePaintEngine, PrePaintEngine};
    pub use paint_walk::paint_layer_painter::{IPaintLayerPainter, PaintLayerPainter};
    pub use paint_artifact::paint_flags::{PaintFlag, PaintFlags};
    pub use crate::pre_paint_engine::{LocalFrameRoots, PaintFragmentCursor, PaintResult};
    pub use paint_painter_base::painter_registry::{
        BackgroundBleedAvoidance, BoxDecorationData, DisplayItemIdType, IBoxPainter,
        IFormsPainter, IInlinePainter, IMathMLPainter, IReplacedPainter, ISVGPainter,
        ITablePainter, ITextPainter, NodeKind, PaintContext, PaintInfo, PaintObject, PaintPhase, PaintRect,
        PainterRegistry,
    };
    pub mod pre_paint {
        pub use crate::pre_paint_engine::*;
    }
    /// Default assembly. Restricted hosts construct their own PainterRegistry.
    pub fn Full() -> PainterRegistry {
        let mut registry = PainterRegistry::default();
        RegisterBox(&mut registry);
        RegisterInline(&mut registry);
        RegisterText(&mut registry);
        RegisterTable(&mut registry);
        if foundation::WEB_MODULES.svg.is_some() {
            RegisterSVG(&mut registry);
        }
        RegisterForms(&mut registry);
        RegisterReplaced(&mut registry);
        RegisterMathML(&mut registry);
        registry
    }

    pub use paint_painter_box::registration::Register as RegisterBox;
    pub use paint_painter_forms::registration::Register as RegisterForms;
    pub use paint_painter_inline::registration::Register as RegisterInline;
    pub use paint_painter_mathml::registration::Register as RegisterMathML;
    pub use paint_painter_replaced::registration::Register as RegisterReplaced;
    pub use paint_painter_svg::registration::Register as RegisterSVG;
    pub use paint_painter_table::registration::Register as RegisterTable;
    pub use paint_painter_text::registration::Register as RegisterText;
}
