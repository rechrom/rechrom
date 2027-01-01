//! Assembly of Image::AsSkBitmapForCurrentFrame with the injected raster owner.
//! The image producer keeps SVG lifecycle state; replay receives a frozen record.
use image_resource::{
    DocumentImageBitmapFrame, ImageBitmapRasterizer, ImmutableImageBitmap, PaintImage,
};
use raster::{IRasterEngine, RasterRequest};
use std::{
    cell::OnceCell,
    io,
    sync::{Arc, Weak},
};

pub(crate) struct RasterImageBitmapService {
    // ImageBitmapProvider may outlive the Page. It must not pin the tile
    // caches or the Page's command buffer through the retained image.
    selected: Option<Weak<dyn IRasterEngine>>,
    standalone: OnceCell<Arc<dyn IRasterEngine>>,
    fonts: raster::FontRenderSettings,
    allocator: crate::MemoryAllocator,
}

impl ImageBitmapRasterizer for RasterImageBitmapService {
    fn Bitmap(&self, image: &PaintImage) -> io::Result<ImmutableImageBitmap> {
        self.Draw(RasterRequest::Bitmap(image))
    }
    fn Document(&self, frame: &DocumentImageBitmapFrame) -> io::Result<ImmutableImageBitmap> {
        let record = image_resource::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(&frame.frame.record)
        .ok_or_else(|| io::Error::other("SVG image producer published an unknown paint record"))?;
        self.Draw(RasterRequest::Document {
            record: crate::paint_artifact_raster::DocumentPaintRecord(record),
            width: frame.width,
            height: frame.height,
        })
    }
}

impl RasterImageBitmapService {
    pub(crate) fn new(
        raster: Option<Arc<dyn IRasterEngine>>,
        fonts: raster::FontRenderSettings,
        allocator: &crate::MemoryAllocator,
    ) -> Self {
        Self {
            selected: raster.as_ref().map(Arc::downgrade),
            standalone: OnceCell::new(),
            fonts,
            allocator: allocator.clone(),
        }
    }

    pub(crate) fn engine(&self) -> Arc<dyn IRasterEngine> {
        if let Some(engine) = self.selected.as_ref().and_then(Weak::upgrade) {
            return engine;
        }
        // Paint-only Pages and detached image producers still have pixels.
        self.standalone
            .get_or_init(|| {
                main_compositor::default_raster(self.fonts, self.allocator.child("Raster"))
            })
            .clone()
    }

    fn Draw(&self, request: RasterRequest<'_, '_>) -> io::Result<ImmutableImageBitmap> {
        self.engine()
            .Raster(request)?
            .IntoBitmap()?
            .ok_or_else(|| io::Error::other("missing rasterized image bitmap"))
    }

    // ImageDownloaderImpl::ResizeImage (image_downloader_impl.cc:70-86).
    pub(crate) fn FitToSize(
        &self,
        bitmap: ImmutableImageBitmap,
        size: u32,
    ) -> io::Result<ImmutableImageBitmap> {
        let edge = bitmap.width.max(bitmap.height);
        if edge <= size {
            return Ok(bitmap);
        }
        let scaled = |n: u32| (u64::from(n) * u64::from(size) / u64::from(edge)) as u32;
        let (width, height) = (scaled(bitmap.width), scaled(bitmap.height));
        self.Draw(RasterRequest::Resize {
            bitmap,
            width,
            height,
        })
    }
}
