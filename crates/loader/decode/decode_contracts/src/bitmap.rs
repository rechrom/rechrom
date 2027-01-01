//! One Page's bitmap policy. Frame jobs and generated images can outlive
//! the originating Document, so only the factory may cross the thread boundary.
use crate::{DecodeWakeSlot, DeferredImageDecoder, ImageDecodeJob};
use image_codec::{DecodedImage, ImageDecodeInput, ImageDecoder};
use image_resource::{EncodedImageData, ImageId};
use std::{cell::RefCell, io, rc::Rc, sync::Arc};

pub type BitmapDecoderFactory = Arc<dyn Fn() -> Box<dyn ImageDecoder> + Send + Sync>;

pub trait IBitmapDecodeEngine {
    /// Fill an unconfigured codec before the Page is shared.
    fn BindDecoder(&mut self, decoder: Rc<RefCell<dyn ImageDecoder>>);
    fn SupportedTypes(&self) -> Option<&'static [&'static str]>;
    fn Begin(
        &self,
        executor: Option<&dyn executor::Executor>,
        wake: DecodeWakeSlot,
        resource_id: ImageId,
        bytes: EncodedImageData,
        mime_type: &str,
    ) -> ImageDecodeJob;
    /// Explicit pixel consumers, including downloads and platform images.
    fn Decode(&self, input: &ImageDecodeInput<'_>) -> io::Result<DecodedImage>;
    /// Decide whether this completed frame can be regenerated from its source.
    fn DeferredFromFrame(
        &self,
        frame: &DecodedImage,
        encoded: &EncodedImageData,
        mime_type: &str,
    ) -> Option<DeferredImageDecoder>;
}
