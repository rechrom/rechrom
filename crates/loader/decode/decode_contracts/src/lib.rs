//! Page decoder contracts shared with Fetch. IDecodeEngine supplies services,
//! per-resource results and job handles independently of the default decoder.
//! Completion uses the requesting document's live wake slot. Dropping a job
//! cancels queued work even when the Page keeps the decoder for a new document.
#![allow(non_snake_case)]

mod assembly;
mod bitmap;
mod deferred_image_decoder;
mod documents;
mod engine;
mod input;
mod job;
mod output;
mod queries;

pub use assembly::DecodeServices;
pub use bitmap::{BitmapDecoderFactory, IBitmapDecodeEngine};
pub use deferred_image_decoder::DeferredImageDecoder;
pub use documents::IDocumentImageEngine;
pub use engine::IDecodeEngine;
pub use input::{DecodeMutation, DecodeUpdate, ImageDecodeRequest, VideoFrameDecodeRequest};
pub use job::{DecodeJob, DecodeWakeSlot, ImageDecodeJob, VideoDecodeJob, Wake};
pub use output::{DecodeEffect, DecodeEffects, DecodedImageResource, DecodedVideoFrame};
pub use queries::{DecodeQueries, FontDecodeServices};
pub use web_font_base::IWebFontEngine;
