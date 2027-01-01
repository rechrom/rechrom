//! Page-wide decoding services. The owning ResourceFetchContext lends
//! a wake slot and allocates image ids. Only it can retire a Document's
//! images (image_resource_content.cc:414–420, resource_fetcher.cc:2343–2372).
use crate::{
    DecodeEffect, DecodeWakeSlot, DecodedImageResource, DeferredImageDecoder, ImageDecodeJob,
    VideoDecodeJob,
};
use image_codec::ImageDecoder;
use image_resource::{ContainerKey, DocumentImageDecoder, DocumentImageMutation, ImageId};
use std::{cell::RefCell, io, rc::Rc, sync::Arc, time::Instant};
use web_font_base::IWebFontEngine;

/// Capabilities supplied once by the embedding. A local decoder may
/// support synchronous images without a background decoder factory.
/// Missing web fonts disable both binary FontFace and network font data.
#[derive(Default)]
pub struct DecodeServices {
    pub bitmap_decoder: Option<Rc<RefCell<dyn ImageDecoder>>>,
    pub document_image_decoder: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
    pub web_fonts: Option<Arc<dyn IWebFontEngine>>,
    pub video_frame_decoder: Option<Arc<image_resource::VideoFrameDecoder>>,
    pub bitmap_rasterizer: Option<Rc<dyn image_resource::ImageBitmapRasterizer>>,
    pub executor: Option<Arc<dyn executor::Executor>>,
}

/// FontResource::BackgroundFontProcessor (font_resource.cc:81–109,
/// 197–226). The engine selects the codec and the task runner. The
/// requesting fetch context submits the work and validates its output.
pub struct FontDecodeServices<'a> {
    pub codec: Option<Arc<dyn IWebFontEngine>>,
    pub executor: Option<&'a dyn executor::Executor>,
}

/// One instance per Page. Byte jobs may run on the executor. A document
/// image is installed synchronously under the supplied id before either
/// image entry point returns (SVGImageChromeClient, svg_image_chrome_client.cc:
/// 102–146). Keep timeline requests scoped to the calling fetcher's ids.
pub trait IDecodeEngine {
    /// Called while the Page has exclusive ownership, before sharing this
    /// instance with its first fetch context. Standalone decoders can use
    /// their constructor services directly.
    fn BindServices(&mut self, services: DecodeServices);
    /// Before binding, None leaves this slot open for the host.
    fn BitmapTypes(&self) -> Option<&'static [&'static str]>;
    fn HasVideoFrameDecoder(&self) -> bool;
    /// A frame-only provider may keep the pixels it produced. Fetch supplies
    /// the allocator for either the retained frame or its replacement source.
    fn DeferredFromFrame(
        &self,
        frame: &image_codec::DecodedImage,
        encoded: &image_resource::EncodedImageData,
        mime_type: &str,
    ) -> Option<DeferredImageDecoder>;
    fn DownloadedBitmap(
        &self,
        image: DecodedImageResource,
        size: u32,
        pixels: &memory_allocator::MemoryAllocator,
    ) -> io::Result<image_resource::ImmutableImageBitmap>;
    fn ImageBitmapProvider(
        &self,
        resource_id: ImageId,
    ) -> Option<Rc<dyn image_resource::ImageBitmapProvider>>;
    fn FontServices(&self) -> FontDecodeServices<'_>;
    /// Read each job's wake slot on completion. A document may have
    /// detached while other users of the same engine remain active.
    fn BeginImageDecode(
        &self,
        wake: DecodeWakeSlot,
        resource_id: ImageId,
        bytes: image_resource::EncodedImageData,
        mime_type: &str,
        container: &ContainerKey,
    ) -> ImageDecodeJob;
    fn BeginVideoFrameDecode(
        &self,
        wake: DecodeWakeSlot,
        resource_id: ImageId,
        bytes: Arc<[u8]>,
        mime_type: &str,
    ) -> VideoDecodeJob;
    fn DecodeImage(
        &self,
        resource_id: ImageId,
        bytes: image_resource::EncodedImageData,
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<DecodedImageResource>;
    /// Only images owned by the requesting Document may be mutated or released.
    fn HasDocumentImage(&self, resource_id: ImageId) -> bool;
    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool;
    fn ReleaseDocumentImage(&self, resource_id: ImageId);
    fn MutateDocumentImage(
        &self,
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DecodeEffect>>;
    fn AdvanceTimelinesFor(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
        owned: &dyn Fn(ImageId) -> bool,
    ) -> io::Result<Vec<DecodeEffect>>;
}
