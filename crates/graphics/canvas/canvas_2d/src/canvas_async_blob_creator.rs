//! CanvasAsyncBlobCreator prepares a snapshot for the profile's image codec.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/html/canvas/{canvas_async_blob_creator,image_encoder_utils}.cc.
#![allow(non_snake_case)]

use image_resource::{PaintImageAlphaType, Rgba8View};

use crate::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha};

/// ImageEncoderUtils::ToEncodingMimeType: a supported encoding type
/// (ASCII-lowercased), else "image/png".
pub fn ToEncodingMimeType(mime_type: &str) -> &'static str {
    match mime_type.to_ascii_lowercase().as_str() {
        "image/jpeg" => "image/jpeg",
        "image/webp" => "image/webp",
        _ => "image/png",
    }
}

pub fn EncodingPixels(image: &Canvas2DImage) -> Rgba8View<'_> {
    Rgba8View {
        width: image.width,
        height: image.height,
        pixels: &image.pixels,
        alpha: match image.alpha {
            Canvas2DImageAlpha::Premultiplied => PaintImageAlphaType::Premultiplied,
            Canvas2DImageAlpha::Unpremultiplied => PaintImageAlphaType::Unpremultiplied,
        },
    }
}
