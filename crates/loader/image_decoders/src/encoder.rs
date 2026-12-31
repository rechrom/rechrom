//! Encoding side of ImageProvider. The codec has no dependency on DOM or Canvas.
use std::borrow::Cow;

use image::ImageEncoder as _;
pub use image_resource::{PaintImageAlphaType, Rgba8View};

/// The returned MIME type describes the actual bytes. A host without
/// the requested codec can fall back to PNG.
pub trait ImageEncoder {
    fn encode(
        &self,
        image: Rgba8View<'_>,
        mime_type: &'static str,
        quality: f64,
    ) -> Option<(&'static str, Vec<u8>)>;
}

pub(crate) struct BuiltinImageEncoder;

/// CanvasAsyncBlobCreator's default JPEG quality (kDefaultJpegQuality is
/// 0.92 when the requested quality is outside [0, 1]).
const DEFAULT_JPEG_QUALITY: f64 = 0.92;

/// The frame's pixels as unpremultiplied RGBA8 (the encoders' input).
fn UnpremultipliedRGBA(image: Rgba8View<'_>) -> Cow<'_, [u8]> {
    match image.alpha {
        PaintImageAlphaType::Unpremultiplied => Cow::Borrowed(image.pixels),
        PaintImageAlphaType::Premultiplied => Cow::Owned(
            image
                .pixels
                .chunks_exact(4)
                .flat_map(|p| {
                    let a = p[3] as u32;
                    let unpremultiply = |c: u8| {
                        if a == 0 {
                            0
                        } else {
                            ((c as u32 * 255 + a / 2) / a).min(255) as u8
                        }
                    };
                    [
                        unpremultiply(p[0]),
                        unpremultiply(p[1]),
                        unpremultiply(p[2]),
                        p[3],
                    ]
                })
                .collect(),
        ),
    }
}

/// The frame's colour composited over black, as RGB8 (JPEG has no alpha:
/// Skia's JPEG encoder ignores the alpha of premultiplied pixels).
fn OpaqueRGB(image: Rgba8View<'_>) -> Vec<u8> {
    image
        .pixels
        .chunks_exact(4)
        .flat_map(|p| match image.alpha {
            PaintImageAlphaType::Premultiplied => [p[0], p[1], p[2]],
            PaintImageAlphaType::Unpremultiplied => {
                let a = p[3] as u32;
                let blend = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                [blend(p[0]), blend(p[1]), blend(p[2])]
            }
        })
        .collect()
}

// CanvasAsyncBlobCreator::EncodeImage. The built-in WebP codec is lossless
// at every quality, while a host may support lossy WebP as well.
impl ImageEncoder for BuiltinImageEncoder {
    fn encode(
        &self,
        image: Rgba8View<'_>,
        mime_type: &'static str,
        quality: f64,
    ) -> Option<(&'static str, Vec<u8>)> {
        let len = (image.width as usize)
            .checked_mul(image.height as usize)?
            .checked_mul(4)?;
        if len == 0 || image.pixels.len() != len {
            return None;
        }
        let mut out = Vec::new();
        match mime_type {
            "image/jpeg" => {
                let quality = if (0.0..=1.0).contains(&quality) {
                    quality
                } else {
                    DEFAULT_JPEG_QUALITY
                };
                let quality = (quality * 100.0).round().clamp(1.0, 100.0) as u8;
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
                    .write_image(
                        &OpaqueRGB(image),
                        image.width,
                        image.height,
                        image::ExtendedColorType::Rgb8,
                    )
                    .ok()?;
            }
            "image/webp" => {
                image::codecs::webp::WebPEncoder::new_lossless(&mut out)
                    .write_image(
                        &UnpremultipliedRGBA(image),
                        image.width,
                        image.height,
                        image::ExtendedColorType::Rgba8,
                    )
                    .ok()?;
            }
            "image/png" => {
                image::codecs::png::PngEncoder::new(&mut out)
                    .write_image(
                        &UnpremultipliedRGBA(image),
                        image.width,
                        image.height,
                        image::ExtendedColorType::Rgba8,
                    )
                    .ok()?;
            }
            _ => return None,
        }
        Some((mime_type, out))
    }
}
