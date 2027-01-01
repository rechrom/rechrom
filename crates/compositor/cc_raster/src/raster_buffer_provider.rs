//! cc::RasterBuffer playback values and the scaler retained by the decode
//! cache. The shared raster_contracts package defines the writer and requests.
use crate::raster_source::RasterSourceStorage;
use cc_paint::RasterImageProviderRef;
use compositor_tree::geometry::{Rect, Size};
use compositor_values::axis_transform2d::RasterTransform;
use compositor_values::prioritized_tile::ScrollOffsetMap;
use std::io;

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
