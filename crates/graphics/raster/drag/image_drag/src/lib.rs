//! Blink DragImage::Create(Image*, ...), core/page/drag_image.cc:104-142.
//! The resource owns the original pixels. A document supplies its immutable
//! PaintRecord for the exact container chosen by the frame.
#![allow(non_snake_case)]

use paint_canvas::{document_pixels, ResizeAndOrientDragImage, ResizeDragImageBitmap};
use raster_contracts::{DocumentPaintRecord, DragImageSource, IImageDragEngine};
use std::io;

pub struct ImageDragEngine;

impl IImageDragEngine for ImageDragEngine {
    fn Draw(
        &self,
        source: DragImageSource<'_>,
        scale: (f32, f32),
        opacity: f32,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
        if !scale.0.is_finite() || !scale.1.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err(io::Error::other("invalid drag-image transform/opacity"));
        }
        if scale.0 <= 0. || scale.1 <= 0. {
            return Ok(None);
        }
        match source {
            DragImageSource::Image {
                image,
                respect_orientation,
                nearest,
            } => ResizeAndOrientDragImage(image, respect_orientation, scale, opacity, nearest),
            DragImageSource::Document { record, size } => {
                RasterizeDocumentDragImage(record, size, scale, opacity)
            }
            DragImageSource::Bitmap(bitmap) => ResizeDragImageBitmap(bitmap, scale, opacity, false),
        }
    }
}

/// Image::ResizeAndOrientImage's SVG PaintImage branch. Rasterize the original
/// scalable record directly at its clamped output size; never allocate an
/// intrinsic/container-sized intermediate bitmap. The final image paint's
/// opacity applies once to the completed record, not once per display item.
pub fn RasterizeDocumentDragImage(
    record: DocumentPaintRecord<'_>,
    source_size: (u32, u32),
    scale: (f32, f32),
    opacity: f32,
) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
    let width = (source_size.0 as f32 * scale.0) as u32;
    let height = (source_size.1 as f32 * scale.1) as u32;
    if width == 0 || height == 0 || record.record_size.width == 0 || record.record_size.height == 0
    {
        return Ok(None);
    }
    let pixels = document_pixels(record, width, height)?;
    // Reuse the original source Canvas image paint for its quantized opacity;
    // the intermediate is already clamped, never the full source container.
    ResizeAndOrientDragImage(
        &image_resource::PaintImage {
            width,
            height,
            alpha_type: image_resource::PaintImageAlphaType::Premultiplied,
            content: image_resource::PaintImageContent::bitmap(pixels),
            ..Default::default()
        },
        true,
        (1., 1.),
        opacity,
        false,
    )
}
