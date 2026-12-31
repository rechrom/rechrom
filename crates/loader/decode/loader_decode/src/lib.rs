#![allow(non_snake_case)]

//! Asset-byte decoding and retained document-image content lifecycles.
//!
//! DecodeEngine does not know URLs, caches, DOM clients, rendering tiles,
//! windows or threads. ResourceFetcher supplies stable resource identities and
//! explicit timeline mutations, then routes the immutable effects.

use image_decoder_base::{ImageDecodeInput, ImageDecoder};
use image_resource::{
    ContainerKey, DocumentImage, DocumentImageDecoder, DocumentImageEffect, DocumentImageMutation,
    ImageId,
};
use loader_decode_base::{
    BitmapDecoderFactory, DecodeEffect, DecodeJob, DecodeServices, DecodeWakeSlot,
    DecodedImageResource, DecodedVideoFrame, FontDecodeServices, IDecodeEngine, ImageDecodeJob,
    VideoDecodeJob,
};
use std::{cell::RefCell, collections::BTreeMap, io, rc::Rc, sync::Arc, time::Instant};
use web_font::IWebFontEngine;
pub use web_font::WebFontEngine;

pub fn default_decode_engine(services: DecodeServices) -> Rc<dyn IDecodeEngine> {
    Rc::new(DecodeEngine::new(services))
}

pub enum DecodeMutation {
    DecodeImage {
        resource_id: ImageId,
        bytes: image_resource::EncodedImageData,
        mime_type: String,
        container: ContainerKey,
    },
    MutateDocumentImage {
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    },
    AdvanceTimelines {
        frame_time: Instant,
        begin_frame_sequence: u64,
    },
}

struct ActiveDocumentImage {
    image: Rc<RefCell<Box<dyn DocumentImage>>>,
    first_frame_time: Option<Instant>,
    begin_frame_requested: bool,
}

pub struct DecodeEngine {
    video_frame_decoder: Option<Arc<image_resource::VideoFrameDecoder>>,
    execution: Option<Arc<dyn executor::Executor>>,
    background_bitmap: Option<BitmapDecoderFactory>,
    bitmap_decoder: Option<Rc<RefCell<dyn ImageDecoder>>>,
    document_image_decoder: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
    web_fonts: Option<Arc<dyn IWebFontEngine>>,
    document_images: RefCell<BTreeMap<ImageId, ActiveDocumentImage>>,
    bitmap_rasterizer: Option<Rc<dyn image_resource::ImageBitmapRasterizer>>,
}

impl Default for DecodeEngine {
    /// Standalone loaders use the standard web font decoder.
    fn default() -> Self {
        Self::new(DecodeServices {
            web_fonts: Some(Arc::new(WebFontEngine)),
            ..Default::default()
        })
    }
}

impl DecodeEngine {
    pub fn new(services: DecodeServices) -> Self {
        let mut engine = Self {
            web_fonts: services.web_fonts,
            bitmap_decoder: services.bitmap_decoder,
            document_image_decoder: services.document_image_decoder,
            execution: None,
            background_bitmap: None,
            document_images: RefCell::new(BTreeMap::new()),
            bitmap_rasterizer: services.bitmap_rasterizer,
            video_frame_decoder: services.video_frame_decoder,
        };
        if let Some(executor) = services.executor {
            engine.SetExecutor(executor);
        }
        engine
    }

    pub fn SetVideoFrameDecoder(
        &mut self,
        decoder: Option<Arc<image_resource::VideoFrameDecoder>>,
    ) {
        self.video_frame_decoder = decoder;
    }

    /// Font and video work may use the executor even without bitmap support.
    /// A local-only custom decoder stays on the document thread.
    pub fn SetExecutor(&mut self, executor: Arc<dyn executor::Executor>) {
        self.execution = Some(executor);
        self.background_bitmap = self
            .bitmap_decoder
            .as_ref()
            .and_then(|d| d.borrow().BackgroundFactory());
    }
    pub fn SetImageBitmapRasterizer(
        &mut self,
        rasterizer: Rc<dyn image_resource::ImageBitmapRasterizer>,
    ) {
        self.bitmap_rasterizer = Some(rasterizer);
    }

    /// Returns the configured bitmap decoder capability. Document images such
    /// as SVG retain their own lifecycle and do not pass through this decoder.
    fn GetImageDecoder(&self) -> io::Result<Rc<RefCell<dyn ImageDecoder>>> {
        self.bitmap_decoder
            .as_ref()
            .cloned()
            .ok_or_else(|| io::Error::other("bitmap decoder is not configured"))
    }

    pub fn ApplyMutation(&self, mutation: DecodeMutation) -> io::Result<Vec<DecodeEffect>> {
        match mutation {
            DecodeMutation::DecodeImage {
                resource_id,
                bytes,
                mime_type,
                container,
            } => Ok(vec![DecodeEffect::ImageReady(self.DecodeImage(
                resource_id,
                bytes,
                &mime_type,
                &container,
            )?)]),
            DecodeMutation::MutateDocumentImage {
                resource_id,
                mutation,
            } => self.MutateDocumentImage(resource_id, mutation),
            DecodeMutation::AdvanceTimelines {
                frame_time,
                begin_frame_sequence,
            } => self.AdvanceTimelines(frame_time, begin_frame_sequence),
        }
    }

    pub fn HasPendingBeginFrame(&self) -> bool {
        self.document_images
            .borrow()
            .values()
            .any(|image| image.begin_frame_requested)
    }

    pub fn AdvanceTimelines(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
    ) -> io::Result<Vec<DecodeEffect>> {
        self.AdvanceTimelinesFor(frame_time, begin_frame_sequence, &|_| true)
    }

    fn TranslateDocumentImageEffects(
        expected_id: ImageId,
        image: &mut ActiveDocumentImage,
        effects: Vec<DocumentImageEffect>,
    ) -> io::Result<Vec<DecodeEffect>> {
        let mut output = Vec::with_capacity(effects.len());
        for effect in effects {
            match effect {
                DocumentImageEffect::FrameChanged { frame, .. } => {
                    if frame.resource_id != expected_id {
                        return Err(io::Error::other("document image changed resource identity"));
                    }
                    output.push(DecodeEffect::DocumentImageFrameChanged { frame });
                }
                DocumentImageEffect::IntrinsicSizeChanged {
                    resource_id,
                    revision,
                    size,
                    ..
                } => {
                    if resource_id != expected_id {
                        return Err(io::Error::other("document image changed resource identity"));
                    }
                    output.push(DecodeEffect::DocumentImageIntrinsicSizeChanged {
                        resource_id,
                        revision,
                        size,
                    });
                }
                DocumentImageEffect::RequestBeginFrame => {
                    image.begin_frame_requested = true;
                    output.push(DecodeEffect::RequestBeginFrame {
                        resource_id: expected_id,
                    });
                }
            }
        }
        Ok(output)
    }

    pub fn ClearDocumentImages(&self) {
        self.document_images.borrow_mut().clear();
    }
}

impl IDecodeEngine for DecodeEngine {
    fn BindServices(&mut self, services: DecodeServices) {
        // A caller-selected codec wins. Host services fill only open slots.
        let bind_bitmap = self.bitmap_decoder.is_none() && services.bitmap_decoder.is_some();
        self.bitmap_decoder = self.bitmap_decoder.take().or(services.bitmap_decoder);
        self.document_image_decoder = self.document_image_decoder.take()
            .or(services.document_image_decoder);
        self.web_fonts = self.web_fonts.take().or(services.web_fonts);
        self.video_frame_decoder = self.video_frame_decoder.take()
            .or(services.video_frame_decoder);
        self.bitmap_rasterizer = self.bitmap_rasterizer.take().or(services.bitmap_rasterizer);
        if self.execution.is_none() {
            if let Some(executor) = services.executor {
                self.SetExecutor(executor);
            }
        } else if bind_bitmap {
            self.background_bitmap = self
                .bitmap_decoder
                .as_ref()
                .and_then(|d| d.borrow().BackgroundFactory());
        }
    }

    fn BitmapTypes(&self) -> Option<&'static [&'static str]> {
        self.bitmap_decoder
            .as_ref()
            .map(|d| d.borrow().SupportedTypes())
    }

    /// Whether the embedding can extract a still frame without a running
    /// media player. Check before scheduling a separate resource load.
    fn HasVideoFrameDecoder(&self) -> bool {
        self.video_frame_decoder.is_some()
    }

    fn BitmapFactory(&self) -> Option<BitmapDecoderFactory> {
        self.bitmap_decoder.as_ref()?.borrow().BackgroundFactory()
    }

    // WebImage::DecodeSVG / FramesFromData (image_downloader_impl.cc:38-54).
    // Return a detached bitmap through the already installed raster service.
    fn DownloadedBitmap(
        &self,
        image: DecodedImageResource,
        size: u32,
        pixels: &memory_allocator::MemoryAllocator,
    ) -> io::Result<image_resource::ImmutableImageBitmap> {
        use image_resource::{DocumentImageBitmapFrame, PaintImage, PaintImageContent};
        let service = self
            .bitmap_rasterizer
            .as_ref()
            .ok_or_else(|| io::Error::other("missing image bitmap service"))?;
        let (resource_id, image) = match image {
            DecodedImageResource::Document { frame, .. } => {
                return service.Document(&DocumentImageBitmapFrame {
                    frame,
                    width: size,
                    height: size,
                });
            }
            // An explicit image download needs a detached pixel bitmap.
            DecodedImageResource::DeferredBitmap {
                resource_id,
                encoded_data,
                mime_type,
                ..
            } => {
                let image = self
                    .GetImageDecoder()?
                    .borrow_mut()
                    .Decode(&ImageDecodeInput {
                        bytes: &encoded_data,
                        mime_type: &mime_type,
                    })?;
                (resource_id, image)
            }
            DecodedImageResource::Bitmap {
                resource_id, image, ..
            } => (resource_id, image),
        };
        service.Bitmap(&PaintImage {
            id: resource_id,
            width: image.width,
            height: image.height,
            orientation: image.orientation,
            alpha_type: image.alpha_type,
            content: PaintImageContent::Bitmap(Arc::new(image_resource::PixelBuffer::new_in(
                image.rgba8,
                pixels,
            ))),
            ..Default::default()
        })
    }

    fn ImageBitmapProvider(
        &self,
        resource_id: ImageId,
    ) -> Option<Rc<dyn image_resource::ImageBitmapProvider>> {
        Some(Rc::new(DecodedImageBitmapProvider {
            rasterizer: self.bitmap_rasterizer.clone()?,
            document: self
                .document_images
                .borrow()
                .get(&resource_id)
                .map(|image| image.image.clone()),
        }))
    }

    fn FontServices(&self) -> FontDecodeServices<'_> {
        FontDecodeServices {
            codec: self.web_fonts.clone(),
            executor: self.execution.as_deref(),
        }
    }

    fn BeginImageDecode(
        &self,
        wake: DecodeWakeSlot,
        resource_id: ImageId,
        bytes: image_resource::EncodedImageData,
        mime_type: &str,
        container: &ContainerKey,
    ) -> ImageDecodeJob {
        // SVG owns a document, style and animation lifecycle, so it stays on
        // the document owner. Only immutable bitmap input enters the executor.
        let document_image = self
            .document_image_decoder
            .as_ref()
            .is_some_and(|decoder| decoder.borrow().can_decode(&bytes, mime_type));
        if !document_image {
            if let (Some(executor), Some(factory)) = (&self.execution, &self.background_bitmap) {
                // BitmapImage::SetData creates its decoder while the response
                // data arrives (ImageDecoder::Create -> SniffMimeType,
                // image_decoder.cc:153-246,294-382); with all data received
                // and no decoder, ImageResourceContent::UpdateImage reports
                // kShouldDecodeError in that same task. Only a recognized
                // signature reaches the background pixel decode.
                if !self
                    .bitmap_decoder
                    .as_ref()
                    .is_some_and(|decoder| decoder.borrow().CanDecode(&bytes))
                {
                    return ImageDecodeJob::Ready(Some(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "image data has no recognized image signature",
                    ))));
                }
                let factory = factory.clone();
                let mime_type = mime_type.to_owned();
                let job = DecodeJob::start(executor.as_ref(), wake, "BitmapDecode", move || {
                    // Blink deferred_image_decoder.cc:212-233,338-355,411-467.
                    // Read the header on the same decoder that reports its
                    // supported sizes. The encoded bytes survive until draw.
                    let mut decoder = factory();
                    let input = ImageDecodeInput {
                        bytes: &bytes,
                        mime_type: &mime_type,
                    };
                    if let Some(metadata) = decoder.DecodeSize(&input)? {
                        return Ok(DecodedImageResource::DeferredBitmap {
                            resource_id,
                            metadata,
                            supported_sizes: decoder.GetSupportedDecodeSizes().to_vec(),
                            encoded_data: bytes,
                            mime_type,
                        });
                    }
                    Ok(DecodedImageResource::Bitmap {
                        resource_id,
                        image: decoder.Decode(&input)?,
                        encoded_data: bytes,
                    })
                });
                return ImageDecodeJob::Bitmap { job };
            }
        }
        ImageDecodeJob::Ready(Some(self.DecodeImage(
            resource_id,
            bytes,
            mime_type,
            container,
        )))
    }

    // cpp: media/renderers/video_renderer_impl.cc:521-571
    fn BeginVideoFrameDecode(
        &self,
        wake: DecodeWakeSlot,
        resource_id: ImageId,
        bytes: Arc<[u8]>,
        mime_type: &str,
    ) -> VideoDecodeJob {
        let inline = executor::InlineExecutor;
        let executor: &dyn executor::Executor = self
            .execution
            .as_ref()
            .map_or(&inline, |executor| executor.as_ref());
        let mime_type = mime_type.to_owned();
        let decoder = self.video_frame_decoder.clone();
        DecodeJob::start(executor, wake, "VideoFrameDecode", move || {
            let frame = image_decoder_base::video_frame_decoder::DecodeVideoFirstFrame(
                &bytes,
                &mime_type,
                decoder.as_deref(),
            )?;
            Ok(DecodedVideoFrame {
                resource_id,
                image: frame.software_image,
                resource: frame.resource,
            })
        })
    }

    fn DecodeImage(
        &self,
        resource_id: ImageId,
        bytes: image_resource::EncodedImageData,
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<DecodedImageResource> {
        if let Some(document_decoder) = self
            .document_image_decoder
            .as_ref()
            .filter(|decoder| decoder.borrow().can_decode(&bytes, mime_type))
        {
            if self.document_images.borrow().contains_key(&resource_id) {
                return Err(io::Error::other("document image identity already exists"));
            }
            let created =
                document_decoder
                    .borrow_mut()
                    .create(resource_id, &bytes, mime_type, container)?;
            if created.initial_frame.resource_id != resource_id {
                return Err(io::Error::other(
                    "document image changed resource identity during creation",
                ));
            }
            let begin_frame_requested = created
                .effects
                .iter()
                .any(|effect| matches!(effect, DocumentImageEffect::RequestBeginFrame));
            self.document_images.borrow_mut().insert(
                resource_id,
                ActiveDocumentImage {
                    image: Rc::new(RefCell::new(created.image)),
                    first_frame_time: None,
                    begin_frame_requested,
                },
            );
            return Ok(DecodedImageResource::Document {
                resource_id,
                frame: created.initial_frame,
            });
        }
        let bitmap_decoder = self.GetImageDecoder()?;
        let image = bitmap_decoder.borrow_mut().Decode(&ImageDecodeInput {
            bytes: &bytes,
            mime_type,
        })?;
        Ok(DecodedImageResource::Bitmap {
            resource_id,
            image,
            encoded_data: bytes,
        })
    }

    /// Whether `resource_id` names a live SVGImage this engine created.
    fn HasDocumentImage(&self, resource_id: ImageId) -> bool {
        self.document_images.borrow().contains_key(&resource_id)
    }

    /// HasPendingBeginFrame restricted to the SVGImages one Document's
    /// ResourceFetcher owns. The decode service is shared by every Document of
    /// the Page; Blink's SVGImageChromeClient schedules only its own image
    /// (svg_image_chrome_client.cc:102-146).
    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool {
        self.document_images
            .borrow()
            .iter()
            .any(|(&resource_id, image)| image.begin_frame_requested && owned(resource_id))
    }

    /// Release one SVGImage owned by a Document's ResourceFetcher
    /// (ImageResourceContent::ClearImage, image_resource_content.cc:414-420),
    /// leaving every other Document's images active.
    fn ReleaseDocumentImage(&self, resource_id: ImageId) {
        // Release the map borrow before running a document's destructor.
        let image = self.document_images.borrow_mut().remove(&resource_id);
        drop(image);
    }

    fn MutateDocumentImage(
        &self,
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DecodeEffect>> {
        let mut images = self.document_images.borrow_mut();
        let image = images
            .get_mut(&resource_id)
            .ok_or_else(|| io::Error::other("document image resource is not active"))?;
        image.begin_frame_requested = false;
        let effects = image.image.borrow_mut().apply_mutation(mutation)?;
        Self::TranslateDocumentImageEffects(resource_id, image, effects)
    }

    /// SVGImage::ServiceAnimations for the images `owned` selects. Each
    /// SVGImageChromeClient::AnimationTimerFired services only its own image
    /// (svg_image_chrome_client.cc:132-146), so one Document's rendering
    /// opportunity never advances, or reports, another Document's images.
    fn AdvanceTimelinesFor(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
        owned: &dyn Fn(ImageId) -> bool,
    ) -> io::Result<Vec<DecodeEffect>> {
        let mut output = Vec::new();
        for (&resource_id, image) in self.document_images.borrow_mut().iter_mut() {
            if !image.begin_frame_requested || !owned(resource_id) {
                continue;
            }
            image.begin_frame_requested = false;
            let origin = *image.first_frame_time.get_or_insert(frame_time);
            let elapsed = frame_time.saturating_duration_since(origin);
            let effects = image.image.borrow_mut().apply_mutation(
                DocumentImageMutation::AdvanceTimeline {
                    frame_time: elapsed,
                    begin_frame_sequence,
                },
            )?;
            output.extend(Self::TranslateDocumentImageEffects(
                resource_id,
                image,
                effects,
            )?);
        }
        Ok(output)
    }
}

struct DecodedImageBitmapProvider {
    rasterizer: Rc<dyn image_resource::ImageBitmapRasterizer>,
    document: Option<Rc<RefCell<Box<dyn DocumentImage>>>>,
}
impl image_resource::ImageBitmapProvider for DecodedImageBitmapProvider {
    fn ConcreteImageSize(
        &self,
        image: &image_resource::PaintImage,
        mut multiplier: f32,
        default_size: (f32, f32),
    ) -> io::Result<Option<(f32, f32)>> {
        if !image.IsDocumentImage() {
            return Ok(None);
        }
        // StyleFetchedImage::ApplyImageResolution: SVG ignores image-set's
        // override resolution, but honors the real Content-DPR response.
        if let Some(dpr) = image.content_dpr {
            multiplier /= dpr as f32;
        }
        self.document
            .as_ref()
            .ok_or_else(|| io::Error::other("SVG sizing has no live image producer"))?
            .borrow()
            .concrete_image_size(multiplier, default_size)
    }
    fn BitmapForCurrentFrame(
        &self,
        image: &image_resource::PaintImage,
        container: Option<image_resource::DocumentImageBitmapRequest>,
    ) -> io::Result<image_resource::ImmutableImageBitmap> {
        if !image.IsDocumentImage() {
            return self.rasterizer.Bitmap(image);
        }
        let request = container
            .ok_or_else(|| io::Error::other("SVG bitmap requires its container geometry"))?;
        let owner = self
            .document
            .as_ref()
            .ok_or_else(|| io::Error::other("SVG bitmap has no live image producer"))?;
        let frame = owner.borrow_mut().frame_for_container(request)?;
        self.rasterizer.Document(&frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_frame_decode_job_uses_only_its_injected_provider() {
        use image_resource::{
            VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace,
            VideoFramePixels, VideoFrameResource, VideoPixelFormat, VideoTransferFunction,
        };
        let mut engine = DecodeEngine::default();
        engine.SetVideoFrameDecoder(Some(Arc::new(|bytes, _| {
            Ok(VideoFramePixels {
                rgba8: bytes.to_vec(),
                resource: VideoFrameResource {
                    width: 1,
                    height: 1,
                    orientation: Default::default(),
                    format: VideoPixelFormat::Nv12,
                    color_space: VideoColorSpace {
                        matrix: VideoColorMatrix::Bt709,
                        primaries: VideoColorPrimaries::Bt709,
                        transfer: VideoTransferFunction::Bt709Apple,
                        range: VideoColorRange::Limited,
                    },
                    y_stride: 1,
                    uv_stride: 2,
                    y_plane: Arc::new(vec![16]),
                    uv_plane: Arc::new(vec![128, 128]),
                },
            })
        })));
        let decode = |engine: &DecodeEngine, bytes: &[u8]| {
            engine
                .BeginVideoFrameDecode(Default::default(), 7, bytes.into(), "video/mp4")
                .poll()
                .expect("inline completion")
        };
        let frame = decode(&engine, &[0, 0, 0, 255]).unwrap();
        assert_eq!(frame.image.rgba8, [0, 0, 0, 255]);
        assert_eq!(&*frame.resource.uv_plane, &[128, 128]);
        assert_eq!(
            decode(&engine, &[1]).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            decode(&DecodeEngine::default(), &[1]).err().unwrap().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
