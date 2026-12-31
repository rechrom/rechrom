//! cc::RasterBuffer and cc::RasterBufferProvider (cc/raster/raster_buffer.h,
//! cc/raster/raster_buffer_provider.h): the injected raster execution and
//! resource interface. It contains no tile selection, task dependency or
//! cancellation algorithm and no Page state. TaskGraphRunner implementations
//! execute the canonical graph/queue protocol; buffer implementations replay
//! the canonical RasterSource selected by cc.
use crate::raster_source::RasterSourceStorage;
use cc_paint::RasterImageProviderRef;
use compositor_tree::geometry::{Rect, Size};
use compositor_values::axis_transform2d::RasterTransform;
use compositor_values::color_space::RasterColorSpace;
use compositor_values::prioritized_tile::ScrollOffsetMap;
use compositor_values::shared_image_format::SharedImageFormat;
use std::io;
use viz_common::shared_image::RasterSharedImage;
use viz_common::ResourceId;

/// The source worker borrows the immutable raster source, resolved transform,
/// image provider and scroll-offset map only for this playback invocation.
/// Neither this envelope nor the backend may retain a compositor owner/context.
// Source: cc/raster/raster_buffer.h RasterBuffer::Playback arguments.
pub struct RasterPlayback<'a, 'image> {
    pub source: &'a RasterSourceStorage,
    pub content_rect: &'a Rect,
    pub invalid_content_rect: &'a Rect,
    pub new_content_id: u64,
    pub raster_transform: &'a RasterTransform,
    pub use_lcd_text: bool,
    pub msaa_sample_count: i32,
    pub visible: bool,
    pub hdr_headroom: f32,
    pub image_provider: &'a mut RasterImageProviderRef<'image>,
    pub raster_inducing_scroll_offsets: &'a ScrollOffsetMap,
}
// Kept: cc::RasterBuffer virtual, impl in raster
pub trait RasterBuffer: Send {
    fn SupportsBackgroundThreadPriority(&self) -> bool;
    fn Playback(&mut self, request: RasterPlayback<'_, '_>) -> io::Result<()>;
}

/// The tile raster buffer the injected raster service returns.
pub type TileRasterBufferValue = dyn RasterBuffer;

/// Resample a decoded image for one cache miss. Both buffers are tightly packed
/// premultiplied N32 pixels. The caller owns the destination and selects the mip
/// dimensions. Implementations must finish writing before returning.
// Kept: cc/tiles/software_image_decode_cache_utils.cc, GenerateScaledImage.
pub trait IImageScaler: Send + Sync {
    fn ScaleImage(
        &self,
        source: &[u8],
        source_size: Size,
        source_rect: Rect,
        target: &mut [u8],
        target_size: Size,
    ) -> io::Result<()>;
}

/// The compositor's injected pixel capability (the production
/// cc::RasterBufferProvider together with the shared-image allocation the
/// ResourcePool asks for).
// Kept: cc::RasterBufferProvider virtual, impl in raster
pub trait CompositorRasterProvider: Send + Sync {
    /// The decode cache may outlive its frame sink. Share only the pixel service.
    fn ImageScaler(&self) -> std::sync::Arc<dyn IImageScaler>;
    fn CreateSharedImage(
        &self,
        // Preferred allocation id supplied by the tile resource owner. The
        // returned image's allocation id is authoritative when this hint is
        // already occupied by another live UI or tile allocation.
        resource: ResourceId,
        size: Size,
        format: &SharedImageFormat,
        color_space: &RasterColorSpace,
    ) -> io::Result<RasterSharedImage>;
    fn AcquireBufferForRaster(
        &self,
        resource: ResourceId,
        size: Size,
        format: &SharedImageFormat,
        resource_content_id: u64,
        previous_content_id: u64,
    ) -> io::Result<Box<TileRasterBufferValue>>;
    fn CanPartialRasterIntoProvidedResource(&self) -> bool;
    fn NotifyWorkSubmitted(&self);
    fn Shutdown(&self) -> io::Result<()>;
}
