//! Synchronous raster services. The cc request and the output borrow end
//! together, before the allocation owner publishes a completion.
#![allow(non_snake_case)]

use cc_raster::ui_resource::{SourceBitmap, UIImageInfo, UISurface};
use gfx::{color_space::RasterColorSpace, geometry::Size};
use std::io;
use viz_common::{
    shared_image_format::SharedImageFormat, transferable_resource::RasterTransferableResource,
};

mod playback;
pub use cc_raster::raster_buffer_provider::{IImageScaler, RasterPlayback};
pub use playback::{
    ContentDisplayItemList, CpuPaintCanvas, IDisplayListEngine, IOpaqueRasterEngine,
    IRasterSourceEngine, OpaqueRasterRects, RasterCanvas, RasterPlaybackParams, SourcePlayback,
};

/// One provider serves cc tiles, UI resources, video and drag images. Sharing
/// its Arc preserves the command-buffer identity across these clients.
// Kept: embedder raster service, impl in raster
pub trait IRasterEngine:
    cc_raster::raster_buffer_provider::CompositorRasterProvider
    + cc_raster::ui_resource::UiRasterServices
    + IDragReplayEngine
    + 'static
{
    fn CreateImmutableVideoTransferableResource(
        &self,
        frame: &image_resource::VideoFrameResource,
    ) -> io::Result<RasterTransferableResource>;
}

/// Play the selected cc source into the unpublished part of a tile.
/// Source: cc/raster/raster_buffer_provider.cc:60-94, PlaybackToMemory.
// Kept: cc::RasterBufferProvider playback target, impl in paint_replay
pub trait ITilePlaybackEngine: Send + Sync {
    fn Raster(&self, request: RasterPlayback<'_, '_>, target: TileTarget<'_>) -> io::Result<()>;
}

/// Source drag records and shaped link text share a Page's typefaces.
/// Source: data_transfer.cc:455-491 and drag_image.cc:225-291.
// Kept: embedder drag image replay, impl in paint_replay
pub trait IDragReplayEngine: Send + Sync {
    fn RasterizeLinkDragImage(
        &self,
        size: (i32, i32),
        scale: f32,
        text: &[((f32, f32), font_engine::embedder::PlainTextPaint)],
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>>;
    fn RasterizeDragImageRecord(
        &self,
        record: &cc_paint::CpuPaintRecord,
        layout_size: (f64, f64),
        paint_offset: (f64, f64),
        scale: f32,
        opacity: f32,
        snapshots: &std::collections::BTreeMap<
            u32,
            canvas::child_paint_record::CanvasSnapshotReplacement,
        >,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>>;
}

/// A source bitmap and both kinds of destination must use the same image
/// representation. The shared-image allocation itself stays with the parent.
// Kept: LayerTreeHostImpl::CreateUIResource drawing service, impl in ui_surface
pub trait IUiSurfaceEngine: Send + Sync {
    fn MakeN32Premul(&self, size: Size) -> UIImageInfo;
    fn NewSourceBitmap<'a>(&self) -> SourceBitmap<'a>;
    fn WrapPixels<'a>(
        &self,
        info: UIImageInfo,
        pixels: &'a mut [u8],
        row_bytes: usize,
    ) -> Option<UISurface<'a>>;
    fn RasterSurface<'a>(&self, info: UIImageInfo) -> Option<UISurface<'a>>;
}

/// An exclusive view, never the allocation or its publication token.
pub struct TileTarget<'a> {
    size: Size,
    format: SharedImageFormat,
    color_space: &'a RasterColorSpace,
    pixels: &'a mut [u8],
}

impl<'a> TileTarget<'a> {
    pub fn new(
        size: Size,
        format: SharedImageFormat,
        color_space: &'a RasterColorSpace,
        pixels: &'a mut [u8],
    ) -> io::Result<Self> {
        if pixels.len() != pixel_len(size)? {
            return Err(io::Error::other(
                "raster storage does not match its allocation metadata",
            ));
        }
        Ok(Self {
            size,
            format,
            color_space,
            pixels,
        })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn format(&self) -> SharedImageFormat {
        self.format
    }

    pub fn color_space(&self) -> &RasterColorSpace {
        self.color_space
    }

    pub fn row_bytes(&self) -> usize {
        self.size.width() as usize * 4
    }

    pub fn into_pixels(self) -> &'a mut [u8] {
        self.pixels
    }
}

/// Checked byte length of tightly packed 32-bit raster pixels.
pub fn pixel_len(size: Size) -> io::Result<usize> {
    if size.width() <= 0 || size.height() <= 0 {
        return Err(io::Error::other("empty raster allocation"));
    }
    (size.width() as usize)
        .checked_mul(size.height() as usize)
        .and_then(|length| length.checked_mul(4))
        .filter(|length| *length <= isize::MAX as usize)
        .ok_or_else(|| io::Error::other("raster allocation overflow"))
}
