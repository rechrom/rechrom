//! Immutable recording/raster metadata products. Playback and pixel allocation
//! remain injected raster capabilities; this module owns no renderer or cache.
//! RecordingSource (main) creates the RasterSource that the impl tiling reads,
//! so these values are commit vocabulary; impl-only facets of them are
//! implemented in the compositor (runtime/paint/picture.rs).
use super::CpuPaintRecord;
use crate::{
    commit::{geometry::Rect, skia_region::SkRegion},
};


/// The finished SkPicture of a PictureLayer / SolidColorLayer recording.
pub struct Picture {
    pub record: CpuPaintRecord<SkRegion>,
    pub bounds: Rect,
}
// cc::RasterSource is a cc/raster value (cc_raster), read by the impl tilings
// and the raster service.
pub use cc_raster::raster_source::{RasterDebugName, RasterSourceStorage};
