//! Bitmap decode inputs, output frames and the boundary for an injected
//! video decoder. Codec selection belongs to the embedding.
#![allow(non_snake_case)]

pub mod video_frame_decoder;

use image_resource::IntrinsicSize;
use std::io;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedImageFrame {
    pub duration: std::time::Duration,
    pub rgba8: Vec<u8>,
}

// cpp: image_decoder/image_decoder.h:14-17
#[derive(Clone, Copy, Debug)]
pub struct ImageDecodeInput<'a> {
    pub bytes: &'a [u8],
    pub mime_type: &'a str,
}

/// Blink deferred_image_decoder.cc:338-355. A complete bitmap can
/// publish its natural dimensions without materializing a pixel buffer.
#[derive(Clone, Copy)]
pub struct ImageFrameMetadata {
    pub filename_extension: Option<&'static str>,
    pub size: IntrinsicSize,
    pub orientation: image_resource::ImageOrientation,
    pub alpha_type: image_resource::PaintImageAlphaType,
    pub opaque: bool,
}

impl ImageFrameMetadata {
    /// A deferred decode must reproduce the admitted still image, including
    /// alpha and orientation. The target may be a supported smaller size.
    pub fn ValidateFrame(&self, frame: &DecodedImage, size: IntrinsicSize, len: usize) -> io::Result<()> {
        use image_resource::{PaintImageAnimationInfo, PaintImageAnimationMetadata};
        let still = PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static());
        let bytes = (size.width as usize)
            .checked_mul(size.height as usize)
            .and_then(|n| n.checked_mul(4));
        if (frame.width, frame.height, frame.alpha_type, frame.orientation)
            != (size.width, size.height, self.alpha_type, self.orientation)
            || bytes != Some(len) || frame.animation != still || !frame.animation_frames.is_empty()
        {
            return Err(io::Error::other("regenerated bitmap changed frame metadata"));
        }
        Ok(())
    }
}

// cpp: image_decoder/image_decoder.h:19-23
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedImage {
    /// Decoder-selected format, never the URL extension or declared MIME.
    pub filename_extension: Option<&'static str>,
    pub width: u32,
    pub height: u32,
    pub orientation: image_resource::ImageOrientation,
    /// Original CUR hotspot for the same selected frame as `rgba8`.
    pub hot_spot: Option<image_resource::ImageHotSpot>,
    /// Representation of `rgba8` and every retained animation frame.
    pub alpha_type: image_resource::PaintImageAlphaType,
    /// Source PaintImageGenerator frame metadata, when the codec's complete
    /// frame owner is available. Unknown animation is explicit, not frame 1.
    pub animation: image_resource::PaintImageAnimationMetadata,
    /// Complete composited frames for an animated bitmap. The first entry is
    /// the same visual frame as `rgba8`; retaining the complete set lets the
    /// compositor select the frame index produced by its image animation
    /// controller, matching cc::PaintImageGenerator ownership.
    pub animation_frames: Vec<DecodedImageFrame>,
    pub rgba8: Vec<u8>,
}

// cpp: image_decoder/image_decoder.h:25-29
/// ImageFrameGenerator::DecodeAndScale, image_frame_generator.cc:110-202.
/// The codec owns the frame dependency state. The generator supplies its
/// encoded input and the raster consumer lends a destination for one frame.
pub trait ImageFrameDecoder: Send + Sync {
    fn DecodeFrame(
        &self,
        bytes: &[u8],
        index: usize,
        pixels: &mut [u8],
    ) -> io::Result<()>;
}

/// Complete timeline from the metadata decoder, before any pixel requests.
pub struct ImageAnimation {
    pub metadata: ImageFrameMetadata,
    pub durations: Vec<std::time::Duration>,
    pub repetition_count: i32,
    pub decoder: Box<dyn ImageFrameDecoder>,
}

pub trait ImageDecoder {
    /// DeferredImageDecoder::PrepareLazyDecodedFrames, cc:411-467. Providers
    /// without indexed decode keep their normal frame production path.
    fn DecodeAnimation(
        &mut self,
        _input: &ImageDecodeInput<'_>,
    ) -> io::Result<Option<ImageAnimation>> {
        Ok(None)
    }

    /// Lowercase MIME types advertised to source selection and HTTP.
    fn SupportedTypes(&self) -> &'static [&'static str] {
        &[]
    }
    /// Signature check before posting a background decode or decoding a Blob.
    /// A decoder without a separate sniffer may validate in Decode.
    fn CanDecode(&self, _bytes: &[u8]) -> bool {
        true
    }

    fn BackgroundFactory(
        &self,
    ) -> Option<std::sync::Arc<dyn Fn() -> Box<dyn ImageDecoder> + Send + Sync>> {
        None
    }

    /// Blink image_decoder.cc:533-553. The response task calls this on the
    /// installed decoder before submitting a frame job. Inspect headers only.
    /// None keeps the regular frame path for codecs without static metadata.
    fn DecodeSize(
        &mut self,
        _input: &ImageDecodeInput<'_>,
    ) -> io::Result<Option<ImageFrameMetadata>> {
        Ok(None)
    }

    /// Supported sizes for the header read by DecodeSize, in encoded
    /// pixel order and smallest first. Empty means original size only.
    fn GetSupportedDecodeSizes(&self) -> &[IntrinsicSize] {
        &[]
    }

    /// Blink image_decoder_wrapper.cc:292-311. Only called for a reduced
    /// size advertised for this image. A host may decline the exact size.
    fn DecodeToSize(
        &mut self,
        _input: &ImageDecodeInput<'_>,
        _desired_size: IntrinsicSize,
    ) -> io::Result<DecodedImage> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Blink platform/graphics/decoding_image_generator.cc:153-206.
    /// Providers with destination support can write straight into the
    /// caller's storage. Owning codecs keep their existing decode contract.
    fn DecodeInto(
        &mut self,
        input: &ImageDecodeInput<'_>,
        metadata: &ImageFrameMetadata,
        size: IntrinsicSize,
        pixels: &mut [u8],
    ) -> io::Result<()> {
        let frame = if size == metadata.size {
            self.Decode(input)?
        } else {
            self.DecodeToSize(input, size)?
        };
        metadata.ValidateFrame(&frame, size, frame.rgba8.len())?;
        if pixels.len() != frame.rgba8.len() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        pixels.copy_from_slice(&frame.rgba8);
        Ok(())
    }

    fn Decode(&mut self, input: &ImageDecodeInput<'_>) -> io::Result<DecodedImage>;
}
