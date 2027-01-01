//! Assemble a Page decoder from live image engines and shared host services.
//! The Page binds missing codecs before sharing it with the first Document.
#![allow(non_snake_case)]

mod assembly;
mod engine;
#[cfg(test)]
mod tests;

pub use assembly::{default_decode_engine, DecodeParts};
pub use bitmap::BitmapDecodeEngine;
pub use document_images::DocumentImageEngine;
pub use engine::{DecodeEngine, DecodeMutation};
pub use web_font::WebFontEngine;
