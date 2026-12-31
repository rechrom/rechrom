//! The state a Document and its resource clients share. A replacement
//! inherits the Page's transport, decoders and image namespace. Admission,
//! in-flight resources and cache reuse belong to the chosen fetch engine.
//! Blink resource_fetcher.cc:806-879, 2343-2390 and resource_fetcher.h:184-185.
use loader_decode_base::{DecodeEffect, DecodedImageResource, IDecodeEngine};
use crate::{FetcherTaskRunner, RawResourceObserver};
use image_resource::{ContainerKey, DocumentImageMutation, ImageId};
use loader_network_base::{
    FetchKeepaliveMetrics, ReferrerPolicy, URLLoader, URLRequest, URLWakeCallback,
};
use memory_allocator::MemoryAllocator;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io,
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

pub struct ResourceFetchContext {
    allocator: MemoryAllocator,
    decoded_fonts: MemoryAllocator,
    pub(crate) response_bodies: MemoryAllocator,
    encoded_images: MemoryAllocator,
    image_pixels: MemoryAllocator,
    pub(crate) loader: Rc<RefCell<dyn URLLoader>>,
    decode: Rc<dyn IDecodeEngine>,
    document_url: RefCell<String>,
    document_referrer_policy: Rc<Cell<ReferrerPolicy>>,
    pub(crate) active: Cell<bool>,
    context_detached: Arc<std::sync::atomic::AtomicBool>,
    fetcher_task_runner: RefCell<Option<Rc<dyn crate::FetcherTaskRunner>>>,
    pub(crate) wake_callback: RefCell<Option<URLWakeCallback>>,
    /// This fetcher's decode completion wake. The decode service is shared
    /// with every Document of the Page, but each Blink ResourceFetcher posts
    /// its completions to its own freezable task runner
    /// (resource_fetcher.h:184-185), so Cancel clears only this slot.
    decode_wake: loader_decode_base::DecodeWakeSlot,
    next_image_id: Rc<Cell<ImageId>>,
    platform_images: Rc<
        RefCell<
            HashMap<
                image_resource::platform_resources::PlatformImageVariant,
                image_resource::platform_resources::PlatformDecodedImageHandle,
            >,
        >,
    >,
    raw_metrics: Arc<loader_network_base::FetchKeepaliveMetrics>,
    pub(crate) raw_observer: RefCell<Option<Rc<dyn crate::raw_resource::RawResourceObserver>>>,
    /// The FetchContext's resource timing slot (Context().AddResourceTiming).
    pub(crate) resource_timing: Rc<crate::resource_timing::ResourceTimingReporter>,
    /// The SVGImages this Document's fetches created. The decode service is
    /// shared with every Document of the Page (ForDocument); as each Blink
    /// ResourceFetcher's ImageResourceContents own their own SVGImage, this
    /// fetcher advances, reports and releases only these.
    owned_document_images: RefCell<std::collections::BTreeSet<ImageId>>,
}

impl ResourceFetchContext {
    pub fn new(
        loader: Rc<RefCell<dyn URLLoader>>,
        decode: Rc<dyn IDecodeEngine>,
        document_url: String,
        allocator: MemoryAllocator,
    ) -> Self {
        Self {
            response_bodies: allocator.child("ResponseBody"),
            encoded_images: allocator.child("EncodedImages"),
            image_pixels: allocator.child("ImagePixels"),
            decoded_fonts: Default::default(),
            allocator,
            loader,
            decode,
            document_url: RefCell::new(document_url),
            document_referrer_policy: Rc::new(Cell::new(ReferrerPolicy::default())),
            active: Cell::new(true),
            context_detached: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            fetcher_task_runner: RefCell::new(None),
            wake_callback: RefCell::new(None),
            decode_wake: Default::default(),
            next_image_id: Rc::new(Cell::new(1)),
            platform_images: Rc::new(RefCell::new(HashMap::new())),
            raw_metrics: Arc::new(Default::default()),
            raw_observer: RefCell::new(None),
            resource_timing: Rc::new(Default::default()),
            owned_document_images: RefCell::new(std::collections::BTreeSet::new()),
        }
    }

    pub fn WithFontAllocator(mut self, owner: MemoryAllocator) -> Self {
        self.decoded_fonts = owner;
        self
    }

    pub fn FontAllocator(&self) -> &MemoryAllocator {
        &self.decoded_fonts
    }

    pub fn allocator(&self) -> &MemoryAllocator {
        &self.allocator
    }

    pub fn DocumentURL(&self) -> String {
        self.document_url.borrow().clone()
    }

    /// A DocumentLoader replacement keeps the same transport/decoder services
    /// while creating a new Document fetch context. In-flight handles, policy,
    /// URL/referrer and cancellation remain attached to their original engine.
    /// Image ids and immutable platform images belong to the surviving Page's
    /// resource namespace, including frames retained by its compositor.
    pub fn ForDocument(&self, document_url: String) -> Self {
        Self {
            allocator: self.allocator.clone(),
            response_bodies: self.response_bodies.clone(),
            encoded_images: self.encoded_images.clone(),
            image_pixels: self.image_pixels.clone(),
            decoded_fonts: self.decoded_fonts.clone(),
            loader: self.loader.clone(),
            decode: self.decode.clone(),
            document_url: RefCell::new(document_url),
            document_referrer_policy: Rc::new(Cell::new(ReferrerPolicy::default())),
            active: Cell::new(true),
            context_detached: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            fetcher_task_runner: RefCell::new(self.fetcher_task_runner.borrow().clone()),
            wake_callback: RefCell::new(self.wake_callback.borrow().clone()),
            decode_wake: std::sync::Arc::new(std::sync::Mutex::new(
                self.wake_callback.borrow().clone(),
            )),
            next_image_id: self.next_image_id.clone(),
            platform_images: self.platform_images.clone(),
            raw_metrics: self.raw_metrics.clone(),
            raw_observer: RefCell::new(self.raw_observer.borrow().clone()),
            resource_timing: Rc::new(Default::default()),
            owned_document_images: RefCell::new(std::collections::BTreeSet::new()),
        }
    }

    /// Use the same transport for document streams and subresource loads.
    pub fn Transport(&self) -> Rc<RefCell<dyn URLLoader>> {
        self.loader.clone()
    }

    pub fn SetWakeCallback(&self, callback: URLWakeCallback) {
        *self.wake_callback.borrow_mut() = Some(callback.clone());
        *self.decode_wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(callback);
    }

    pub fn WakeCallback(&self) -> Option<URLWakeCallback> {
        self.wake_callback.borrow().clone()
    }

    /// Detach this context only. Already dispatched keepalive requests
    /// retain the detached flag even after the Document is gone.
    pub fn Detach(&self) {
        self.context_detached
            .store(true, std::sync::atomic::Ordering::Release);
        self.active.set(false);
        self.resource_timing.SetContext(None);
        *self.decode_wake.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The detached property belongs to this fetch context. Every request must
    /// retain the same flag, including requests already handed to the network
    /// keepalive owner before the Document is shut down.
    pub fn FetchContextDetachedState(&self) -> Arc<AtomicBool> {
        self.context_detached.clone()
    }
    pub fn BindFetcherTaskRunner(&self, runner: Rc<dyn FetcherTaskRunner>) {
        *self.fetcher_task_runner.borrow_mut() = Some(runner);
    }
    pub fn FetcherTaskRunner(&self) -> Option<Rc<dyn FetcherTaskRunner>> {
        self.fetcher_task_runner.borrow().clone()
    }
    pub fn RawResourceObserver(&self) -> Option<Rc<dyn RawResourceObserver>> {
        self.raw_observer.borrow().clone()
    }
    pub fn SetRawResourceObserver(&self, observer: Option<std::rc::Rc<dyn RawResourceObserver>>) {
        *self.raw_observer.borrow_mut() = observer;
    }
    pub fn RawResourceMetrics(&self) -> loader_network_base::FetchKeepaliveMetricsSnapshot {
        self.raw_metrics.Snapshot()
    }
    pub fn RawResourceMetricsOwner(&self) -> Arc<FetchKeepaliveMetrics> {
        self.raw_metrics.clone()
    }
    /// The resource owner supplies the document origin; URL loading owns the
    /// parsed origin comparison used by image CORS provenance.
    pub fn IsSameOriginWithDocument(&self, url: &str) -> bool {
        loader_network_base::IsSameOrigin(&self.document_url.borrow(), url)
    }

    pub fn SetDocumentURL(&self, url: String) {
        *self.document_url.borrow_mut() = url;
    }

    pub fn SetReferrerPolicy(&self, policy: ReferrerPolicy) {
        self.document_referrer_policy.set(policy);
    }

    pub fn ReferrerPolicyReadHandle(&self) -> weborigin::referrer_policy::ReferrerPolicyReadHandle {
        weborigin::referrer_policy::ReferrerPolicyReadHandle::FromOwner(
            &self.document_referrer_policy,
        )
    }
    pub fn ReferrerPolicy(&self) -> ReferrerPolicy {
        self.document_referrer_policy.get()
    }

    /// The FetchContext resource timing reaches (FrameFetchContext::
    /// AddResourceTiming, frame_fetch_context.cc:503-517): the Document's
    /// frame installs it; `None` (and ClearFetchContext) stops reporting.
    pub fn SetResourceTimingContext(
        &self,
        context: Option<Rc<dyn crate::resource_timing::ResourceTimingContext>>,
    ) {
        self.resource_timing.SetContext(context);
    }

    pub fn NormalizeRequest(&self, mut request: URLRequest) -> URLRequest {
        let policy = request
            .referrer_policy
            .unwrap_or_else(|| self.ReferrerPolicy());
        let source = if request.referrer.is_empty() {
            self.DocumentURL()
        } else {
            request.referrer.clone()
        };
        request.referrer = policy.GenerateReferrer(&source, &request.url);
        request.referrer_policy = Some(policy);
        // The explicit source/policy pair owns Referer. A caller-provided
        // header must not bypass NoReferrer or acquire a different cache key.
        request
            .headers
            .retain(|(name, _)| !name.eq_ignore_ascii_case("referer"));
        request
    }

    /// Queue another owner turn for already-admitted resource work.
    ///
    /// A transport normally wakes the owner when it becomes ready.  A single
    /// owner turn can deliberately consume only one such completion, though,
    /// while other completions from the same parallel fetch group are already
    /// queued.  Re-posting through the embedding callback preserves those
    /// task identities instead of relying on an unrelated frame or timer.
    pub fn RequestWake(&self) {
        let callback = self.wake_callback.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    pub fn IsActive(&self) -> bool {
        self.active.get()
    }
}

// The decoder is shared; each Document owns its published images and wake slot.
impl ResourceFetchContext {
    pub fn BitmapTypes(&self) -> &'static [&'static str] {
        self.decode.BitmapTypes()
    }

    pub fn HasVideoFrameDecoder(&self) -> bool {
        self.decode.HasVideoFrameDecoder()
    }

    /// FontFace binary data enters the same decoder as a FontResource.
    pub fn DecodeFont(&self, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        web_font::WebFontDecoder::new(self.decode.FontServices().codec).Decode(bytes)
    }

    pub(crate) fn DownloadedBitmap(
        &self,
        image: DecodedImageResource,
        size: u32,
    ) -> io::Result<image_resource::ImmutableImageBitmap> {
        self.decode.DownloadedBitmap(image, size, &self.image_pixels)
    }

    pub(crate) fn AllocateImageId(&self) -> io::Result<ImageId> {
        let id = self.next_image_id.get();
        if id == 0 {
            return Err(io::Error::other("image resource id space exhausted"));
        }
        self.next_image_id.set(id.wrapping_add(1));
        Ok(id)
    }

    pub fn ObserveImageId(&self, id: ImageId) {
        let Some(next) = id.checked_add(1) else {
            self.next_image_id.set(0);
            return;
        };
        if self.next_image_id.get() != 0 {
            self.next_image_id.set(self.next_image_id.get().max(next));
        }
    }

    pub fn RetainEncodedImage(&self, bytes: Vec<u8>) -> image_resource::EncodedImageData {
        image_resource::EncodedImageData::new_in(bytes, &self.encoded_images)
    }

    /// Adopt the decoded buffer once, before publishing shared PaintImage leases.
    pub fn RetainImagePixels(&self, bytes: Vec<u8>) -> Arc<image_resource::PixelBuffer> {
        Arc::new(image_resource::PixelBuffer::new_in(
            bytes,
            &self.image_pixels,
        ))
    }

    /// Source: platform/graphics/bitmap_image.cc:146-164 and
    /// deferred_image_decoder.cc:119-167. Keep encoded data and a factory,
    /// never the document-thread decoder or a strong reference to its pixels.
    pub fn BitmapContent(
        &self,
        image: &mut image_decoders::image_decoder::DecodedImage,
        encoded: &image_resource::EncodedImageData,
        mime_type: &str,
    ) -> io::Result<image_resource::PaintImageContent> {
        use image_resource::{
            PaintImageAnimationInfo, PaintImageAnimationMetadata, PaintImageContent,
        };
        let (width, height) = (image.width, image.height);
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if len != Some(image.rgba8.len()) || width == 0 || height == 0 {
            return Err(io::Error::other("invalid decoded image dimensions"));
        }
        let still = PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static());
        let pixels = self.RetainImagePixels(std::mem::take(&mut image.rgba8));
        if image.animation != still || !image.animation_frames.is_empty() {
            return Ok(PaintImageContent::Bitmap(pixels));
        }
        let Some(factory) = self.decode.BitmapFactory() else {
            return Ok(PaintImageContent::Bitmap(pixels));
        };
        let metadata = image_decoders::image_decoder::StaticImageMetadata {
            filename_extension: image.filename_extension,
            size: image_resource::IntrinsicSize { width, height },
            orientation: image.orientation,
            alpha_type: image.alpha_type,
            opaque: pixels.chunks_exact(4).all(|pixel| pixel[3] == 255),
        };
        Ok(self.GeneratedBitmap(factory, &metadata, Vec::new(), encoded, mime_type))
    }

    pub fn DeferredBitmapContent(
        &self,
        metadata: &image_decoders::image_decoder::StaticImageMetadata,
        sizes: Vec<image_resource::IntrinsicSize>,
        encoded: &image_resource::EncodedImageData,
        mime_type: &str,
    ) -> io::Result<image_resource::PaintImageContent> {
        let factory = self
            .decode
            .BitmapFactory()
            .ok_or_else(|| io::Error::other("deferred image lost its decoder factory"))?;
        Ok(self.GeneratedBitmap(factory, metadata, sizes, encoded, mime_type))
    }

    // Blink deferred_image_decoder.cc:119-167,338-355. The generator holds
    // encoded data and metadata. A local decoder supplies each raster size.
    fn GeneratedBitmap(
        &self,
        factory: loader_decode_base::BitmapDecoderFactory,
        metadata: &image_decoders::image_decoder::StaticImageMetadata,
        sizes: Vec<image_resource::IntrinsicSize>,
        encoded: &image_resource::EncodedImageData,
        mime_type: &str,
    ) -> image_resource::PaintImageContent {
        use image_decoders::image_decoder::ImageDecodeInput;
        use image_resource::{
            PaintImageAnimationInfo, PaintImageAnimationMetadata, PaintImageContent,
            PaintImageGenerator, PixelBuffer,
        };
        let full_size = metadata.size;
        let alpha = metadata.alpha_type;
        let orientation = metadata.orientation;
        let still = PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static());
        let owner = self.image_pixels.clone();
        let encoded = encoded.clone();
        let mime_type = mime_type.to_owned();
        let decode = move |size: image_resource::IntrinsicSize| {
            let input = ImageDecodeInput {
                bytes: &encoded,
                mime_type: &mime_type,
            };
            let frame = if size == full_size {
                factory().Decode(&input)?
            } else {
                factory().DecodeToSize(&input, size)?
            };
            let expected_len = (size.width as usize)
                .checked_mul(size.height as usize)
                .and_then(|n| n.checked_mul(4));
            if (
                frame.width,
                frame.height,
                frame.alpha_type,
                frame.orientation,
            ) != (size.width, size.height, alpha, orientation)
                || Some(frame.rgba8.len()) != expected_len
                || frame.animation != still
                || !frame.animation_frames.is_empty()
            {
                return Err(io::Error::other(
                    "regenerated bitmap changed frame metadata",
                ));
            }
            Ok(Arc::new(PixelBuffer::new_in(frame.rgba8, &owner)))
        };
        let generator = PaintImageGenerator::new(metadata.opaque, full_size, sizes, decode);
        PaintImageContent::Generated(Arc::new(generator))
    }

    pub fn BeginImageDecode(
        &self,
        bytes: image_resource::EncodedImageData,
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<loader_decode_base::ImageDecodeJob> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        let resource_id = self.AllocateImageId()?;
        let job = self.decode.BeginImageDecode(
            self.decode_wake.clone(),
            resource_id,
            bytes,
            mime_type,
            container,
        );
        // SVG decodes synchronously on the owner (the document image path
        // never enters the executor), so a created SVGImage is known here.
        self.NoteDocumentImage(resource_id);
        Ok(job)
    }

    fn NoteDocumentImage(&self, resource_id: ImageId) {
        if self.decode.HasDocumentImage(resource_id) {
            self.owned_document_images.borrow_mut().insert(resource_id);
        }
    }

    /// Whether this Document's fetches created the live SVGImage
    /// `resource_id` (ImageResourceContent::HasImage for an SVG resource).
    pub fn HasDocumentImage(&self, resource_id: ImageId) -> bool {
        self.owned_document_images.borrow().contains(&resource_id)
            && self.decode.HasDocumentImage(resource_id)
    }

    /// ImageResourceContent::ClearImage for one of this Document's SVGImages
    /// whose content was never committed (image_resource_content.cc:414-420).
    pub fn ReleaseDocumentImage(&self, resource_id: ImageId) {
        if self.owned_document_images.borrow_mut().remove(&resource_id) {
            self.decode.ReleaseDocumentImage(resource_id);
        }
    }

    pub fn ReleaseOwnedDocumentImages(&self) {
        let owned = std::mem::take(&mut *self.owned_document_images.borrow_mut());
        for id in owned {
            self.decode.ReleaseDocumentImage(id);
        }
    }

    pub fn BeginVideoFrameDecode(
        &self,
        bytes: Arc<[u8]>,
        mime_type: &str,
    ) -> io::Result<loader_decode_base::VideoDecodeJob> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        Ok(self.decode.BeginVideoFrameDecode(
            self.decode_wake.clone(),
            self.AllocateImageId()?,
            bytes,
            mime_type,
        ))
    }

    /// FontResource's web-font decode on the shared decode service, woken
    /// through this Document's fetcher.
    /// FontResource::BackgroundFontProcessor::DecodeOnBackgroundThread,
    /// font_resource.cc:197–226. The same WebFontDecoder validates binary
    /// FontFace and downloaded data, including an injected backend's result.
    pub fn BeginFontDecode(
        &self,
        bytes: Vec<u8>,
    ) -> io::Result<loader_decode_base::DecodeJob<Vec<u8>>> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        let services = self.decode.FontServices();
        let decoder = web_font::WebFontDecoder::new(services.codec);
        Ok(loader_decode_base::DecodeJob::start(
            services.executor.unwrap_or(&executor::InlineExecutor),
            self.decode_wake.clone(),
            "FontDecode",
            move || decoder.Decode(bytes),
        ))
    }

    pub fn DecodeImage(
        &self,
        bytes: image_resource::EncodedImageData,
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<DecodedImageResource> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        let resource_id = self.AllocateImageId()?;
        let decoded = self
            .decode
            .DecodeImage(resource_id, bytes, mime_type, container);
        self.NoteDocumentImage(resource_id);
        decoded
    }

    /// Image::LoadPlatformResource, using the same concrete bitmap decoder and
    /// immutable PaintImage representation as network image resources.
    pub fn LoadPlatformImage(
        &self,
        variant: image_resource::platform_resources::PlatformImageVariant,
    ) -> io::Result<image_resource::platform_resources::PlatformDecodedImageHandle> {
        if let Some(image) = self.platform_images.borrow().get(&variant) {
            return Ok(image.clone());
        }
        let decoded = self.DecodeImage(
            self.RetainEncodedImage(variant.EncodedBytes().to_vec()),
            "image/png",
            &ContainerKey::new(0, 0, 1.0, 1.0),
        )?;
        let DecodedImageResource::Bitmap {
            resource_id,
            image,
            encoded_data,
        } = decoded
        else {
            return Err(io::Error::other(
                "Blink platform PNG produced a document image",
            ));
        };
        if !image.animation_frames.is_empty() {
            return Err(io::Error::other("Blink broken-image PNG must be static"));
        }
        if let image_resource::PaintImageAnimationMetadata::Unavailable(error) = &image.animation {
            return Err(io::Error::new(io::ErrorKind::Unsupported, error.clone()));
        }

        let image = image_resource::PaintImage {
            id: resource_id,
            paint_image_id: image_resource::PaintImageId::allocate(),
            revision: 1,
            compositor_metadata: Ok(image_resource::PaintImageMetadata {
                animation: image.animation,
                completion_state: image_resource::PaintImageCompletionState::Done,
                is_multipart: false,
            }),
            width: image.width,
            height: image.height,
            orientation: image.orientation,
            hot_spot: image.hot_spot,
            alpha_type: image.alpha_type,
            is_cors_same_origin: true,
            is_lazy_generated: true,
            encoded_data: Some(encoded_data),
            content: image_resource::PaintImageContent::Bitmap(self.RetainImagePixels(image.rgba8)),
            ..Default::default()
        };
        let handle =
            Arc::new(image_resource::platform_resources::PlatformDecodedImage { variant, image });
        self.platform_images
            .borrow_mut()
            .insert(variant, handle.clone());
        Ok(handle)
    }

    pub fn HasAnimatedImages(&self) -> bool {
        let owned = self.owned_document_images.borrow();
        self.active.get()
            && !owned.is_empty()
            && self
                .decode
                .HasPendingBeginFrameFor(&|resource_id| owned.contains(&resource_id))
    }
    pub fn ImageBitmapProvider(
        &self,
        resource_id: ImageId,
    ) -> Option<Rc<dyn image_resource::ImageBitmapProvider>> {
        if !self.active.get()
            || (self.decode.HasDocumentImage(resource_id)
                && !self.owned_document_images.borrow().contains(&resource_id))
        {
            return None;
        }
        self.decode.ImageBitmapProvider(resource_id)
    }

    pub fn AdvanceDocumentImages(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
    ) -> io::Result<Vec<DecodeEffect>> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        // Only this Document's SVGImages: the decode service is shared with
        // the Page's other Documents, whose ImageResourceContents (and
        // sources) this fetcher does not hold.
        let owned = self.owned_document_images.borrow().clone();
        if owned.is_empty() {
            return Ok(Vec::new());
        }
        self.decode
            .AdvanceTimelinesFor(frame_time, begin_frame_sequence, &|resource_id| {
                owned.contains(&resource_id)
            })
    }

    pub fn MutateDocumentImage(
        &self,
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DecodeEffect>> {
        if !self.active.get() {
            return Err(io::Error::other("resource engine is cancelled"));
        }
        if !self.owned_document_images.borrow().contains(&resource_id) {
            return Err(io::Error::other("document image belongs to another fetch context"));
        }
        self.decode.MutateDocumentImage(resource_id, mutation)
    }
}

impl Drop for ResourceFetchContext {
    fn drop(&mut self) {
        self.ReleaseOwnedDocumentImages();
    }
}
