#![allow(non_snake_case)]

//! Immutable PaintArtifact publication helpers (the former `paint_commit`
//! package, folded into the facade).
//!
//! Commit receives completed values, freezes them behind `Arc`, and derives
//! client receipts. It never walks layout or records paint operations. It
//! also builds the cc::PaintRecord a published recording or one of its
//! DrawingDisplayItems hands cc (`paint_artifact` names no cc package).

use std::{collections::HashSet, sync::Arc};

use image_resource::downcast_document_paint_record;
use paint_artifact::artifact_access;
use paint_artifact::display_item_id::DisplayItemId;
use paint_artifact::{PaintRecording, RecordedDisplayItem};

pub use paint_artifact::{
    ImageDependencyIndex, ImagePaintDependency, PaintCompositorViewport,
    PaintCompositorViewportMode, ResourceMutation, ResourceMutationResult,
};

/// Completed recording value as exposed across the Paint package boundary.
/// Only this commit module gives the mutable recording its published name.
pub type PaintArtifact = PaintRecording;

/// The cc::PaintRecord over a whole recording: its shared ops, resource
/// catalog and resource-revision sidecar (no copy).
/// Source: cc/paint/paint_record.h; svg_image.cc PaintRecordForCurrentFrame.
/// Drawings moved in from the cache keep their own record allocations; only
/// then is the whole recording's replay stream assembled (Chromium builds a
/// new PaintRecord over the artifact here too, paint_artifact.cc
/// GetPaintRecord).
pub fn PaintRecordForArtifact(artifact: &Arc<PaintRecording>) -> cc_paint::PaintRecord {
    let access = artifact_access();
    let ops = match artifact.ReplayOps(&access) {
        std::borrow::Cow::Borrowed(_) => Arc::clone(&artifact.items),
        std::borrow::Cow::Owned(ops) => Arc::new(ops),
    };
    let len = ops.len();
    cc_paint::PaintRecord::new(
        ops,
        artifact.resources.clone(),
        Arc::clone(&artifact.image_content_revisions),
        0..len,
    )
    .expect("a recording covers its own ops")
}

/// The cc::PaintRecord of one DrawingDisplayItem: its op range of the shared
/// recording. None when the item's range is outside the recording.
pub fn PaintRecordForItem(
    artifact: &Arc<PaintRecording>,
    item: &RecordedDisplayItem,
) -> Option<cc_paint::PaintRecord> {
    let (ops, range) = item.RecordOwner(artifact);
    cc_paint::PaintRecord::new(
        Arc::clone(ops),
        artifact.resources.clone(),
        Arc::clone(&artifact.image_content_revisions),
        range,
    )
}

/// Concrete immutable record emitted by document_image: the cc PaintRecord
/// raster and image decode replay, with the producing recording kept as its
/// opaque owner. It contains no retained DOM, layout engine or timeline.
pub type DocumentPaintArtifactRecord = cc_paint::DocumentImagePaintRecord;

pub fn NewDocumentPaintArtifactRecord(
    artifact: Arc<PaintRecording>,
    intrinsic_size: image_resource::IntrinsicSize,
    record_size: image_resource::IntrinsicSize,
    container_key: image_resource::ContainerKey,
) -> DocumentPaintArtifactRecord {
    cc_paint::DocumentImagePaintRecord {
        record: PaintRecordForArtifact(&artifact),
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
                    image_resource::PaintImageContent::Bitmap(_) => false,
                })
        })
    }
}

/// One completed PaintEngine publication. The artifact is immutable behind
/// `Arc`; the client receipt is opaque and can only be consumed through
/// Layout's commit interface. Neither value contains a copied fragment tree.
#[derive(Clone)]
pub struct PaintOutput {
    artifact: Arc<PaintArtifact>,
    layout_commit: layout::result::PaintClientCommit,
}

impl PaintOutput {
    pub fn new(
        artifact: Arc<PaintArtifact>,
        layout_commit: layout::result::PaintClientCommit,
    ) -> Self {
        Self {
            artifact,
            layout_commit,
        }
    }
}

impl layout::result::PaintCommitOutput for PaintOutput {
    type Artifact = Arc<PaintArtifact>;

    fn IntoLayoutCommit(
        self,
    ) -> (
        Self::Artifact,
        layout::result::PaintClientCommit,
    ) {
        (self.artifact, self.layout_commit)
    }
}

/// Seal metadata derived from completed record and chunk streams, then assign
/// the immutable recording identity. This is the commit-stage hot path.
pub fn FinalizeArtifact(recording: &mut PaintRecording) {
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintCommitMetrics {
    pub clients: usize,
    pub recording_revision: u64,
}

#[inline]
pub fn CommitArtifact(recording: PaintRecording) -> Arc<PaintArtifact> {
    Arc::new(recording)
}

pub fn CollectClientIds(
    display_items: impl IntoIterator<Item = DisplayItemId>,
    chunks: impl IntoIterator<Item = DisplayItemId>,
) -> HashSet<u64> {
    display_items
        .into_iter()
        .chain(chunks)
        .map(|id| id.client_id)
        .collect()
}
