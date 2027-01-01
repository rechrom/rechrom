//! Page decoder contracts shared with Fetch. IDecodeEngine supplies services,
//! per-resource results and job handles independently of the default decoder.
//! Completion uses the requesting document's live wake slot. Dropping a job
//! cancels queued work even when the Page keeps the decoder for a new document.
#![allow(non_snake_case)]

mod assembly;
mod bitmap;
mod documents;
mod deferred_image_decoder;
mod job;

pub use assembly::{DecodeServices, FontDecodeServices, IDecodeEngine};
pub use bitmap::IBitmapDecodeEngine;
pub use documents::IDocumentImageEngine;
pub use deferred_image_decoder::DeferredImageDecoder;
pub use job::{DecodeJob, DecodeWakeSlot, Wake};
pub use web_font_base::IWebFontEngine;

use image_codec::{DecodedImage, ImageDecoder};
use image_resource::{DocumentImageFrame, ImageId, IntrinsicSize};
use std::{io, sync::Arc};

pub enum DecodedImageResource {
    DeferredBitmap {
        resource_id: ImageId,
        decoder: DeferredImageDecoder,
    },
    Bitmap {
        resource_id: ImageId,
        image: DecodedImage,
        encoded_data: image_resource::EncodedImageData,
    },
    Document {
        resource_id: ImageId,
        frame: Arc<DocumentImageFrame>,
    },
}

pub struct DecodedVideoFrame {
    pub resource_id: ImageId,
    pub image: DecodedImage,
    pub resource: image_resource::VideoFrameResource,
}

pub enum DecodeEffect {
    ImageReady(DecodedImageResource),
    DocumentImageFrameChanged {
        frame: Arc<DocumentImageFrame>,
    },
    DocumentImageIntrinsicSizeChanged {
        resource_id: ImageId,
        revision: u64,
        size: IntrinsicSize,
    },
    RequestBeginFrame {
        resource_id: ImageId,
    },
}

pub type BitmapDecoderFactory = Arc<dyn Fn() -> Box<dyn ImageDecoder> + Send + Sync>;

pub enum ImageDecodeJob {
    Ready(Option<io::Result<DecodedImageResource>>),
    Bitmap {
        job: DecodeJob<DecodedImageResource>,
    },
}

pub type VideoDecodeJob = DecodeJob<DecodedVideoFrame>;

impl ImageDecodeJob {
    pub fn poll(&mut self) -> Option<io::Result<DecodedImageResource>> {
        match self {
            Self::Ready(result) => result.take(),
            Self::Bitmap { job } => job.poll(),
        }
    }
}
