//! Raster entry points over a Paint publication. Raster replays recordings
//! (ops plus the resources they sample); the PaintArtifact that holds them
//! is a Paint value the assembly may name, so the projection lives here.

use std::sync::Arc;

use paint::artifact::{DocumentPaintArtifactRecord, PaintArtifact};

/// SVGImage::PaintRecordForCurrentFrame: the record of an SVG image's
/// current-frame artifact.
pub(crate) fn DocumentPaintRecord(
    record: &DocumentPaintArtifactRecord,
) -> raster::DocumentPaintRecord<'_> {
    raster::DocumentPaintRecord {
        ops: record.record.ops(),
        resources: record.record.resources().map(|resources| &**resources),
        record_size: record.record_size,
    }
}

/// PaintArtifact::GetPaintRecord(PropertyTreeState::Root()): the whole
/// publication converted from its chunk states into the root state, as an
/// inspection raster replays it. Cloning a published recording shares its
/// backing.
fn RootPaintRecord(artifact: &PaintArtifact) -> cc_paint::PaintRecord {
    SharedRootPaintRecord(&Arc::new(artifact.clone()))
}

pub(crate) fn SharedRootPaintRecord(artifact: &Arc<PaintArtifact>) -> cc_paint::PaintRecord {
    paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        paint::artifact::PaintRecordForArtifact(artifact, root)
    })
}

/// Rasterize a Paint publication onto an opaque white RGBA target.
pub fn RasterizePaintArtifact(artifact: &PaintArtifact, width: u32, height: u32) -> Vec<u8> {
    let record = RootPaintRecord(artifact);
    raster::RasterizePaintOps(record.ops(), record.resources().map(|resources| &**resources), width, height)
}

/// Rasterize a Paint publication onto an opaque white scaled RGBA target.
pub fn RasterizePaintArtifactWithScale(
    artifact: &PaintArtifact,
    width: u32,
    height: u32,
    scale: f64,
) -> Vec<u8> {
    let record = RootPaintRecord(artifact);
    raster::RasterizePaintOpsWithScale(
        record.ops(),
        record.resources().map(|resources| &**resources),
        width,
        height,
        scale,
    )
}

/// Rasterize a Paint publication onto a transparent RGBA target.
pub fn RasterizePaintArtifactTransparent(
    artifact: &PaintArtifact,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let record = RootPaintRecord(artifact);
    raster::RasterizePaintOpsTransparent(record.ops(), record.resources().map(|resources| &**resources), width, height)
}
