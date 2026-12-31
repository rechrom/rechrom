//! The encoding half of CanvasAsyncBlobCreator, Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/html/canvas/canvas_async_blob_creator.cc and
//! core/html/canvas/image_encoder_utils.cc (ToEncodingMimeType): a canvas
//! frame encoded as PNG, JPEG or WebP for OffscreenCanvas.convertToBlob.
//!
//! Blink runs Skia's encoders on idle tasks and resolves the promise with
//! the Blob; Rechrom's frames are already CPU pixels, so the bytes are
//! encoded in the call. Skia's WebP encoder writes lossy WebP below quality
//! 1.0; the pure-Rust encoder here writes lossless WebP at every quality.
#![allow(non_snake_case)]

use image::ImageEncoder;

use crate::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha};

/// CanvasAsyncBlobCreator's default JPEG quality (kDefaultJpegQuality is
/// 0.92 when the requested quality is outside [0, 1]).
const DEFAULT_JPEG_QUALITY: f64 = 0.92;

/// ImageEncoderUtils::ToEncodingMimeType: a supported encoding type
/// (ASCII-lowercased), else "image/png".
pub fn ToEncodingMimeType(mime_type: &str) -> &'static str {
    match mime_type.to_ascii_lowercase().as_str() {
        "image/jpeg" => "image/jpeg",
        "image/webp" => "image/webp",
        _ => "image/png",
    }
}

/// The frame's pixels as unpremultiplied RGBA8 (the encoders' input).
fn UnpremultipliedRGBA(image: &Canvas2DImage) -> Vec<u8> {
    match image.alpha {
        Canvas2DImageAlpha::Unpremultiplied => image.pixels.to_vec(),
        Canvas2DImageAlpha::Premultiplied => image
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
                [unpremultiply(p[0]), unpremultiply(p[1]), unpremultiply(p[2]), p[3]]
            })
            .collect(),
    }
}

/// The frame's colour composited over black, as RGB8 (JPEG has no alpha:
/// Skia's JPEG encoder ignores the alpha of premultiplied pixels).
fn OpaqueRGB(image: &Canvas2DImage) -> Vec<u8> {
    image
        .pixels
        .chunks_exact(4)
        .flat_map(|p| match image.alpha {
            Canvas2DImageAlpha::Premultiplied => [p[0], p[1], p[2]],
            Canvas2DImageAlpha::Unpremultiplied => {
                let a = p[3] as u32;
                let blend = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                [blend(p[0]), blend(p[1]), blend(p[2])]
            }
        })
        .collect()
}

/// A profile's encoder returns the actual MIME type. Hosts can fall back
/// to PNG if a requested codec is unavailable.
pub type CanvasEncoder = fn(&Canvas2DImage, &'static str, f64) -> Option<(&'static str, Vec<u8>)>;

pub fn BuiltinEncoder(image: &Canvas2DImage, mime: &'static str, quality: f64) -> Option<(&'static str, Vec<u8>)> {
    EncodeImage(image, mime, quality).map(|bytes| (mime, bytes))
}

/// CanvasAsyncBlobCreator::EncodeImage: `image` encoded as `mime_type`
/// (already ToEncodingMimeType's) with `quality` (JPEG / WebP). The encoded
/// bytes, or None when the encoder fails.
pub fn EncodeImage(image: &Canvas2DImage, mime_type: &str, quality: f64) -> Option<Vec<u8>> {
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
        _ => {
            image::codecs::png::PngEncoder::new(&mut out)
                .write_image(
                    &UnpremultipliedRGBA(image),
                    image.width,
                    image.height,
                    image::ExtendedColorType::Rgba8,
                )
                .ok()?;
        }
    }
    Some(out)
}
