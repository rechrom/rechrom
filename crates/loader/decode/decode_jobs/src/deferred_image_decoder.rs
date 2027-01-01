//! Blink platform/graphics/deferred_image_decoder.cc. The loader currently
//! delivers complete responses. Only confirmed stills enter this path.
use crate::BitmapDecoderFactory;
use image_codec::{ImageDecodeInput, ImageDecoder, StaticImageMetadata};
use image_resource::{EncodedImageData, IntrinsicSize, PaintImageGenerator, PixelBuffer};
use memory_allocator::MemoryAllocator;
use std::{io, sync::Arc};

/// Per-image state, independent of the Page's mutable metadata decoder.
/// BitmapImage::CreatePaintImage transfers it to the immutable generator.
pub struct DeferredImageDecoder {
    metadata: StaticImageMetadata,
    supported_sizes: Vec<IntrinsicSize>,
    data: EncodedImageData,
    mime_type: String,
    factory: BitmapDecoderFactory,
}

impl DeferredImageDecoder {
    /// DeferredImageDecoder::Create, PrepareLazyDecodedFrames and
    /// ActivateLazyDecoding (67-84, 411-437, 333-355). Read both size and
    /// supported scales before the same codec is used for another response.
    /// None leaves frame production with the regular decode job.
    pub fn Create(
        decoder: &mut dyn ImageDecoder,
        factory: &BitmapDecoderFactory,
        data: &EncodedImageData,
        mime_type: &str,
    ) -> io::Result<Option<Self>> {
        if !decoder.CanDecode(data) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "image data has no recognized image signature",
            ));
        }
        let Some(metadata) = decoder.DecodeSize(&ImageDecodeInput {
            bytes: data,
            mime_type,
        })?
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            metadata,
            supported_sizes: decoder.GetSupportedDecodeSizes().to_vec(),
            data: data.clone(),
            mime_type: mime_type.to_owned(),
            factory: factory.clone(),
        }))
    }

    /// A codec that could only establish a still image after decoding the
    /// frame can regenerate that original size from the same encoded data.
    pub fn FromDecodedFrame(
        factory: BitmapDecoderFactory,
        metadata: StaticImageMetadata,
        data: &EncodedImageData,
        mime_type: &str,
    ) -> Self {
        Self {
            metadata,
            supported_sizes: Vec::new(),
            data: data.clone(),
            mime_type: mime_type.to_owned(),
            factory,
        }
    }

    pub fn Metadata(&self) -> StaticImageMetadata {
        self.metadata
    }

    pub fn Data(&self) -> &EncodedImageData {
        &self.data
    }

    pub fn Input(&self) -> ImageDecodeInput<'_> {
        ImageDecodeInput {
            bytes: &self.data,
            mime_type: &self.mime_type,
        }
    }

    /// DeferredImageDecoder::CreateGenerator (119-167) and
    /// DecodingImageGenerator::GetPixels (decoding_image_generator.cc:153-206).
    /// Both raster destinations share a single encoded source. Neither retains
    /// the metadata codec, a document, or a strong reference to decoded pixels.
    pub fn CreateGenerator(mut self, owner: &MemoryAllocator) -> PaintImageGenerator {
        let sizes = std::mem::take(&mut self.supported_sizes);
        let source = Arc::new(self);
        let decode = {
            let source = source.clone();
            let owner = owner.clone();
            move |size| {
                let mut decoder = (source.factory)();
                let frame = if size == source.metadata.size {
                    decoder.Decode(&source.Input())?
                } else {
                    decoder.DecodeToSize(&source.Input(), size)?
                };
                source
                    .metadata
                    .ValidateFrame(&frame, size, frame.rgba8.len())?;
                Ok(Arc::new(PixelBuffer::new_in(frame.rgba8, &owner)))
            }
        };
        PaintImageGenerator::new(source.metadata.opaque, source.metadata.size, sizes, decode)
            .with_destination(owner.clone(), move |size, target| {
                (source.factory)().DecodeInto(&source.Input(), &source.metadata, size, target)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image_codec::DecodedImage;
    use image_resource::{PaintImageAnimationInfo, PaintImageAnimationMetadata};

    // The Page reuses a stateful codec for headers. Raster creates fresh
    // codecs, with no access to the Page or its last response.
    #[derive(Default)]
    struct Still {
        sizes: Vec<IntrinsicSize>,
    }

    impl ImageDecoder for Still {
        fn DecodeSize(
            &mut self,
            input: &ImageDecodeInput<'_>,
        ) -> io::Result<Option<StaticImageMetadata>> {
            let width = u32::from(input.bytes[0]);
            self.sizes.clear();
            self.sizes.push(IntrinsicSize {
                width: width / 2,
                height: 1,
            });
            Ok(Some(StaticImageMetadata {
                filename_extension: Some("jpg"),
                size: IntrinsicSize { width, height: 2 },
                orientation: Default::default(),
                alpha_type: Default::default(),
                opaque: true,
            }))
        }

        fn GetSupportedDecodeSizes(&self) -> &[IntrinsicSize] {
            &self.sizes
        }

        fn Decode(&mut self, input: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
            self.DecodeToSize(
                input,
                IntrinsicSize {
                    width: input.bytes[0].into(),
                    height: 2,
                },
            )
        }

        fn DecodeToSize(
            &mut self,
            input: &ImageDecodeInput<'_>,
            size: IntrinsicSize,
        ) -> io::Result<DecodedImage> {
            assert!(self.sizes.is_empty());
            assert_eq!(input.mime_type, "image/jpeg");
            Ok(DecodedImage {
                width: size.width,
                height: size.height,
                animation: PaintImageAnimationMetadata::Known(
                    PaintImageAnimationInfo::confirmed_static(),
                ),
                rgba8: [input.bytes[0], 0, 0, 255].repeat((size.width * size.height) as usize),
                ..Default::default()
            })
        }
    }

    #[test]
    fn two_responses_keep_independent_data_and_scales_after_page_drop() {
        let (first, second) = {
            let mut codec = Still::default();
            let factory: BitmapDecoderFactory = Arc::new(|| Box::new(Still::default()));
            let mut response = |w| {
                let data = EncodedImageData::from(vec![w]);
                let decoder =
                    DeferredImageDecoder::Create(&mut codec, &factory, &data, "image/jpeg")
                        .unwrap()
                        .unwrap();
                assert_eq!(decoder.Data().as_ptr(), data.as_ptr());
                decoder
            };
            (response(8), response(4))
        };
        let owner = MemoryAllocator::new("test pixels");
        let first = first.CreateGenerator(&owner);
        let second = second.CreateGenerator(&owner);
        let small = IntrinsicSize {
            width: 2,
            height: 1,
        };
        assert_eq!(
            first.GetSupportedDecodeSize(small),
            IntrinsicSize {
                width: 4,
                height: 1
            }
        );
        assert_eq!(second.GetSupportedDecodeSize(small), small);
        let mut target = [0; 8];
        second.GetPixelsInto(small, &mut target).unwrap();
        assert_eq!(target, [4, 0, 0, 255, 4, 0, 0, 255]);
        let pixels = first.GetPixels().unwrap();
        assert_eq!(&pixels[..4], &[8, 0, 0, 255]);
        assert_eq!(first.allocator().id(), owner.id());
        assert!(Arc::ptr_eq(&pixels, &first.GetPixels().unwrap()));
        drop(pixels);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }
}
