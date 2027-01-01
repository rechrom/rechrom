//! Bitmap providers, encoding and icon frame selection.
#![allow(non_snake_case)]

pub mod admission;
pub mod encoder;
pub mod gif;
mod icon;
pub mod jpeg;
pub mod png;
pub mod provider;
pub mod skia;

pub use encoder::ImageEncoder;
pub use icon::{IconFrame, SelectIconFrame};
pub use image_codec::video_frame_decoder;
pub use provider::ImageProvider;
pub use skia::DefaultImageProvider;

// Retain the public module names used by browser and platform clients.
pub use admission as decoder_admission;
pub use encoder as image_encoder;
pub use jpeg as jpeg_image_decoder;
pub use png as png_image_decoder;
pub use provider as image_decoder;
pub use skia as skia_image_decoder;
