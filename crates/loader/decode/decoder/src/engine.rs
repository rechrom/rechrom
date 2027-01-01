//! Coordinate synchronous document installation, bitmap requests and the
//! Page services shared by image, video and font clients.
use crate::DecodeParts;
use decode_contracts::{
    DecodeEffects, DecodeJob, DecodeMutation, DecodeQueries, DecodeServices, DecodeUpdate,
    DecodeWakeSlot, DecodedImageResource, DecodedVideoFrame, DeferredImageDecoder,
    FontDecodeServices, IDecodeEngine, ImageDecodeJob, ImageDecodeRequest, VideoDecodeJob,
    VideoFrameDecodeRequest,
};
use image_codec::{DecodedImage, ImageDecodeInput};
use image_resource::{DocumentImageMutation, EncodedImageData, ImageId};
use std::{io, rc::Rc, sync::Arc};

pub struct DecodeEngine {
    parts: DecodeParts,
}

impl DecodeEngine {
    pub fn new(parts: impl Into<DecodeParts>) -> Self {
        Self {
            parts: parts.into(),
        }
    }

    fn TryDocument(
        &self,
        request: &ImageDecodeRequest<'_>,
    ) -> io::Result<Option<DecodedImageResource>> {
        let resource_id = request.resource_id;
        let frame = self.parts.documents.TryCreate(
            resource_id,
            &request.bytes,
            request.mime_type,
            request.container,
        )?;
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

    fn Query(&self) -> &dyn DecodeQueries {
        self
    }

    fn Update(&self, update: DecodeUpdate<'_>) -> io::Result<DecodeEffects> {
        let documents = &self.parts.documents;
        match update {
            DecodeUpdate::Image(DecodeMutation::SetContainer {
                resource_id,
                container,
            }) => documents.Mutate(
                resource_id,
                DocumentImageMutation::SetContainer { container },
            ),
            DecodeUpdate::Image(DecodeMutation::SetPreferredColorScheme {
                resource_id,
                scheme,
            }) => documents.Mutate(
                resource_id,
                DocumentImageMutation::SetPreferredColorScheme { scheme },
            ),
            DecodeUpdate::AdvanceTimelines {
                frame_time,
                begin_frame_sequence,
                owned,
            } => documents.AdvanceTimelinesFor(frame_time, begin_frame_sequence, owned),
        }
    }

    fn ReleaseDocumentImage(&self, resource_id: ImageId) {
        self.parts.documents.Release(resource_id);
    }

    fn BeginImageDecode(
        &self,
        wake: DecodeWakeSlot,
        request: ImageDecodeRequest<'_>,
    ) -> ImageDecodeJob {
        // Complete SVG creation or report its failure on the owner thread.
        // Only unclaimed input may reach the bitmap engine.
        match self.TryDocument(&request) {
            Ok(None) => self.parts.bitmap.Begin(
                self.parts.executor.as_deref(),
                wake,
                request.resource_id,
                request.bytes,
                request.mime_type,
            ),
            Ok(Some(image)) => ImageDecodeJob::Ready(Some(Ok(image))),
            Err(error) => ImageDecodeJob::Ready(Some(Err(error))),
        }
    }

    // cpp: media/renderers/video_renderer_impl.cc:521-571
    fn BeginVideoFrameDecode(
        &self,
        wake: DecodeWakeSlot,
        request: VideoFrameDecodeRequest<'_>,
    ) -> VideoDecodeJob {
        let VideoFrameDecodeRequest {
            resource_id,
            bytes,
            mime_type,
        } = request;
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

    fn DecodeImage(&self, request: ImageDecodeRequest<'_>) -> io::Result<DecodedImageResource> {
        if let Some(image) = self.TryDocument(&request)? {
            return Ok(image);
        }
        let image = self.parts.bitmap.Decode(&ImageDecodeInput {
            bytes: &request.bytes,
            mime_type: request.mime_type,
        })?;
        Ok(DecodedImageResource::Bitmap {
            resource_id: request.resource_id,
            image,
            encoded_data: request.bytes,
        })
    }

    // WebImage::DecodeSVG / FramesFromData (image_downloader_impl.cc:38-54).
    // Return a detached bitmap through the already installed raster service.
    fn CreateImageBitmap(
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
            // Only a deferred source still needs its pixels decoded.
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
}

impl DecodeQueries for DecodeEngine {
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

    fn HasDocumentImage(&self, resource_id: ImageId) -> bool {
        self.parts.documents.Has(resource_id)
    }

    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool {
        self.parts.documents.HasPendingBeginFrameFor(owned)
    }
}
