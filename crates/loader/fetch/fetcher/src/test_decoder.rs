//! An independently installed bitmap-only decoder for the fetch tests.
use image_codec::DecodedImage;
use image_resource::{ContainerKey, DocumentImageMutation, EncodedImageData, ImageId};
use decode_contracts::{
    DeferredImageDecoder, DecodeEffect, DecodeWakeSlot, DecodedImageResource, FontDecodeServices,
    IDecodeEngine, ImageDecodeJob, VideoDecodeJob,
};
use std::{cell::RefCell, io, rc::Rc, sync::Arc, time::Instant};

#[derive(Default)]
pub(super) struct BitmapDecoder(pub(super) RefCell<Vec<ImageId>>);

impl IDecodeEngine for BitmapDecoder {
    fn BindServices(&mut self, _: decode_contracts::DecodeServices) {
        panic!("standalone decoder is already configured")
    }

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

    fn DecodeImage(
        &self,
        resource_id: ImageId,
        encoded_data: EncodedImageData,
        mime: &str,
        _: &ContainerKey,
    ) -> io::Result<DecodedImageResource> {
        assert_eq!(mime, "image/png");
        self.0.borrow_mut().push(resource_id);
        Ok(DecodedImageResource::Bitmap {
            resource_id,
            encoded_data,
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
        id: ImageId,
        bytes: EncodedImageData,
        mime: &str,
        container: &ContainerKey,
    ) -> ImageDecodeJob {
        ImageDecodeJob::Ready(Some(self.DecodeImage(id, bytes, mime, container)))
    }
    fn HasDocumentImage(&self, _: ImageId) -> bool {
        false
    }
    fn HasPendingBeginFrameFor(&self, _: &dyn Fn(ImageId) -> bool) -> bool {
        false
    }
    fn ReleaseDocumentImage(&self, _: ImageId) {
        unreachable!()
    }
    fn MutateDocumentImage(
        &self,
        _: ImageId,
        _: DocumentImageMutation,
    ) -> io::Result<Vec<DecodeEffect>> {
        unreachable!()
    }
    fn AdvanceTimelinesFor(
        &self,
        _: Instant,
        _: u64,
        _: &dyn Fn(ImageId) -> bool,
    ) -> io::Result<Vec<DecodeEffect>> {
        unreachable!()
    }
    fn BeginVideoFrameDecode(
        &self,
        _: DecodeWakeSlot,
        _: ImageId,
        _: Arc<[u8]>,
        _: &str,
    ) -> VideoDecodeJob {
        unreachable!()
    }
    fn DownloadedBitmap(
        &self,
        _: DecodedImageResource,
        _: u32,
        _: &memory_allocator::MemoryAllocator,
    ) -> io::Result<image_resource::ImmutableImageBitmap> {
        unreachable!()
    }
}
