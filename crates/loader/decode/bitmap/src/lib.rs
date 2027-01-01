//! BitmapImage::SetData (bitmap_image.cc:230-253) and frame production.
//! The Page codec reads headers. Only owned bytes and a fresh codec enter a job.
#![allow(non_snake_case)]

use decode_contracts::{
    BitmapDecoderFactory, DecodeJob, DecodeWakeSlot, DecodedImageResource, DeferredImageDecoder,
    IBitmapDecodeEngine, ImageDecodeJob,
};
use image_codec::{DecodedImage, ImageDecodeInput, ImageDecoder, StaticImageMetadata};
use image_resource::{
    EncodedImageData, ImageId, IntrinsicSize, PaintImageAnimationInfo, PaintImageAnimationMetadata,
};
use std::{cell::RefCell, io, rc::Rc};

pub struct BitmapDecodeEngine {
    codec: Option<Rc<RefCell<dyn ImageDecoder>>>,
    factory: Option<BitmapDecoderFactory>,
}

impl BitmapDecodeEngine {
    pub fn new(codec: Option<Rc<RefCell<dyn ImageDecoder>>>) -> Self {
        let mut engine = Self {
            codec: None,
            factory: None,
        };
        if let Some(codec) = codec {
            engine.BindDecoder(codec);
        }
        engine
    }
}

impl IBitmapDecodeEngine for BitmapDecodeEngine {
    fn BindDecoder(&mut self, decoder: Rc<RefCell<dyn ImageDecoder>>) {
        if self.codec.is_none() {
            self.factory = decoder.borrow().BackgroundFactory();
            self.codec = Some(decoder);
        }
    }

    fn SupportedTypes(&self) -> Option<&'static [&'static str]> {
        self.codec
            .as_ref()
            .map(|codec| codec.borrow().SupportedTypes())
    }

    fn Begin(
        &self,
        executor: Option<&dyn executor::Executor>,
        wake: DecodeWakeSlot,
        resource_id: ImageId,
        bytes: EncodedImageData,
        mime_type: &str,
    ) -> ImageDecodeJob {
        if let (Some(codec), Some(factory)) = (&self.codec, &self.factory) {
            // Reading headers does not require a task runner. Release the
            // Page codec before an inline executor or completion can reenter.
            let header =
                DeferredImageDecoder::Create(&mut *codec.borrow_mut(), factory, &bytes, mime_type);
            match header {
                Ok(Some(decoder)) => {
                    return ImageDecodeJob::Ready(Some(Ok(DecodedImageResource::DeferredBitmap {
                        resource_id,
                        decoder,
                    })));
                }
                Err(error) => return ImageDecodeJob::Ready(Some(Err(error))),
                Ok(None) => {}
            }
            if let Some(executor) = executor {
                let factory = factory.clone();
                let mime_type = mime_type.to_owned();
                let job = DecodeJob::start(executor, wake, "BitmapDecode", move || {
                    let image = factory().Decode(&ImageDecodeInput {
                        bytes: &bytes,
                        mime_type: &mime_type,
                    })?;
                    Ok(DecodedImageResource::Bitmap {
                        resource_id,
                        image,
                        encoded_data: bytes,
                    })
                });
                return ImageDecodeJob::Bitmap { job };
            }
        }
        let frame = self.Decode(&ImageDecodeInput {
            bytes: &bytes,
            mime_type,
        });
        ImageDecodeJob::Ready(Some(frame.map(|image| DecodedImageResource::Bitmap {
            resource_id,
            image,
            encoded_data: bytes,
        })))
    }

    fn Decode(&self, input: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
        self.codec
            .as_ref()
            .ok_or_else(|| io::Error::other("bitmap decoder is not configured"))?
            .borrow_mut()
            .Decode(input)
    }

    fn DeferredFromFrame(
        &self,
        frame: &DecodedImage,
        encoded: &EncodedImageData,
        mime_type: &str,
    ) -> Option<DeferredImageDecoder> {
        let factory = self.factory.as_ref()?;
        let still = PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static());
        if frame.animation != still || !frame.animation_frames.is_empty() {
            return None;
        }
        let metadata = StaticImageMetadata {
            filename_extension: frame.filename_extension,
            size: IntrinsicSize {
                width: frame.width,
                height: frame.height,
            },
            orientation: frame.orientation,
            alpha_type: frame.alpha_type,
            opaque: frame.rgba8.chunks_exact(4).all(|pixel| pixel[3] == 255),
        };
        Some(DeferredImageDecoder::FromDecodedFrame(
            factory.clone(),
            metadata,
            encoded,
            mime_type,
        ))
    }
}
