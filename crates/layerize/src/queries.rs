//! The borrowed read view of the main compositor half, returned by
//! `LayerizeEngine::Query`. It reads the live engine and copies nothing.
use crate::{
    commit::{
        layerize_family::LayerizeFamily,
        paint::{CpuPaintRecord, CpuPaintValueServices},
    },
    layerize_engine::LayerizeEngine,
};
use std::sync::Arc;

pub struct LayerizeQuery<'a, F: LayerizeFamily> {
    engine: &'a LayerizeEngine<F>,
}

impl<'a, F: LayerizeFamily> LayerizeQuery<'a, F> {
    pub(crate) fn new(engine: &'a LayerizeEngine<F>) -> Self {
        Self { engine }
    }

    /// Whether PAC holds a pushed PaintArtifact (LocalFrameView's
    /// paint_artifact_compositor_ has run Update): a direct PAC property
    /// update is admissible only after that.
    pub fn HasResidentPaintArtifact(&self) -> bool {
        self.engine.HasResidentPaintArtifact()
    }

    /// PaintChunksToCcLayer::Convert over a whole artifact
    /// (third_party/blink/renderer/platform/graphics/compositing/
    /// paint_chunks_to_cc_layer.cc), the document-thread drag-image and
    /// video recording.
    pub fn ConvertPaintArtifactSubsetToRecord(
        &self,
        artifact: Arc<::paint::artifact::PaintArtifact>,
        state: &::paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord<F::Skia> {
        self.engine.ConvertPaintArtifactSubsetToRecord(artifact, state)
    }

    /// The shared cc/paint value capability the impl half's tile, raster and
    /// image-decode owners replay committed records with (carried by
    /// `commit::proxy::ProxyImplInit`).
    pub fn PaintValues(&self) -> Arc<dyn CpuPaintValueServices<F::Skia>> {
        self.engine.PaintValues()
    }
}
