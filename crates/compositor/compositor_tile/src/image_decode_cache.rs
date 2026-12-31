//! Decode task references and scoped raster leases (cc/tiles/image_decode_cache.h).
use crate::{tile_manager_completion::RasterCompletion, tile_manager_services::ImageTracingInfo};
use compositor_raster::tile_task::TileTaskRef;
use std::sync::Arc;

pub type ImageDecodeCache = Arc<dyn IImageDecodeCache>;

// Source: cc/tiles/image_decode_cache.h TaskResult.
pub struct ImageTaskResult {
    pub task: Option<TileTaskRef<RasterCompletion>>,
    pub need_unref: bool,
    pub is_at_raster_decode: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageDecodeResult {
    Success,
    DecodeNotRequired,
    Failure,
}

/// A frame sink shares its cache with the image controller and raster tasks.
// Kept: cc::ImageDecodeCache (cc/tiles/image_decode_cache.h).
pub trait IImageDecodeCache: Send + Sync {
    fn ClearCache(&self);
    fn SetShouldAggressivelyFreeResources(&self, aggressive: bool);
    fn GetTaskForImageAndRef(
        &self,
        image: &cc_paint::CpuDrawImage,
        tracing: ImageTracingInfo,
    ) -> ImageTaskResult;
    fn UnrefImage(&self, image: &cc_paint::CpuDrawImage);
    fn ReduceCacheUsage(&self);
    fn RecordCacheStats(&self);
    fn MaximumMemoryLimitBytes(&self) -> usize;
    fn QueueImageDecode(
        &self,
        image: cc_paint::CpuDrawImage,
        speculative: bool,
        completion: Box<dyn FnOnce(u64, ImageDecodeResult) + Send>,
    ) -> u64;
    fn UnlockImageDecode(&self, request: u64);
    fn ExternalDependencyCompletedForTask(&self, task: TileTaskRef<RasterCompletion>);
    fn FlushDecodeTasks(&self);
    /// Source playback lookup. The cache applies the draw's actual frame,
    /// scale and target color parameters and returns a scoped lease retaining
    /// decoded pixels (or the source record) for the duration of playback.
    fn GetRasterContent(
        &self,
        image: &cc_paint::CpuDrawImage,
        use_gpu_raster_mode: bool,
    ) -> cc_paint::CpuScopedRasterResult;
}
