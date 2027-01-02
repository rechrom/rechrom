//! WebCodecs and Canvas supply pixels. The loader owns format admission,
//! icon selection and the complete frame timeline consumed by the compositor.
#![allow(non_snake_case)]

use image_decoders::{
    decoder_admission::{ImageCodec, IsSimpleLossyWebPImage, SniffImageCodec},
    image_decoder::{
        DecodedImage, DecodedImageFrame, ImageAnimation, ImageDecodeInput, ImageDecoder,
        ImageFrameDecoder, ImageFrameMetadata,
    },
    skia_image_decoder::BITMAP_TYPES,
    ImageEncoder, ImageProvider, SelectIconFrame,
};
use image_resource::{
    ImageOrientation, IntrinsicSize, PaintImageAnimationInfo, PaintImageAnimationMetadata,
    PaintImageAnimationType,
};
use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::Duration,
};

#[link(wasm_import_module = "images")]
extern "C" {
    // 0 = unavailable, 1 = Canvas, 2 = WebCodecs.
    fn supports(mime: *const u8, len: usize) -> u32;
    fn decode(
        mime: *const u8,
        mime_len: usize,
        bytes: *const u8,
        len: usize,
        icon_header: *const u8,
        icon_len: usize,
        info: *mut u32,
        desired_width: u32,
        desired_height: u32,
        rgb_still: bool,
    ) -> bool;
    // Frame duration in microseconds, negative on failure.
    fn copy_rgba(index: usize, pixels: *mut u8, len: usize) -> f64;
    fn discard();
    fn decode_frame(
        id: u64, bytes: *const u8, len: usize, index: usize,
        width: u32, height: u32, count: usize, pixels: *mut u8, length: usize,
    ) -> bool;
    fn release_animation(id: u64);
    // Signed length. A negative length indicates host fallback to PNG.
    fn encode_rgba(
        width: u32, height: u32, ptr: *const u8, len: usize, premultiplied: bool,
        mime: *const u8, mime_len: usize, quality: f64,
    ) -> i32;
    fn take_encoded(ptr: *mut u8, len: usize) -> bool;
}

struct WebImageEncoder;

impl ImageEncoder for WebImageEncoder {
    /// The port belongs to the calling Wasm worker. The codec retains just
    /// one result until we have allocated the exact output buffer in Wasm.
    fn encode(
        &self,
        image: image_resource::Rgba8View<'_>,
        mime: &'static str,
        quality: f64,
    ) -> Option<(&'static str, Vec<u8>)> {
        let len = unsafe {
            encode_rgba(
                image.width, image.height, image.pixels.as_ptr(), image.pixels.len(),
                image.alpha == image_resource::PaintImageAlphaType::Premultiplied,
                mime.as_ptr(), mime.len(), quality,
            )
        };
        if len == 0 {
            return None;
        }
        let mut out = Vec::new();
        if out.try_reserve_exact(len.unsigned_abs() as usize).is_err() {
            unsafe { take_encoded(std::ptr::null_mut(), 0) };
            return None;
        }
        out.resize(len.unsigned_abs() as usize, 0);
        unsafe { take_encoded(out.as_mut_ptr(), out.len()) }
            .then_some((if len < 0 { "image/png" } else { mime }, out))
    }
}

pub struct WebImageProvider;

#[derive(Default)]
struct WebImageDecoder {
    supported_sizes: Vec<IntrinsicSize>,
}

struct ImageBackends {
    types: Vec<&'static str>,
    jpeg_webcodecs: bool,
    gif_webcodecs: bool,
}

impl ImageProvider for WebImageProvider {
    fn create_decoder(&self) -> Option<Rc<RefCell<dyn ImageDecoder>>> {
        Some(Rc::new(RefCell::new(WebImageDecoder::default())))
    }

    fn create_encoder(&self) -> Option<Rc<dyn ImageEncoder>> {
        Some(Rc::new(WebImageEncoder))
    }
}

// Each Wasm Worker owns a dedicated port. Release the pending frame and
// decoder also when an allocation, size check or later frame fails.
struct PendingImage;
impl Drop for PendingImage {
    fn drop(&mut self) {
        unsafe { discard() };
    }
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn pixels(len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| io::ErrorKind::OutOfMemory)?;
    bytes.resize(len, 0);
    Ok(bytes)
}

impl WebImageDecoder {
    fn backends() -> &'static ImageBackends {
        static BACKENDS: OnceLock<ImageBackends> = OnceLock::new();
        BACKENDS.get_or_init(|| {
            let mut types = Vec::new();
            let mut jpeg_webcodecs = false;
            let mut gif_webcodecs = false;
            for &mime in BITMAP_TYPES {
                let backend = unsafe { supports(mime.as_ptr(), mime.len()) };
                if backend != 0 {
                    types.push(mime);
                }
                if mime == ImageCodec::Jpeg.MimeType() {
                    jpeg_webcodecs = backend == 2;
                } else if mime == ImageCodec::Gif.MimeType() {
                    gif_webcodecs = backend == 2;
                }
            }
            ImageBackends {
                types,
                jpeg_webcodecs,
                gif_webcodecs,
            }
        })
    }

    fn codec(&self, bytes: &[u8]) -> Option<ImageCodec> {
        SniffImageCodec(bytes, true).filter(|c| self.SupportedTypes().contains(&c.MimeType()))
    }
}

/// ImageFrameGenerator::DecodeAndScale (image_frame_generator.cc:107-202).
/// Raster workers share one indexed codec for this generator. Do not create
/// a host decoder for an image that is never drawn.
struct WebGifFrames {
    id: OnceLock<u64>,
    size: IntrinsicSize,
    count: usize,
}

impl ImageFrameDecoder for WebGifFrames {
    fn DecodeFrame(&self, bytes: &[u8], index: usize, pixels: &mut [u8]) -> io::Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let id = *self.id.get_or_init(|| NEXT_ID.fetch_add(1, Ordering::Relaxed));
        if !unsafe {
            decode_frame(
                id, bytes.as_ptr(), bytes.len(), index, self.size.width, self.size.height,
                self.count, pixels.as_mut_ptr(), pixels.len(),
            )
        } {
            return Err(invalid());
        }
        Ok(())
    }
}

impl Drop for WebGifFrames {
    fn drop(&mut self) {
        if let Some(&id) = self.id.get() {
            unsafe { release_animation(id) };
        }
    }
}

impl ImageDecoder for WebImageDecoder {
    fn SupportedTypes(&self) -> &'static [&'static str] {
        &Self::backends().types
    }

    fn CanDecode(&self, bytes: &[u8]) -> bool {
        self.codec(bytes).is_some()
    }

    fn BackgroundFactory(&self) -> Option<Arc<dyn Fn() -> Box<dyn ImageDecoder> + Send + Sync>> {
        Some(Arc::new(|| Box::new(WebImageDecoder::default())))
    }

    fn DecodeAnimation(
        &mut self,
        input: &ImageDecodeInput<'_>,
    ) -> io::Result<Option<ImageAnimation>> {
        if !Self::backends().gif_webcodecs || self.codec(input.bytes) != Some(ImageCodec::Gif) {
            return Ok(None);
        }
        if input.bytes.len() > 64 * 1024 * 1024 {
            return Err(invalid());
        }
        let Some(track) = image_decoders::gif::AnimationTimeline(input.bytes, 65535) else {
            return Ok(None);
        };
        // Only one raster destination is allocated per frame request.
        let size = track.size;
        if !(1..=32768).contains(&size.width)
            || !(1..=32768).contains(&size.height)
            || size.width * size.height > 64 * 1024 * 1024
        {
            return Err(invalid());
        }
        Ok(Some(ImageAnimation {
            metadata: ImageFrameMetadata {
                filename_extension: Some("gif"),
                size,
                orientation: ImageOrientation::kDefault,
                alpha_type: image_resource::PaintImageAlphaType::Unpremultiplied,
                opaque: false,
            },
            decoder: Box::new(WebGifFrames {
                id: OnceLock::new(),
                size,
                count: track.durations.len(),
            }),
            durations: track.durations,
            repetition_count: track.repetition_count,
        }))
    }

    fn DecodeSize(
        &mut self,
        input: &ImageDecodeInput<'_>,
    ) -> io::Result<Option<ImageFrameMetadata>> {
        self.supported_sizes.clear();
        let codec = self.codec(input.bytes);
        if !matches!(codec, Some(ImageCodec::Jpeg | ImageCodec::Png)) {
            return Ok(None);
        }
        if input.bytes.len() > 64 * 1024 * 1024 {
            return Err(invalid());
        }
        let header = if codec == Some(ImageCodec::Png) {
            image_decoders::png_image_decoder::DecodeSize(input.bytes).map(|m| (m, Vec::new()))
        } else {
            image_decoders::jpeg_image_decoder::DecodeSize(input.bytes)
        };
        let Some((mut metadata, sizes)) = header else {
            return Ok(None);
        };
        let size = metadata.size;
        if !(1..=32768).contains(&size.width)
            || !(1..=32768).contains(&size.height)
            || size.width * size.height > 64 * 1024 * 1024
        {
            return Err(invalid());
        }
        // createImageBitmap materializes an oriented snapshot. WebCodecs
        // supplies unrotated storage and a separate orientation instead.
        if codec == Some(ImageCodec::Jpeg) && !Self::backends().jpeg_webcodecs {
            if metadata.orientation.uses_width_as_height() {
                std::mem::swap(&mut metadata.size.width, &mut metadata.size.height);
            }
            metadata.orientation = ImageOrientation::kDefault;
        }
        self.supported_sizes = sizes;
        if metadata.size != size {
            for size in &mut self.supported_sizes {
                std::mem::swap(&mut size.width, &mut size.height);
            }
        }
        Ok(Some(metadata))
    }

    fn GetSupportedDecodeSizes(&self) -> &[IntrinsicSize] {
        &self.supported_sizes
    }

    fn DecodeToSize(
        &mut self,
        input: &ImageDecodeInput<'_>,
        desired_size: IntrinsicSize,
    ) -> io::Result<DecodedImage> {
        self.decode_image(input, Some(desired_size), None)
    }

    fn DecodeInto(
        &mut self,
        input: &ImageDecodeInput<'_>,
        metadata: &ImageFrameMetadata,
        size: IntrinsicSize,
        pixels: &mut [u8],
    ) -> io::Result<()> {
        let desired = (size != metadata.size).then_some(size);
        self.decode_image(input, desired, Some((metadata, pixels))).map(drop)
    }

    fn Decode(&mut self, input: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
        self.decode_image(input, None, None)
    }
}

impl WebImageDecoder {
    fn decode_image(
        &self,
        input: &ImageDecodeInput<'_>,
        desired_size: Option<IntrinsicSize>,
        destination: Option<(&ImageFrameMetadata, &mut [u8])>,
    ) -> io::Result<DecodedImage> {
        let bytes = input.bytes;
        let codec = self.codec(bytes).ok_or_else(invalid)?;
        let desired = desired_size.unwrap_or_default();
        if desired_size.is_some()
            && (codec != ImageCodec::Jpeg || desired.width == 0 || desired.height == 0)
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mime = codec.MimeType();
        let icon = (codec == ImageCodec::Icon)
            .then(|| SelectIconFrame(bytes))
            .transpose()?;
        let header = icon.as_ref().map_or(&[][..], |frame| &frame.header[..]);
        let mut info = [0u32; 5];
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(invalid());
        }
        // ImageDecoderCore::Decode (image_decoder_core.cc:324-344)
        // prefers planar YUV. Full-size software draws need the bitmap
        // decoder's RGB output. ImageBitmap applies EXIF on decode, so only
        // use it for identity stills. Reuse the generator's metadata when
        // present. JPEG scaled IDCT already disables YUV (jpeg_image_decoder.cc:899).
        let rgb_still = match codec {
            ImageCodec::Webp => IsSimpleLossyWebPImage(bytes),
            ImageCodec::Jpeg if desired_size.is_none() && Self::backends().jpeg_webcodecs => {
                let orientation = match &destination {
                    Some((metadata, _)) => Some(metadata.orientation),
                    None => image_decoders::jpeg_image_decoder::DecodeSize(bytes)
                        .map(|(metadata, _)| metadata.orientation),
                };
                orientation == Some(ImageOrientation::kDefault)
            }
            _ => false,
        };
        if !unsafe {
            decode(
                mime.as_ptr(),
                mime.len(),
                bytes.as_ptr(),
                bytes.len(),
                header.as_ptr(),
                header.len(),
                info.as_mut_ptr(),
                desired.width,
                desired.height,
                rgb_still,
            )
        } {
            return Err(if desired_size.is_some() {
                io::ErrorKind::Unsupported.into()
            } else {
                invalid()
            });
        }
        let _pending = PendingImage;
        let [width, height, orientation, count, loops] = info;
        // The host may ignore the size hint. Discard the frame before
        // allocating Wasm pixels and let cc scale the original candidate.
        if desired_size.is_some() && (width, height, count) != (desired.width, desired.height, 1) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if !(1..=32768).contains(&width)
            || !(1..=32768).contains(&height)
            || icon
                .as_ref()
                .is_some_and(|frame| (width, height) != (frame.width, frame.height))
        {
            return Err(invalid());
        }
        // Keep the still AVIF budget. Bound all retained animation buffers,
        // including the separate copy of frame zero owned by DecodedImage.
        let area = width * height;
        let buffers = if count > 1 {
            count.saturating_add(1)
        } else {
            1
        };
        if (codec == ImageCodec::Avif && area > 16 * 1024 * 1024)
            || area > (64 * 1024 * 1024) / buffers
            || !(1..=65535).contains(&count)
        {
            return Err(invalid());
        }
        let len = area as usize * 4;
        let mut image = DecodedImage {
            filename_extension: Some(codec.FilenameExtension()),
            width,
            height,
            orientation: ImageOrientation::from_exif(orientation as u8),
            hot_spot: icon.and_then(|frame| frame.hot_spot),
            ..Default::default()
        };
        let copy_frame = |index, dest: &mut [u8]| {
            let micros = unsafe { copy_rgba(index, dest.as_mut_ptr(), dest.len()) };
            if !micros.is_finite() || micros < 0.0 {
                return Err(invalid());
            }
            Ok(Duration::from_micros(micros as u64))
        };
        if let Some((metadata, target)) = destination {
            if count != 1 {
                return Err(invalid());
            }
            image.animation =
                PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static());
            metadata.ValidateFrame(&image, desired_size.unwrap_or(metadata.size), target.len())?;
            // copy_rgba writes the final Wasm allocation supplied by cc.
            // Only the validated metadata returns to DecodeInto.
            copy_frame(0, target)?;
            return Ok(image);
        }
        image.rgba8 = pixels(len)?;
        if count > 1 {
            image
                .animation_frames
                .try_reserve_exact(count as usize)
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
            for index in 0..count as usize {
                let mut rgba8 = pixels(len)?;
                let duration = copy_frame(index, &mut rgba8)?;
                image
                    .animation_frames
                    .push(DecodedImageFrame { duration, rgba8 });
            }
            image
                .rgba8
                .copy_from_slice(&image.animation_frames[0].rgba8);
            image.animation = PaintImageAnimationMetadata::Known(PaintImageAnimationInfo {
                animation_type: PaintImageAnimationType::Animated,
                repetition_count: loops as i32,
                frame_count: count as usize,
            });
        } else {
            copy_frame(0, &mut image.rgba8)?;
            image.animation =
                PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static());
        }
        Ok(image)
    }
}
