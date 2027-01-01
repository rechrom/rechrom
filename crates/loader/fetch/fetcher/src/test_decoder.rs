//! An independently installed bitmap-only decoder for the fetch tests.
use decode_contracts::{
    DecodeEffects, DecodeMutation, DecodeQueries, DecodeUpdate, DecodeWakeSlot,
    DecodedImageResource, DeferredImageDecoder, FontDecodeServices, IDecodeEngine, ImageDecodeJob,
    ImageDecodeRequest, VideoDecodeJob, VideoFrameDecodeRequest,
};
use image_codec::DecodedImage;
use image_resource::{EncodedImageData, ImageId};
use std::{cell::RefCell, io, rc::Rc};

#[derive(Default)]
pub(super) struct BitmapDecoder(pub(super) RefCell<Vec<ImageId>>);

impl IDecodeEngine for BitmapDecoder {
    fn BindServices(&mut self, _: decode_contracts::DecodeServices) {
        panic!("standalone decoder is already configured")
    }

    fn Query(&self) -> &dyn DecodeQueries {
        self
    }

    fn DecodeImage(&self, request: ImageDecodeRequest<'_>) -> io::Result<DecodedImageResource> {
        assert_eq!(request.mime_type, "image/png");
        self.0.borrow_mut().push(request.resource_id);
        Ok(DecodedImageResource::Bitmap {
            resource_id: request.resource_id,
            encoded_data: request.bytes,
            image: DecodedImage {
                filename_extension: None,
                alpha_type: Default::default(),
                animation: Default::default(),
                width: 1,
                height: 1,
                orientation: Default::default(),
                hot_spot: None,
                animation_frames: Vec::new(),
                rgba8: vec![1, 2, 3, 4],
            },
        })
    }

    fn BeginImageDecode(
        &self,
        _: DecodeWakeSlot,
        request: ImageDecodeRequest<'_>,
    ) -> ImageDecodeJob {
        ImageDecodeJob::Ready(Some(self.DecodeImage(request)))
    }
    fn ReleaseDocumentImage(&self, _: ImageId) {
        unreachable!()
    }
    fn Apply(&self, _: DecodeMutation) -> io::Result<DecodeEffects> {
        unreachable!()
    }
    fn Update(&self, _: DecodeUpdate<'_>) -> io::Result<DecodeEffects> {
        unreachable!()
    }
    fn BeginVideoFrameDecode(
        &self,
        _: DecodeWakeSlot,
        _: VideoFrameDecodeRequest<'_>,
    ) -> VideoDecodeJob {
        unreachable!()
    }
    fn CreateImageBitmap(
        &self,
        _: DecodedImageResource,
        _: u32,
        _: &memory_allocator::MemoryAllocator,
    ) -> io::Result<image_resource::ImmutableImageBitmap> {
        unreachable!()
    }
}

impl DecodeQueries for BitmapDecoder {
    fn BitmapTypes(&self) -> Option<&'static [&'static str]> {
        Some(&["image/png"])
    }
    fn DeferredFromFrame(
        &self,
        _: &DecodedImage,
        _: &EncodedImageData,
        _: &str,
    ) -> Option<DeferredImageDecoder> {
        None
    }
    fn HasVideoFrameDecoder(&self) -> bool {
        false
    }
    fn ImageBitmapProvider(
        &self,
        _: ImageId,
    ) -> Option<Rc<dyn image_resource::ImageBitmapProvider>> {
        None
    }
    fn FontServices(&self) -> FontDecodeServices<'_> {
        FontDecodeServices {
            codec: None,
            executor: None,
        }
    }

    fn HasDocumentImage(&self, _: ImageId) -> bool {
        false
    }
    fn HasPendingBeginFrameFor(&self, _: &dyn Fn(ImageId) -> bool) -> bool {
        false
    }
}
