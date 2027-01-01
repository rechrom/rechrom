//! Retain live SVG images on their owner sequence. The calling Document
//! supplies membership for each animation update and releases its own ids.
#![allow(non_snake_case)]

mod snapshot;

use decode_contracts::{DecodeEffect, DecodeEffects, IDocumentImageEngine};
use image_resource::{
    ContainerKey, DocumentImage, DocumentImageDecoder, DocumentImageEffect, DocumentImageFrame,
    DocumentImageMutation, ImageBitmapProvider, ImageBitmapRasterizer, ImageId,
};
use snapshot::DecodedImageBitmapProvider;
use std::{cell::RefCell, collections::BTreeMap, io, rc::Rc, sync::Arc, time::Instant};

pub struct DocumentImageEngine {
    decoder: Option<Rc<RefCell<dyn DocumentImageDecoder>>>,
    images: RefCell<BTreeMap<ImageId, ActiveDocumentImage>>,
}

struct ActiveDocumentImage {
    image: Rc<RefCell<Box<dyn DocumentImage>>>,
    first_frame_time: Option<Instant>,
    begin_frame_requested: bool,
}

impl ActiveDocumentImage {
    fn TranslateEffects(
        &mut self,
        expected_id: ImageId,
        effects: Vec<DocumentImageEffect>,
    ) -> io::Result<DecodeEffects> {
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
                    self.begin_frame_requested = true;
                    output.push(DecodeEffect::RequestBeginFrame {
                        resource_id: expected_id,
                    });
                }
            }
        }
        Ok(output)
    }
}

impl DocumentImageEngine {
    pub fn new(decoder: Option<Rc<RefCell<dyn DocumentImageDecoder>>>) -> Self {
        Self {
            decoder,
            images: RefCell::new(BTreeMap::new()),
        }
    }
}

impl IDocumentImageEngine for DocumentImageEngine {
    fn BindDecoder(&mut self, decoder: Rc<RefCell<dyn DocumentImageDecoder>>) {
        self.decoder.get_or_insert(decoder);
    }

    // ImageResourceContent::CreateImage and UpdateImage (image_resource_content.cc:391-412,523).
    fn TryCreate(
        &self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<Option<Arc<DocumentImageFrame>>> {
        let Some(document_decoder) = self
            .decoder
            .as_ref()
            .filter(|decoder| decoder.borrow().can_decode(bytes, mime_type))
        else {
            return Ok(None);
        };
        if self.images.borrow().contains_key(&resource_id) {
            return Err(io::Error::other("document image identity already exists"));
        }
        let created =
            document_decoder
                .borrow_mut()
                .create(resource_id, bytes, mime_type, container)?;
        if created.initial_frame.resource_id != resource_id {
            return Err(io::Error::other(
                "document image changed resource identity during creation",
            ));
        }
        let begin_frame_requested = created
            .effects
            .iter()
            .any(|effect| matches!(effect, DocumentImageEffect::RequestBeginFrame));
        self.images.borrow_mut().insert(
            resource_id,
            ActiveDocumentImage {
                image: Rc::new(RefCell::new(created.image)),
                first_frame_time: None,
                begin_frame_requested,
            },
        );

        Ok(Some(created.initial_frame))
    }

    fn BitmapProvider(
        &self,
        resource_id: ImageId,
        rasterizer: Rc<dyn ImageBitmapRasterizer>,
    ) -> Rc<dyn ImageBitmapProvider> {
        Rc::new(DecodedImageBitmapProvider {
            rasterizer,
            document: self
                .images
                .borrow()
                .get(&resource_id)
                .map(|image| image.image.clone()),
        })
    }

    fn Clear(&self) {
        let images = self.images.take();
        drop(images);
    }

    /// Whether `resource_id` names a live SVGImage this engine created.
    fn Has(&self, resource_id: ImageId) -> bool {
        self.images.borrow().contains_key(&resource_id)
    }

    /// HasPendingBeginFrame restricted to the SVGImages one Document's
    /// ResourceFetcher owns. The decode service is shared by every Document of
    /// the Page. Blink's SVGImageChromeClient schedules only its own image
    /// (svg_image_chrome_client.cc:102-146).
    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool {
        self.images
            .borrow()
            .iter()
            .any(|(&resource_id, image)| image.begin_frame_requested && owned(resource_id))
    }

    /// Release one SVGImage owned by a Document's ResourceFetcher
    /// (ImageResourceContent::ClearImage, image_resource_content.cc:414-420),
    /// leaving every other Document's images active.
    fn Release(&self, resource_id: ImageId) {
        // Release the map borrow before running a document's destructor.
        let image = self.images.borrow_mut().remove(&resource_id);
        drop(image);
    }

    fn Mutate(
        &self,
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    ) -> io::Result<DecodeEffects> {
        let mut images = self.images.borrow_mut();
        let image = images
            .get_mut(&resource_id)
            .ok_or_else(|| io::Error::other("document image resource is not active"))?;
        image.begin_frame_requested = false;
        let effects = image.image.borrow_mut().apply_mutation(mutation)?;
        image.TranslateEffects(resource_id, effects)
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
    ) -> io::Result<DecodeEffects> {
        let mut output = Vec::new();
        for (&resource_id, image) in self.images.borrow_mut().iter_mut() {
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
            output.extend(image.TranslateEffects(resource_id, effects)?);
        }
        Ok(output)
    }
}
