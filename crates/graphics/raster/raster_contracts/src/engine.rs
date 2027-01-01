//! The selected engine receives every draw, including cc worker playback.
//! A tile writer lives across acquisition and playback. Its playback inputs
//! and the UI surface's pixels only live for the caller's borrow.
use crate::{
    DocumentPaintRecord, DragImageSource, DragRecord, DragSnapshots, DragText, IImageDragEngine,
};
use cc_raster::{
    raster_buffer_provider::{IImageScaler, RasterPlayback},
    ui_resource::{HostUISharedImageUsage, SourceBitmap, UIImageInfo, UISurface},
};
use gfx::{color_space::RasterColorSpace, geometry::Size};
use image_resource::{ImmutableImageBitmap, PaintImage, VideoFrameResource};
use std::{io, sync::Arc};
use viz_common::{
    shared_image::RasterSharedImage, shared_image_format::SharedImageFormat,
    transferable_resource::RasterTransferableResource, ResourceId,
};

// Kept: embedder raster service, impl in raster
pub trait IRasterEngine: Send + Sync + 'static {
    fn Raster<'a>(&self, request: RasterRequest<'a, '_>) -> io::Result<RasterOutput<'a>>;
    fn Query(&self) -> &dyn RasterQueries;

    fn CreateImmutableVideoTransferableResource(
        &self,
        frame: &VideoFrameResource,
    ) -> io::Result<RasterTransferableResource>;
}

// Kept: embedder queries for cc, resource clients and DataTransfer, impl in raster
pub trait RasterQueries {
    fn ImageScaler(&self) -> Arc<dyn IImageScaler>;
    fn CanPartialRasterIntoProvidedResource(&self) -> bool;
    fn IsResourceReadyToDraw(&self, id: ResourceId) -> bool;
    fn ImageDrag(&self) -> Arc<dyn IImageDragEngine>;
}

/// A reservation owns unpublished storage. The selected engine supplies
/// its playback component when cc runs the worker task. Dropping an unused
/// reservation restores the previous publication.
// Kept: cc::RasterBuffer virtual, impl in raster
pub trait RasterBuffer: Send {
    fn SupportsBackgroundThreadPriority(&self) -> bool;
    fn Playback(
        &mut self,
        engine: &dyn crate::ITilePlaybackEngine,
        request: RasterPlayback<'_, '_>,
    ) -> io::Result<()>;
}

/// Borrow inputs until the draw completes. Resize consumes the detached
/// bitmap so a no-op can return its original pixel storage.
pub enum RasterRequest<'a, 'image> {
    /// ResourcePool's id is a hint. Use the resulting allocation's actual id.
    AllocateTile {
        resource: ResourceId,
        size: Size,
        format: &'a SharedImageFormat,
        color: &'a RasterColorSpace,
    },
    AcquireTile {
        resource: ResourceId,
        size: Size,
        format: &'a SharedImageFormat,
        resource_content_id: u64,
        previous_content_id: u64,
    },
    Tile {
        buffer: &'a mut dyn RasterBuffer,
        playback: RasterPlayback<'a, 'image>,
    },
    WorkSubmitted,
    Shutdown,
    /// cc requires the matching UiInfo for every size descriptor.
    UiInfo(Size),
    /// cc requires a source bitmap compatible with the selected surface.
    UiBitmap,
    UiSurface {
        info: UIImageInfo,
        /// None allocates storage. A supplied slice is wrapped in place.
        pixels: Option<(&'a mut [u8], usize)>,
    },
    UiSharedImage {
        format: SharedImageFormat,
        size: Size,
        color: &'a RasterColorSpace,
        usage: HostUISharedImageUsage,
        label: &'static str,
        pixels: Option<&'a [u8]>,
    },
    Bitmap(&'a PaintImage),
    Document {
        record: DocumentPaintRecord<'a>,
        width: u32,
        height: u32,
    },
    Resize {
        bitmap: ImmutableImageBitmap,
        width: u32,
        height: u32,
    },
    ImageDrag {
        source: DragImageSource<'a>,
        scale: (f32, f32),
        opacity: f32,
    },
    LinkDrag {
        size: (i32, i32),
        scale: f32,
        text: &'a DragText,
    },
    RecordDrag {
        record: &'a DragRecord,
        layout_size: (f64, f64),
        paint_offset: (f64, f64),
        scale: f32,
        opacity: f32,
        snapshots: &'a DragSnapshots,
    },
}

/// Offscreen requests return Bitmap. An empty drag is a successful draw
/// without an image. Tile playback, submission and shutdown return Complete.
pub enum RasterOutput<'a> {
    Bitmap(Option<ImmutableImageBitmap>),
    SharedImage(RasterSharedImage),
    TileBuffer(Box<dyn RasterBuffer>),
    UiInfo(UIImageInfo),
    UiBitmap(SourceBitmap<'a>),
    UiSurface(Option<UISurface<'a>>),
    Complete,
}

impl<'a> RasterOutput<'a> {
    #[inline]
    pub fn IntoSharedImage(self) -> io::Result<RasterSharedImage> {
        match self {
            Self::SharedImage(image) => Ok(image),
            _ => Err(io::Error::other("expected raster shared image")),
        }
    }

    #[inline]
    pub fn IntoTileBuffer(self) -> io::Result<Box<dyn RasterBuffer>> {
        match self {
            Self::TileBuffer(buffer) => Ok(buffer),
            _ => Err(io::Error::other("expected exclusive raster buffer")),
        }
    }

    #[inline]
    pub fn IntoSurface(self) -> io::Result<Option<UISurface<'a>>> {
        match self {
            Self::UiSurface(surface) => Ok(surface),
            _ => Err(io::Error::other("expected raster surface")),
        }
    }

    #[inline]
    pub fn Finish(self) -> io::Result<()> {
        match self {
            Self::Complete => Ok(()),
            _ => Err(io::Error::other("expected raster completion")),
        }
    }

    #[inline]
    pub fn IntoBitmap(self) -> io::Result<Option<ImmutableImageBitmap>> {
        match self {
            Self::Bitmap(bitmap) => Ok(bitmap),
            _ => Err(io::Error::other("expected raster bitmap")),
        }
    }
}
