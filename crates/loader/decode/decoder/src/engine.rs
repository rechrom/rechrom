//! Coordinate synchronous document installation, bitmap requests and the
//! Page services shared by image, video and font clients.
use crate::DecodeParts;
use decode_contracts::{
    DecodeEffect, DecodeJob, DecodeServices, DecodeWakeSlot, DecodedImageResource,
    DecodedVideoFrame, DeferredImageDecoder, FontDecodeServices, IDecodeEngine, ImageDecodeJob,
    VideoDecodeJob,
};
use image_codec::{DecodedImage, ImageDecodeInput};
use image_resource::{ContainerKey, DocumentImageMutation, EncodedImageData, ImageId};
use std::{io, rc::Rc, sync::Arc, time::Instant};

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

pub struct DecodeEngine {
    parts: DecodeParts,
}

impl DecodeEngine {
    pub fn new(parts: impl Into<DecodeParts>) -> Self {
        Self {
            parts: parts.into(),
        }
    }

    pub fn SetVideoFrameDecoder(
        &mut self,
        decoder: Option<Arc<image_resource::VideoFrameDecoder>>,
    ) {
        self.parts.video_frame_decoder = decoder;
    }

    /// Font and video work may use the executor even without bitmap support.
    /// A local-only custom decoder stays on the document thread.
    pub fn SetExecutor(&mut self, executor: Arc<dyn executor::Executor>) {
        self.parts.executor = Some(executor);
    }
    pub fn SetImageBitmapRasterizer(
        &mut self,
        rasterizer: Rc<dyn image_resource::ImageBitmapRasterizer>,
    ) {
        self.parts.bitmap_rasterizer = Some(rasterizer);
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
        self.parts.documents.HasPendingBeginFrameFor(&|_| true)
    }

    pub fn AdvanceTimelines(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
    ) -> io::Result<Vec<DecodeEffect>> {
        self.AdvanceTimelinesFor(frame_time, begin_frame_sequence, &|_| true)
    }

    pub fn ClearDocumentImages(&self) {
        self.parts.documents.Clear();
    }

    fn TryDocument(
        &self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<Option<DecodedImageResource>> {
        let frame = self
            .parts
            .documents
            .TryCreate(resource_id, bytes, mime_type, container)?;
        Ok(frame.map(|frame| DecodedImageResource::Document { resource_id, frame }))
    }
}

impl IDecodeEngine for DecodeEngine {
    fn BindServices(&mut self, services: DecodeServices) {
        let parts = &mut self.parts;
        if let Some(codec) = services.bitmap_decoder {
            parts.bitmap.BindDecoder(codec);
        }
        if let Some(codec) = services.document_image_decoder {
            parts.documents.BindDecoder(codec);
        }
        parts.web_fonts = parts.web_fonts.take().or(services.web_fonts);
        parts.video_frame_decoder = parts
            .video_frame_decoder
            .take()
            .or(services.video_frame_decoder);
        parts.bitmap_rasterizer = parts
            .bitmap_rasterizer
            .take()
            .or(services.bitmap_rasterizer);
        parts.executor = parts.executor.take().or(services.executor);
    }

    fn BitmapTypes(&self) -> Option<&'static [&'static str]> {
        self.parts.bitmap.SupportedTypes()
    }

    fn HasVideoFrameDecoder(&self) -> bool {
        self.parts.video_frame_decoder.is_some()
    }

    fn DeferredFromFrame(
        &self,
        frame: &DecodedImage,
        encoded: &EncodedImageData,
        mime_type: &str,
    ) -> Option<DeferredImageDecoder> {
        self.parts
            .bitmap
            .DeferredFromFrame(frame, encoded, mime_type)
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
            .parts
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
                decoder,
            } => {
                let image = self.parts.bitmap.Decode(&decoder.Input())?;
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
        let rasterizer = self.parts.bitmap_rasterizer.clone()?;
        Some(self.parts.documents.BitmapProvider(resource_id, rasterizer))
    }

    fn FontServices(&self) -> FontDecodeServices<'_> {
        FontDecodeServices {
            codec: self.parts.web_fonts.clone(),
            executor: self.parts.executor.as_deref(),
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
        // Complete SVG creation or report its failure on the owner thread.
        // Only unclaimed input may reach the bitmap engine.
        match self.TryDocument(resource_id, &bytes, mime_type, container) {
            Ok(None) => self.parts.bitmap.Begin(
                self.parts.executor.as_deref(),
                wake,
                resource_id,
                bytes,
                mime_type,
            ),
            Ok(Some(image)) => ImageDecodeJob::Ready(Some(Ok(image))),
            Err(error) => ImageDecodeJob::Ready(Some(Err(error))),
        }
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
            .parts
            .executor
            .as_ref()
            .map_or(&inline, |executor| executor.as_ref());
        let mime_type = mime_type.to_owned();
        let decoder = self.parts.video_frame_decoder.clone();
        DecodeJob::start(executor, wake, "VideoFrameDecode", move || {
            let frame = image_codec::video_frame_decoder::DecodeVideoFirstFrame(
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
        if let Some(image) = self.TryDocument(resource_id, &bytes, mime_type, container)? {
            return Ok(image);
        }
        let image = self.parts.bitmap.Decode(&ImageDecodeInput {
            bytes: &bytes,
            mime_type,
        })?;
        Ok(DecodedImageResource::Bitmap {
            resource_id,
            image,
            encoded_data: bytes,
        })
    }

    fn HasDocumentImage(&self, resource_id: ImageId) -> bool {
        self.parts.documents.Has(resource_id)
    }

    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool {
        self.parts.documents.HasPendingBeginFrameFor(owned)
    }

    fn ReleaseDocumentImage(&self, resource_id: ImageId) {
        self.parts.documents.Release(resource_id);
    }

    fn MutateDocumentImage(
        &self,
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DecodeEffect>> {
        self.parts.documents.Mutate(resource_id, mutation)
    }

    fn AdvanceTimelinesFor(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
        owned: &dyn Fn(ImageId) -> bool,
    ) -> io::Result<Vec<DecodeEffect>> {
        self.parts
            .documents
            .AdvanceTimelinesFor(frame_time, begin_frame_sequence, owned)
    }
}
