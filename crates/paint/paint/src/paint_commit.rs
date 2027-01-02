#![allow(non_snake_case)]

//! Immutable PaintArtifact publication helpers (the former `paint_commit`
//! package, folded into the facade).
//!
//! Commit receives completed values, freezes them behind `Arc`, and derives
//! client receipts. It never walks layout or records paint operations. It
//! also builds the cc::PaintRecord a published recording or one of its
//! DrawingDisplayItems hands cc (`paint_artifact` names no cc package).

use std::sync::Arc;

use image_resource::downcast_document_paint_record;
use paint_artifact::artifact_access;
use paint_artifact::PaintRecording;

pub use paint_artifact::{
    ImageDependencyIndex, ImagePaintDependency, PaintCompositorViewport,
    PaintCompositorViewportMode, ResourceMutation, ResourceMutationResult,
};

/// Completed recording value as exposed across the Paint package boundary.
/// Only this commit module gives the mutable recording its published name.
pub type PaintArtifact = PaintRecording;

/// PaintArtifact::GetPaintRecord(replay_state) (paint_artifact.cc): the
/// cc::PaintRecord of the whole recording in `replay_state`, built by
/// converting every chunk from its own property state
/// (PaintChunksToCcLayer::Convert, paint_chunks_to_cc_layer.cc:1240-1247)
/// and drawing each DrawingDisplayItem's own record (cached drawings keep
/// their record allocations). The record shares the recording's resource
/// catalog and resource-revision sidecar.
/// Source: cc/paint/paint_record.h; svg_image.cc PaintRecordForCurrentFrame.
pub fn PaintRecordForArtifact(
    artifact: &Arc<PaintRecording>,
    replay_state: &paint_artifact::paint_property_tree::PropertyTreeState,
) -> cc_paint::PaintRecord {
    let ops = paint_chunk_conversion::artifact_record::GetPaintRecordOps(artifact, replay_state);
    CanvasRecordBuilder::WithOps(artifact, ops).Finish()
}

/// Draw the entire root picture on a clipped canvas. The clip is in
/// destination coordinates, outside the picture's own property tree.
/// Source: printing/metafile_skia.cc:132-193 (StartPage / FinishPage).
pub fn PaintRecordForCanvas(
    artifact: &Arc<PaintRecording>,
    clip: paint_artifact::PaintRect,
    transform: foundation::TransformMatrix,
) -> cc_paint::PaintRecord {
    CanvasRecordBuilder::new(artifact, clip, transform).Finish()
}

/// Draw successive root pictures into one record. Convert each picture
/// while its property nodes are still current. Keep the first op buffer
/// for its allocator, the common resource catalog and the revisions.
pub struct CanvasRecordBuilder {
    items: Arc<paint_artifact::DisplayItemBuffer>,
    resources: Option<Arc<paint_input_types::PaintResources>>,
    revisions: Arc<Vec<Vec<(u64, u64)>>>,
    ops: Vec<paint_artifact::DisplayItem>,
}

impl CanvasRecordBuilder {
    pub fn new(
        artifact: &Arc<PaintRecording>,
        clip: paint_artifact::PaintRect,
        transform: foundation::TransformMatrix,
    ) -> Self {
        let mut ops = Vec::with_capacity(artifact.items.len() + 4);
        DrawPicture(artifact, clip, transform, &mut ops);
        Self::WithOps(artifact, ops)
    }

    fn WithOps(artifact: &PaintRecording, ops: Vec<paint_artifact::DisplayItem>) -> Self {
        Self {
            items: artifact.items.clone(),
            resources: artifact.resources.clone(),
            revisions: artifact.image_content_revisions.clone(),
            ops,
        }
    }

    /// A cc record has one immutable catalog. A frame tree may publish
    /// separate equivalent merged catalogs. Reject a different snapshot
    /// before appending any of its ops.
    #[must_use]
    pub fn Draw(
        &mut self,
        artifact: Arc<PaintRecording>,
        clip: paint_artifact::PaintRect,
        transform: foundation::TransformMatrix,
    ) -> bool {
        if !matches!((&self.resources, &artifact.resources), (Some(a), Some(b)) if Arc::ptr_eq(a, b))
            && self.resources != artifact.resources
        {
            return false;
        }
        DrawPicture(&artifact, clip, transform, &mut self.ops);
        let revisions = match Arc::try_unwrap(artifact) {
            Ok(recording) => recording.image_content_revisions,
            Err(shared) => shared.image_content_revisions.clone(),
        };
        Arc::make_mut(&mut self.revisions).extend(Arc::unwrap_or_clone(revisions));
        true
    }

    pub fn Finish(self) -> cc_paint::PaintRecord {
        let len = self.ops.len();
        cc_paint::PaintRecord::new(
            Arc::new(self.items.adopt(self.ops)),
            self.resources,
            self.revisions,
            0..len,
        )
        .expect("a canvas covers its own ops")
    }
}

fn DrawPicture(
    artifact: &Arc<PaintRecording>,
    clip: paint_artifact::PaintRect,
    transform: foundation::TransformMatrix,
    ops: &mut Vec<paint_artifact::DisplayItem>,
) {
    use paint_artifact::{paint_property_tree::PropertyTreeState, DisplayItem, PaintOpType};

    ops.push(DisplayItem { r#type: PaintOpType::kSave, ..Default::default() });
    ops.push(DisplayItem {
        r#type: PaintOpType::kClipRect,
        rect: clip,
        antialias: false,
        ..Default::default()
    });
    ops.push(DisplayItem { r#type: PaintOpType::kConcat, transform, ..Default::default() });
    PropertyTreeState::WithRoot(|root| {
        paint_chunk_conversion::artifact_record::AppendPaintRecordOps(artifact, root, ops);
    });
    ops.push(DisplayItem { r#type: PaintOpType::kRestore, ..Default::default() });
}

/// The cc::PaintRecord of one DrawingDisplayItem: its op range of the shared
/// recording. Defined with PaintChunksToCcLayer's drawing half, which draws
/// each item through it.
pub use paint_chunk_conversion::PaintRecordForItem;

/// Concrete immutable record emitted by document_image: the cc PaintRecord
/// raster and image decode replay, with the producing recording kept as its
/// opaque owner. It contains no retained DOM, layout engine or timeline.
pub type DocumentPaintArtifactRecord = cc_paint::DocumentImagePaintRecord;

/// SVGImage::PaintRecordForCurrentFrame / DrawForContainer: the image
/// document's artifact recorded by PaintRecordBuilder::EndRecording(), whose
/// default replay state is PropertyTreeState::Root()
/// (paint_record_builder.cc, property_tree_state.h:275-280).
pub fn NewDocumentPaintArtifactRecord(
    artifact: Arc<PaintRecording>,
    intrinsic_size: image_resource::IntrinsicSize,
    record_size: image_resource::IntrinsicSize,
    container_key: image_resource::ContainerKey,
) -> DocumentPaintArtifactRecord {
    let record = paint_artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        PaintRecordForArtifact(&artifact, root)
    });
    cc_paint::DocumentImagePaintRecord {
        record,
        intrinsic_size,
        record_size,
        container_key,
        producer: artifact,
    }
}

/// The producing recording of a document image record.
pub fn DocumentRecordArtifact(record: &DocumentPaintArtifactRecord) -> Option<&PaintRecording> {
    record.producer.downcast_ref::<PaintRecording>()
}

/// Whether a published artifact carries the exact document image records it
/// names (the record type is the cc::PaintRecord-backed
/// `DocumentPaintArtifactRecord`, so the check lives beside it).
pub trait DocumentImageContainerRecords {
    /// Whether this immutable artifact carries the exact source document
    /// record named by every display item. A newer Page catalog cannot certify
    /// an older artifact snapshot.
    fn HasExactDocumentImageContainerRecords(&self) -> bool;
}

impl DocumentImageContainerRecords for PaintRecording {
    fn HasExactDocumentImageContainerRecords(&self) -> bool {
        let requirements = self.DocumentImageContainerRequirements();
        let Some(resources) = self.resources.as_ref() else {
            return requirements.is_empty();
        };
        requirements.iter().all(|(resource_id, container)| {
            resources
                .images
                .iter()
                .find(|image| image.id == *resource_id)
                .is_some_and(|image| match &image.content {
                    image_resource::PaintImageContent::Document(content) => content
                        .exact_record_for(container)
                        .and_then(|record| {
                            downcast_document_paint_record::<DocumentPaintArtifactRecord>(record)
                        })
                        .is_some(),
                    image_resource::PaintImageContent::Bitmap(_)
                    | image_resource::PaintImageContent::Generated(_) => false,
                })
        })
    }
}

/// One completed PaintEngine publication: the committed artifact, shared
/// with PaintController's persistent data behind `Arc`. The clients it names
/// were validated by Paint's own commit; nothing is handed back to Layout.
#[derive(Clone)]
pub struct PaintOutput {
    artifact: Arc<PaintArtifact>,
}

impl PaintOutput {
    pub fn new(artifact: Arc<PaintArtifact>) -> Self {
        Self { artifact }
    }

    /// The committed artifact, for the embedder's post-commit inspection
    /// (use counters, document-image records).
    pub fn Artifact(&self) -> &Arc<PaintArtifact> {
        &self.artifact
    }

    pub fn IntoArtifact(self) -> Arc<PaintArtifact> {
        self.artifact
    }
}

/// Seal metadata derived from completed record and chunk streams, then assign
/// the immutable recording identity. This is the commit-stage hot path.
/// Only fresh recordings enter here. Retained headers share this metadata
/// and keep the recording identity used by RasterInvalidator.
pub(super) fn CommitArtifact(mut recording: PaintRecording) -> Arc<PaintArtifact> {
    let _trace = browser_tracing::span("paint_commit", "PaintCommit.BuildMetadata");
    let image_dependencies = {
        let access = artifact_access();
        ImageDependencyIndex::build(
            &recording.items,
            recording.display_items.get(&access),
            recording.chunks.get(&access),
        )
    };
    recording.image_dependencies = Arc::new(image_dependencies);
    recording.RefreshImageContentRevisions();
    recording.recording_revision = foundation::NewUniqueObjectId();
    Arc::new(recording)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintCommitMetrics {
    pub clients: usize,
    pub recording_revision: u64,
}
