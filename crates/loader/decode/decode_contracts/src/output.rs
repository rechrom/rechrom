//! Image and video requests have one typed result. A live document image
//! can subsequently report several ordered changes in a single turn.
use crate::DeferredImageDecoder;
use image_codec::DecodedImage;
use image_resource::{DocumentImageFrame, ImageId, IntrinsicSize};
use std::sync::Arc;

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

pub type DecodeEffects = Vec<DecodeEffect>;
