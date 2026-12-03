//! The main-half type traits of the cc layer and Blink compositing
//! translations, implemented for the one concrete commit family
//! (`MainFamily`, over the `SkRegion` Skia value backend). Moved from
//! compositor/src/runtime/{picture_types,owner_types}.rs.
//!
//! These impls exist only while the translations they serve are still
//! generic over their type-trait families; each impl goes away with its
//! trait.
use super::paint;
use crate::{
    adapter::paint_chunks_to_cc_layer::PaintChunksTypes,
    commit::{
        commit_family::MainFamily,
        geometry::RRectF,
        paint::NodeId,
        skia_region::SkRegion,
        transform::Transform,
        viz_metadata as metadata,
    },
};
impl PaintChunksTypes for MainFamily {
    type ChunkMapper = paint::CpuGeometryMapper;
    type RoundedRect = RRectF;
    type PaintPath = std::sync::Arc<::paint::artifact::paint_clip_path::PaintClipPath>;
    type ScrollNode = paint::ScrollNode;
    type PaintFlags = paint::CpuPaintFlags<SkRegion>;
    type PaintFilter = paint::CpuPaintFilter;
    type FilterOperations = ::paint::artifact::cc::paint::filter_operations::FilterOperations;
    type HitTestData = ::paint::artifact::PaintHitTestData;
    type RegionCaptureData = Vec<([u64; 2], ::paint::artifact::PaintRect)>;
    type TrackedData = Vec<::paint::artifact::PaintTrackedElementRect>;
    type SelectionData = ::paint::artifact::PaintLayerSelectionData;
    type CaptureId = metadata::RegionCaptureCropId;
    type TrackingFeature = metadata::TrackedElementFeature;
    type TrackedId = [u64; 2];
    type FrameToken = Option<metadata::FrameToken>;
    type PaintRecorder = paint::CpuConversionRecorder;
    type UnderInvalidationPicture = paint::CpuPaintRecord<SkRegion>;
}
