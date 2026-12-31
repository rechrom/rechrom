//! Direct production Paint input values used by the main-thread compositing
//! bindings (PaintArtifactCompositor, PaintChunksToCcLayer, raster
//! invalidation). The impl half keeps only its raster/tiling facets.
//!
//! The input remains the exact `Arc<PaintArtifact>` supplied by Paint. Chunks,
//! semantic items and replay operations are borrowed from their native owners;
//! record values retain an input Arc and a source range, never copied ops.
//!
//! The live paint property node handles, PropertyTreeState, PaintChunkSubset
//! and the GeometryMapper context live in the `paint_chunk_conversion` value
//! root with PaintChunksToCcLayer's drawing half, which Paint also runs; they
//! are re-exported here under their former paths.

use std::{ops::Range, sync::Arc};

pub use paint::artifact::{
    DisplayItem as PaintOp, PaintArtifact, PaintChunk, RecordedDisplayItem as DisplayItem,
    RecordedDisplayItemKind,
};
use paint_artifact::paint_property_tree;
// cc/paint values (PaintRecord, PaintOpBuffer, DisplayItemList facets) are
// commit vocabulary shared with the impl half.
pub use crate::commit::paint::*;
pub use paint_chunk_conversion::property_nodes::{
    read, ClipNode, CompositingReason, CompositingReasons, EffectNode, GeometryMapperContext,
    PaintChunkSubset, PaintChunkSubsetEntry, PaintPropertyChange, PendingUpcastResult,
    PropertyNodeIdentity, PropertyTreeState, ScrollNode, TransformNode,
};
mod artifact_nodes;
pub use artifact_nodes::*;
// The cc-side paint values of the main layer tree (cc::Scrollbar, the
// ForeignLayer cc layer owner, the Skia CPU paint platform).
pub use layerize_commit::runtime::paint::{
    ForeignLayerRef, PaintConfigurationError, SkPictureRecorder, SkiaPaintDiagnostics,
    SkiaPaintPlatform, SkiaPaintValueServices, Scrollbar,
};
pub use layerize_paint::{RasterInvalidationTrackingServices, TrackingBitmap};
mod pending_values;
pub use pending_values::*;
mod validation;
pub use validation::{PaintInputError, ValidateArtifact};
// The raster-invalidation diagnostics backend and the main paint services
// constructor over the Skia CPU paint platform (layerize_commit).
pub use layerize_paint::{
    BindMainPaintServices, NewMainPaintServices, NewMainPaintServicesIn,
    PlatformRasterInvalidationTracking,
};
#[cfg(test)]
mod lowering_tests;
/// Retains the actual producer artifact, including resources and recording basis.
#[derive(Clone)]
pub struct PaintInput {
    artifact: Arc<PaintArtifact>,
}

impl PaintInput {
    pub fn ViewportProperties(&self) -> crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::ViewportProperties {
        let viewport = self
            .artifact
            .compositor_viewport
            .as_ref()
            .expect("validated native viewport");
        match viewport.mode {
            paint::artifact::PaintCompositorViewportMode::SingleLayoutViewport => {
                let outer = viewport
                    .layout_scroll_translation
                    .as_ref()
                    .map(|node| TransformNode::from_arc(node.clone()));
                crate::third_party::blink::renderer::platform::graphics::compositing::paint_artifact_compositor::ViewportProperties{
                    overscroll_elasticity_transform:Some(TransformNode::from_arc(viewport.overscroll_elasticity_transform.clone())),
                    page_scale:Some(TransformNode::from_arc(viewport.page_scale.clone())),
                    inner_scroll_translation:outer.as_ref().map(|_|TransformNode::from_arc(viewport.visual_scroll_translation.clone())),
                    outer_clip:outer.as_ref().map(|_|ClipNode::from_arc(viewport.viewport_clip.clone())),
                    outer_scroll_translation:outer,
                }
            }
        }
    }
    pub fn ScrollTranslationNodes(&self) -> impl Iterator<Item = TransformNode> + '_ {
        self.artifact
            .compositor_viewport
            .as_ref()
            .expect("validated native viewport")
            .scroll_translation_nodes
            .iter()
            .map(|node| TransformNode::from_arc(node.clone()))
    }
    /// LocalFrameView::PushPaintArtifactToCompositor hands the artifact to
    /// PaintArtifactCompositor::Update directly (local_frame_view.cc:3348);
    /// Chromium checks the producer's invariants only with DCHECKs. The
    /// whole-graph walk below is that DCHECK: it runs in debug builds or when
    /// RECHROM_VALIDATE_PAINT_ARTIFACT is set (read once), not per frame in
    /// production.
    pub fn new(artifact: Arc<PaintArtifact>) -> Result<Self, PaintInputError> {
        static VALIDATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if cfg!(debug_assertions)
            || *VALIDATE
                .get_or_init(|| std::env::var_os("RECHROM_VALIDATE_PAINT_ARTIFACT").is_some())
        {
            ValidateArtifact(&artifact)?;
        }
        Ok(Self { artifact })
    }
    pub fn artifact(&self) -> &Arc<PaintArtifact> {
        &self.artifact
    }
    pub fn chunks<'a>(&'a self, access: &'a ::paint::artifact::ArtifactAccess) -> &'a [PaintChunk] {
        self.artifact.chunks.get(access)
    }
    pub fn display_items<'a>(&'a self, access: &'a ::paint::artifact::ArtifactAccess) -> &'a [DisplayItem] {
        self.artifact.display_items.get(access)
    }
    pub fn chunk<'a>(
        &'a self,
        access: &'a ::paint::artifact::ArtifactAccess,
        index: usize,
    ) -> Option<&'a PaintChunk> {
        self.artifact.chunks.get(access).get(index)
    }
    pub fn items_for_chunk<'a>(
        &'a self,
        access: &'a ::paint::artifact::ArtifactAccess,
        index: usize,
    ) -> Option<&'a [DisplayItem]> {
        let chunk = self.chunk(access, index)?;
        self.artifact
            .display_items
            .get(access)
            .get(chunk.begin_index as usize..chunk.end_index as usize)
    }
    pub fn record(&self, index: usize) -> Option<PaintRecord> {
        let access = ::paint::artifact::artifact_access();
        let item = self.artifact.display_items.get(&access).get(index)?;
        paint::artifact::PaintRecordForItem(&self.artifact, item)
    }
}
