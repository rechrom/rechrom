//! The borrowed read view of the main compositor half, returned by
//! `LayerizeEngine::Query`. It reads the live engine and copies nothing.
use crate::{
    commit::{
        paint::{CpuPaintRecord, CpuPaintValueServices},
        skia_region::SkRegion,
    },
    layerize_engine::LayerizeEngine,
};
use std::sync::Arc;

pub struct LayerizeQuery<'a> {
    engine: &'a LayerizeEngine,
}

impl<'a> LayerizeQuery<'a> {
    pub(crate) fn new(engine: &'a LayerizeEngine) -> Self {
        Self { engine }
    }

    /// Whether PAC holds a pushed PaintArtifact (LocalFrameView's
    /// paint_artifact_compositor_ has run Update): a direct PAC property
    /// update is admissible only after that.
    pub fn HasResidentPaintArtifact(&self) -> bool {
        self.engine.HasResidentPaintArtifact()
    }

    /// PaintLayerScrollableArea::ShouldScrollOnMainThread
    /// (paint_layer_scrollable_area.cc:2750-2774). Read the scroll node PAC
    /// installed for this element, including non-composited repaint reasons.
    pub fn ShouldScrollOnMainThread(&self, element: crate::commit::input_types::ElementId) -> bool {
        use crate::cc::layers::layer::MainLayerHostRead;
        !self.HasResidentPaintArtifact()
            || self.engine.Main().property_trees().scroll_tree()
                .FindNodeFromElementId(element)
                .is_none_or(|node| !node.main_thread_repaint_reasons.empty())
    }

    /// PaintChunksToCcLayer::Convert over a whole artifact
    /// (third_party/blink/renderer/platform/graphics/compositing/
    /// paint_chunks_to_cc_layer.cc:1240-1247), the document-thread drag-image and
    /// video recording.
    pub fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<::paint::artifact::PaintArtifact>,
        state: &::paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord {
        self.engine.ConvertPaintArtifactSubsetToRecord(artifact, state)
    }

    /// The shared cc/paint value capability the impl half's tile, raster and
    /// image-decode owners replay committed records with (carried by
    /// `commit::proxy::ProxyImplInit`).
    pub fn PaintValues(&self) -> Arc<dyn CpuPaintValueServices> {
        self.engine.PaintValues()
    }
}
