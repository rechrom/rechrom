pub use image_codec::{
    DecodedImage, DecodedImageFrame, ImageAnimation, ImageDecodeInput, ImageDecoder,
    ImageFrameDecoder, ImageFrameMetadata,
};

/// A profile's optional, independent codecs. Create them on the owning thread.
/// Only the factory crosses Window and worker boundaries.
// Kept: Blink ImageDecoder::Create, impl in image_decoders and embedders.
pub trait ImageProvider: Send + Sync {
    fn create_decoder(&self) -> Option<std::rc::Rc<std::cell::RefCell<dyn ImageDecoder>>> {
        None
    }

    fn create_encoder(&self) -> Option<std::rc::Rc<dyn crate::ImageEncoder>> {
        None
    }
}
