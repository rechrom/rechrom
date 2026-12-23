//! Assembly of Image::AsSkBitmapForCurrentFrame with the injected raster owner.
//! The image producer keeps SVG lifecycle state; replay receives a frozen record.
use image_resource::{
    DocumentImageBitmapFrame, ImageBitmapRasterizer, ImmutableImageBitmap, PaintImage,
};
use std::io;

pub(crate) struct RasterImageBitmapService;
impl ImageBitmapRasterizer for RasterImageBitmapService {
    fn Bitmap(&self, image: &PaintImage) -> io::Result<ImmutableImageBitmap> {
        raster::ImageBitmapRespectingOrientation(image)
    }
    fn Document(&self, frame: &DocumentImageBitmapFrame) -> io::Result<ImmutableImageBitmap> {
        let record = image_resource::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(&frame.frame.record)
        .ok_or_else(|| io::Error::other("SVG image producer published an unknown paint record"))?;
        raster::RasterizeDocumentImageBitmap(
            crate::paint_artifact_raster::DocumentPaintRecord(record),
            frame.width,
            frame.height,
        )
    }
}

impl RasterImageBitmapService {
    // ImageDownloaderImpl::ResizeImage (image_downloader_impl.cc:70-86).
    pub(crate) fn FitToSize(
        bitmap: ImmutableImageBitmap,
        size: u32,
    ) -> io::Result<ImmutableImageBitmap> {
        let edge = bitmap.width.max(bitmap.height);
        if edge <= size {
            return Ok(bitmap);
        }
        let scaled = |n: u32| (u64::from(n) * u64::from(size) / u64::from(edge)) as u32;
        let (width, height) = (scaled(bitmap.width), scaled(bitmap.height));
        raster::ResizeImageBitmap(bitmap, width, height)
    }
}
