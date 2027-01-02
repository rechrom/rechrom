//! Actual immutable Paint image catalog lease. Stable identity and facts
//! are read from the same allocation used by playback; no identity registry or
//! animation/completion metadata projection is constructed.
use super::{CpuPaintImage, CpuPaintRecordImage, CpuWorkletInput, PaintRecord};
use super::image_metadata::PaintImageId;
use compositor_values::surface_id::ContentColorUsage;
use std::sync::Arc;
#[derive(Debug)]
pub enum CpuPaintImageInputError {
    MissingResource(u64),
    Metadata {
        resource: u64,
        blocker: image_resource::PaintImageMetadataUnavailable,
    },
    DocumentColorSpaceNotPublished(u64),
    AnimationFramesNotPublished(u64),
}
impl std::fmt::Display for CpuPaintImageInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AnimationFramesNotPublished(id) => write!(
                f,
                "Paint image {id} has animation facts but no frame timeline owner"
            ),
            Self::MissingResource(id) => write!(
                f,
                "Paint image resource {id} is absent from its original catalog"
            ),
            Self::Metadata { resource, blocker } => {
                write!(f, "Paint image resource {resource}: {blocker}")
            }
            Self::DocumentColorSpaceNotPublished(id) => {
                write!(f, "Paint document image {id} lacks content color usage")
            }
        }
    }
}
impl std::error::Error for CpuPaintImageInputError {}
/// The PaintImage allocation (cc/paint/paint_image.h) over a Paint image resource.
pub struct PaintImageLease {
    record: PaintRecord,
    catalog_index: usize,
    document_record: Option<CpuPaintRecordImage>,
    software_images: Vec<std::sync::OnceLock<Arc<image_resource::PixelBuffer>>>,
    animation_metadata: Option<super::image_metadata::AnimatedImageMetadata>,
}
impl PaintImageLease {
    fn image(&self) -> &paint_input_types::layout_input::PaintImage {
        &self
            .record
            .resources()
            .expect("validated native image catalog")
            .images[self.catalog_index]
    }
}
// Source: cc/paint/paint_image.h (the reads cc/tiles makes on PaintImage).
impl CpuPaintImage {
    pub fn stable_id(&self) -> super::image_metadata::PaintImageId {
        self.0.stable_id()
    }
    pub fn ShouldAnimate(&self) -> bool {
        self.0.ShouldAnimate()
    }
    pub fn IsLazyGenerated(&self) -> bool {
        self.0.IsLazyGenerated()
    }
    pub fn IsComplete(&self) -> bool {
        self.0.IsComplete()
    }
    pub fn IsMultipart(&self) -> bool {
        self.0.IsMultipart()
    }
    pub fn IsPaintWorklet(&self) -> bool {
        self.0.WorkletInput().is_some()
    }
    pub fn GetPaintWorkletInput(&self) -> &super::CpuWorkletInput {
        self.0
            .WorkletInput()
            .expect("source DCHECK(IsPaintWorklet())")
    }
}
impl CpuPaintImage {
    pub fn WithDecodingMode(
        mut self,
        mode: compositor_values::color_space::HostImageDecodingMode,
    ) -> Self {
        self.1 = mode;
        self
    }

    /// Image resources are immutable for the life of this original record.
    /// Facts are validated here once, before the infallible cc value interface
    /// can be acquired. Unknown animation/document facts remain typed errors.
    pub fn FromPaintResource(
        record: &PaintRecord,
        resource: u64,
    ) -> Result<Self, CpuPaintImageInputError> {
        Self::FromPaintResourceForContainer(record, resource, None)
    }

    /// Resolves the exact document-image recording selected by this paint use.
    /// A single SVG resource may be embedded at several container sizes in the
    /// same artifact, so the use-site key is authoritative when one is present.
    pub fn FromPaintResourceForContainer(
        record: &PaintRecord,
        resource: u64,
        container: Option<&image_resource::ContainerKey>,
    ) -> Result<Self, CpuPaintImageInputError> {
        let (catalog_index, image) = record
            .resources()
            .and_then(|r| {
                r.images
                    .iter()
                    .enumerate()
                    .find(|(_, image)| image.id == resource)
            })
            .ok_or(CpuPaintImageInputError::MissingResource(resource))?;
        let metadata =
            |e: &image_resource::PaintImageMetadataUnavailable| CpuPaintImageInputError::Metadata {
                resource,
                blocker: e.clone(),
            };
        let should_animate = image.ShouldAnimate().map_err(metadata)?;
        let is_complete = image.IsComplete().map_err(metadata)?;
        image.IsMultipart().map_err(metadata)?;
        let animation_metadata = if should_animate {
            let frames = image
                .BitmapAnimationFrames()
                .filter(|frames| {
                    image
                        .CompositorMetadata()
                        .ok()
                        .and_then(|metadata| match &metadata.animation {
                            image_resource::PaintImageAnimationMetadata::Known(info) => {
                                Some(info.frame_count == frames.len())
                            }
                            image_resource::PaintImageAnimationMetadata::Unavailable(_) => {
                                None
                            }
                        })
                        .unwrap_or(false)
                })
                .ok_or(CpuPaintImageInputError::AnimationFramesNotPublished(
                    resource,
                ))?;
            let repetition_count = match &image
                .CompositorMetadata()
                .expect("animation facts validated above")
                .animation
            {
                image_resource::PaintImageAnimationMetadata::Known(info) => {
                    info.repetition_count
                }
                image_resource::PaintImageAnimationMetadata::Unavailable(_) => unreachable!(),
            };
            Some(super::image_metadata::AnimatedImageMetadata {
                paint_image_id: image.paint_image_id,
                sync_animation_target_id: super::image_metadata::kInvalidId,
                sync_animation_sequence_id: 0,
                completion_state: if is_complete {
                    super::image_metadata::CompletionState::kDone
                } else {
                    super::image_metadata::CompletionState::kPartiallyDone
                },
                frames: frames
                    .iter()
                    .map(|frame| super::image_metadata::FrameMetadata {
                        complete: true,
                        duration: scroll_animation::TimeDelta::Microseconds(
                            frame.duration.as_micros().min(i64::MAX as u128) as i64,
                        ),
                    })
                    .collect(),
                repetition_count,
                reset_animation_sequence_id: 0,
            })
        } else {
            None
        };
        let document_record = match &image.content {
            image_resource::PaintImageContent::Bitmap(_)
            | image_resource::PaintImageContent::Generated(_) => None,
            image_resource::PaintImageContent::Document(content) => {
                let key = container.or(image.document_container_key.as_ref()).ok_or(
                    CpuPaintImageInputError::DocumentColorSpaceNotPublished(resource),
                )?;
                let erased = content.exact_record_for(key).ok_or(
                    CpuPaintImageInputError::DocumentColorSpaceNotPublished(resource),
                )?;
                let record = image_resource::downcast_document_paint_record::<
                    super::DocumentImagePaintRecord,
                >(erased)
                .ok_or(CpuPaintImageInputError::DocumentColorSpaceNotPublished(
                    resource,
                ))?;
                // Use the source rect retained by Paint, including a
                // viewport-sized draw of an intrinsically empty SVG.
                let (w, h) = image.SourceSizeForContainer(Some(key));
                Some(CpuPaintRecordImage {
                    record: record.record.clone(),
                    intrinsic_size: crate::geometry::SizeF::new(w as f32, h as f32),
                    record_size: crate::geometry::SizeF::new(
                        record.record_size.width as f32,
                        record.record_size.height as f32,
                    ),
                })
            }
        };
        Ok(Self(
            Arc::new(PaintImageLease {
                record: record.clone(),
                catalog_index,
                document_record,
                software_images: (0..image
                    .BitmapAnimationFrames()
                    .map_or(1, |frames| frames.len()))
                    .map(|_| std::sync::OnceLock::new())
                    .collect(),
                animation_metadata,
            }),
            compositor_values::color_space::HostImageDecodingMode::kUnspecified,
        ))
    }
}
// Source: cc/paint/paint_image.h.
impl PaintImageLease {
    // cc/paint/paint_image.cc:349-352. A cache key can outlive the
    // DrawImage. Keep the allocation identity without retaining the
    // generator, source pixels or originating PaintRecord.
    pub fn BitmapFrameAllocation(
        &self,
        frame_index: usize,
    ) -> Option<std::sync::Weak<dyn Send + Sync>> {
        let input = self.image();
        let identity: std::sync::Weak<dyn Send + Sync> = match &input.content {
            image_resource::PaintImageContent::Generated(generator) if frame_index < generator.FrameCount() => {
                let weak = Arc::downgrade(generator);
                weak
            }
            _ => {
                let weak = Arc::downgrade(input.BitmapFramePixels(frame_index)?);
                weak
            }
        };
        Some(identity)
    }

    pub fn BitmapFrameIdentity(&self, frame_index: usize) -> Option<(usize, bool)> {
        let source = self.BitmapFrameAllocation(frame_index)?;
        Some((
            source.as_ptr().cast::<()>() as usize,
            matches!(
                self.image().alpha_type,
                image_resource::PaintImageAlphaType::Premultiplied
            ),
        ))
    }

    // Source boundary: cc/paint/paint_image.cc GetSwSkImage. Upload converts
    // straight RGBA once into Skia's native premultiplied N32. A decoder that
    // already published premultiplied pixels only needs native channel order.
    // Only concrete bitmaps retain an upload on the record. A generator's
    // decoded N32 allocation belongs to the active draw/cache references.
    pub fn GetSwSkImage(
        &self,
        frame_index: usize,
    ) -> std::io::Result<Arc<image_resource::PixelBuffer>> {
        self.Decode(self.size(), frame_index)
    }

    // cc/paint/paint_image.cc:261-277. Concrete bitmaps only supply their
    // original frame, even when the producer retained encoded bytes.
    pub fn GetSupportedDecodeSize(&self, requested: crate::geometry::Size) -> crate::geometry::Size {
        let image_resource::PaintImageContent::Generated(generator) = &self.image().content else {
            return self.size();
        };
        let size = generator.GetSupportedDecodeSize(image_resource::IntrinsicSize {
            width: requested.width() as u32,
            height: requested.height() as u32,
        });
        crate::geometry::Size::new(size.width as i32, size.height as i32)
    }

    /// Each producer retains its own allocation domain. A discardable
    /// block and a regular decode use the same injected pixel allocator.
    pub fn PixelAllocator(&self, frame: usize) -> std::io::Result<&memory_allocator::MemoryAllocator> {
        let input = self.image();
        match &input.content {
            image_resource::PaintImageContent::Generated(generator) if frame < generator.FrameCount() => {
                Ok(generator.allocator())
            }
            _ => input.BitmapFramePixels(frame)
                .map(|pixels| pixels.allocator())
                .ok_or_else(|| std::io::Error::other("missing bitmap frame")),
        }
    }

    // cc/paint/paint_image.cc:279-302 and Blink decoding_image_generator.cc:153-206.
    // Fill the supplied storage. Only this private destination becomes N32.
    pub fn DecodeInto(
        &self,
        size: crate::geometry::Size,
        frame_index: usize,
        target: &mut [u8],
    ) -> std::io::Result<()> {
        if size.width() <= 0 || size.height() <= 0 || self.GetSupportedDecodeSize(size) != size {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        let input = self.image();
        let width = size.width() as u32;
        let height = size.height() as u32;
        match &input.content {
            image_resource::PaintImageContent::Generated(generator) if frame_index < generator.FrameCount() => {
                generator.GetPixelsInto(image_resource::IntrinsicSize { width, height }, frame_index, target)?;
            }
            _ => {
                let pixels = input.BitmapFramePixels(frame_index)
                    .filter(|pixels| pixels.len() == target.len())
                    .ok_or_else(|| std::io::Error::other("invalid bitmap frame"))?;
                target.copy_from_slice(pixels);
            }
        }
        let premultiplied = input.alpha_type == image_resource::PaintImageAlphaType::Premultiplied;
        skia::raster_target::convert_rgba8888_to_n32_in_place(width, height, target, premultiplied)
            .ok_or_else(|| std::io::Error::other("invalid software image bitmap allocation"))
    }

    // cc/paint/paint_image.cc:279-302. Decode into the requested dimensions
    // without modifying the image's natural size or full-size upload.
    pub fn Decode(
        &self,
        size: crate::geometry::Size,
        frame_index: usize,
    ) -> std::io::Result<Arc<image_resource::PixelBuffer>> {
        if size.width() <= 0 || size.height() <= 0 || self.GetSupportedDecodeSize(size) != size {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        let software_image = self.software_images.get(frame_index).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "software image frame index is outside the producer frame set",
            )
        })?;
        if let Some(image) = software_image.get() {
            return Ok(image.clone());
        }
        let input = self.image();
        let width = size.width() as u32;
        let height = size.height() as u32;
        let pixels = match &input.content {
            image_resource::PaintImageContent::Generated(generator) => {
                generator.GetPixelsForSize(image_resource::IntrinsicSize { width, height }, frame_index)?
            }
            _ => input
                .BitmapFramePixels(frame_index)
                .cloned()
                .ok_or_else(|| std::io::Error::other("software image requires a bitmap frame"))?,
        };
        // PaintImage::Decode (cc/paint/paint_image.cc:279-302) passes the
        // destination to the generator. DecodingImageGenerator::GetPixels
        // (platform/graphics/decoding_image_generator.cc:153-206) targets N32
        // directly. Our decoder publishes RGBA. Reuse its allocation only
        // after detaching the generator's weak reference to the raw frame.
        let premultiplied = input.alpha_type == image_resource::PaintImageAlphaType::Premultiplied;
        let invalid = || std::io::Error::other("invalid software image bitmap allocation");
        let converted = match Arc::try_unwrap(pixels) {
            Ok(mut owned) => {
                skia::raster_target::convert_rgba8888_to_n32_in_place(
                    width,
                    height,
                    &mut owned,
                    premultiplied,
                )
                .ok_or_else(invalid)?;
                Arc::new(owned)
            }
            Err(shared) => {
                let converted = if premultiplied {
                    skia::raster_target::native_n32_from_premultiplied_rgba8888(
                        width, height, &shared,
                    )
                } else {
                    skia::raster_target::premultiply_n32_rgba8888(width, height, &shared)
                }
                .ok_or_else(invalid)?;
                Arc::new(shared.derived(converted))
            }
        };
        if matches!(input.content, image_resource::PaintImageContent::Generated(_)) {
            return Ok(converted);
        }
        let _ = software_image.set(converted);
        Ok(software_image
            .get()
            .expect("same immutable image backing")
            .clone())
    }

    pub fn GetEncodedData(&self) -> Option<image_resource::EncodedImageData> {
        self.image().encoded_data.clone()
    }

    pub fn GetPaintRecord(&self) -> Option<CpuPaintRecordImage> {
        self.document_record.clone()
    }

    pub fn size(&self) -> crate::geometry::Size {
        crate::geometry::Size::new(self.image().width as i32, self.image().height as i32)
    }
    pub fn animation_metadata(
        &self,
    ) -> Option<&super::image_metadata::AnimatedImageMetadata> {
        self.animation_metadata.as_ref()
    }
    pub fn stable_id(&self) -> PaintImageId {
        self.image().paint_image_id
    }
    pub fn ShouldAnimate(&self) -> bool {
        self.image()
            .ShouldAnimate()
            .expect("validated immutable animation facts")
    }
    pub fn IsLazyGenerated(&self) -> bool {
        self.image().IsLazyGenerated()
    }
    pub fn IsComplete(&self) -> bool {
        self.image()
            .IsComplete()
            .expect("validated immutable completion facts")
    }
    pub fn IsMultipart(&self) -> bool {
        self.image()
            .IsMultipart()
            .expect("validated immutable multipart facts")
    }
    pub fn ContentColorUsage(&self) -> ContentColorUsage {
        ContentColorUsage::kSRGB
    }
    pub fn WorkletInput(&self) -> Option<&CpuWorkletInput> {
        None
    } // Actual producer variant is a bitmap, not a worklet.
    pub fn GetReinterpretAsSRGB(&self) -> bool {
        false
    } // Actual RGBA8 bitmap is already source sRGB.
}
