//! Bitmap codecs, image encoding and icon frame selection for image providers.
// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

pub mod decoder_admission;
mod ico_image_decoder;
pub use ico_image_decoder::{IconFrame, SelectIconFrame};
pub mod image_decoder;
pub mod image_encoder;
pub use image_encoder::ImageEncoder;
pub mod jpeg_image_decoder;
pub use image_decoder::ImageProvider;
pub use skia_image_decoder::DefaultImageProvider;
pub mod skia_image_decoder;
pub use image_codec::video_frame_decoder;

// Private codec implementation; DecodeEngine still injects ImageDecoder.
#[cfg(feature = "avif-backend")]
mod avif_backend;

#[cfg(feature = "avif-backend")]
mod avif_rgb8;
