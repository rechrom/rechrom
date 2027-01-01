//! One decoder per Page. ResourceFetchContext owns ids, completion wake
//! slots and membership (resource_fetcher.cc:2343–2372).
use crate::{
    DecodeEffects, DecodeMutation, DecodeQueries, DecodeServices, DecodeUpdate, DecodeWakeSlot,
    DecodedImageResource, ImageDecodeJob, ImageDecodeRequest, VideoDecodeJob,
    VideoFrameDecodeRequest,
};
use image_resource::{ImageId, ImmutableImageBitmap};
use memory_allocator::MemoryAllocator;
use std::io;

pub trait IDecodeEngine {
    /// Fill open slots while the Page still has exclusive ownership.
    fn BindServices(&mut self, services: DecodeServices);
    fn Query(&self) -> &dyn DecodeQueries;

    /// Change one owned image. Only Update can advance the animation clock.
    fn Apply(&self, mutation: DecodeMutation) -> io::Result<DecodeEffects>;
    fn Update(&self, update: DecodeUpdate<'_>) -> io::Result<DecodeEffects>;
    /// Infallible teardown, including when the owning context is dropped
    /// (ImageResourceContent::ClearImage, image_resource_content.cc:414–420).
    fn ReleaseDocumentImage(&self, resource_id: ImageId);

    /// Both image paths install a claimed document image synchronously.
    /// A queued job reads the requesting Document's wake slot on completion.
    fn BeginImageDecode(
        &self,
        wake: DecodeWakeSlot,
        request: ImageDecodeRequest<'_>,
    ) -> ImageDecodeJob;
    fn BeginVideoFrameDecode(
        &self,
        wake: DecodeWakeSlot,
        request: VideoFrameDecodeRequest<'_>,
    ) -> VideoDecodeJob;
    /// Platform resources require the frame before returning to the caller.
    fn DecodeImage(&self, request: ImageDecodeRequest<'_>) -> io::Result<DecodedImageResource>;
    /// Create a detached bitmap from an existing resource. Deferred sources
    /// supply pixels here (image_downloader_impl.cc:38–54).
    fn CreateImageBitmap(
        &self,
        image: DecodedImageResource,
        size: u32,
        pixels: &MemoryAllocator,
    ) -> io::Result<ImmutableImageBitmap>;
}
