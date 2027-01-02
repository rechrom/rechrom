//! Immutable CanvasImageSource frame shared by canvas contexts and ImageBitmap.
#![allow(non_snake_case)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

static NEXT_CANVAS_IMAGE_ID: AtomicU64 = AtomicU64::new(1);

/// How a [`Canvas2DImage`]'s pixels store alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canvas2DImageAlpha {
    Premultiplied,
    Unpremultiplied,
}

/// The source image of drawImage / createPattern: one immutable RGBA8 frame
/// (Blink's StaticBitmapImage from GetSourceImageForCanvas), shared by `Arc`
/// with the record that draws it. `id` identifies the frame for raster
/// caches; a new frame gets a new id.
#[derive(Clone, Debug)]
pub struct Canvas2DImage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 rows.
    pub pixels: Arc<image_resource::PixelBuffer>,
    pub alpha: Canvas2DImageAlpha,
    /// CanvasImageSource::WouldTaintOrigin is false.
    pub origin_clean: bool,
}

impl Canvas2DImage {
    /// A frame over `pixels` (width * height * 4 bytes). None when the
    /// storage does not hold the frame.
    pub fn new(
        width: u32,
        height: u32,
        pixels: Arc<image_resource::PixelBuffer>,
        alpha: Canvas2DImageAlpha,
        origin_clean: bool,
    ) -> Option<Self> {
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 || pixels.len() < len {
            return None;
        }
        Some(Self {
            id: NEXT_CANVAS_IMAGE_ID.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels,
            alpha,
            origin_clean,
        })
    }
}

/// image_bitmap.cc MakeBlankImage (:243-256): a transparent black frame
/// of the crop (or resize) size.
pub fn MakeBlankImage(width: u32, height: u32) -> Option<Canvas2DImage> {
    let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).ok()?;
    pixels.resize(len, 0);
    Canvas2DImage::new(
        width,
        height,
        Arc::new(pixels.into()),
        Canvas2DImageAlpha::Premultiplied,
        true,
    )
}
