//! WebCodecs and Canvas supply pixels. The loader owns format admission,
//! icon selection and the complete frame timeline consumed by the compositor.
#![allow(non_snake_case)]

use image_decoders::{
    decoder_admission::{ImageCodec, SniffImageCodec},
    image_decoder::{DecodedImage, DecodedImageFrame, ImageDecodeInput, ImageDecoder},
    skia_image_decoder::BITMAP_TYPES,
    ImageProvider, SelectIconFrame,
};
use image_resource::{
    ImageOrientation, PaintImageAnimationInfo, PaintImageAnimationMetadata, PaintImageAnimationType,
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
    fn supports(mime: *const u8, len: usize) -> bool;
    fn decode(
        mime: *const u8,
        mime_len: usize,
        bytes: *const u8,
        len: usize,
        icon_header: *const u8,
        icon_len: usize,
        info: *mut u32,
    ) -> bool;
    // Frame duration in microseconds, negative on failure.
    fn copy_rgba(index: usize, pixels: *mut u8, len: usize) -> f64;
    fn discard();
}

pub struct WebImageProvider;
struct WebImageDecoder;

impl ImageProvider for WebImageProvider {
    fn create_decoder(&self) -> Rc<RefCell<dyn ImageDecoder>> {
        Rc::new(RefCell::new(WebImageDecoder))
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
    fn codec(&self, bytes: &[u8]) -> Option<ImageCodec> {
        SniffImageCodec(bytes, true).filter(|c| self.SupportedTypes().contains(&c.MimeType()))
    }
}

impl ImageDecoder for WebImageDecoder {
    fn SupportedTypes(&self) -> &'static [&'static str] {
        static TYPES: OnceLock<Vec<&'static str>> = OnceLock::new();
        TYPES.get_or_init(|| {
            BITMAP_TYPES
                .iter()
                .copied()
                .filter(|mime| unsafe { supports(mime.as_ptr(), mime.len()) })
                .collect()
        })
    }

    fn CanDecode(&self, bytes: &[u8]) -> bool {
        self.codec(bytes).is_some()
    }

    fn BackgroundFactory(&self) -> Option<Arc<dyn Fn() -> Box<dyn ImageDecoder> + Send + Sync>> {
        Some(Arc::new(|| Box::new(WebImageDecoder)))
    }

    fn Decode(&mut self, input: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
        let bytes = input.bytes;
        let codec = self.codec(bytes).ok_or_else(invalid)?;
        let mime = codec.MimeType();
        let icon = (codec == ImageCodec::Icon)
            .then(|| SelectIconFrame(bytes))
            .transpose()?;
        let header = icon.as_ref().map_or(&[][..], |frame| &frame.header[..]);
        let mut info = [0u32; 5];
        if bytes.len() > 64 * 1024 * 1024
            || !unsafe {
                decode(
                    mime.as_ptr(),
                    mime.len(),
                    bytes.as_ptr(),
                    bytes.len(),
                    header.as_ptr(),
                    header.len(),
                    info.as_mut_ptr(),
                )
            }
        {
            return Err(invalid());
        }
        let _pending = PendingImage;
        let [width, height, orientation, count, loops] = info;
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
            rgba8: pixels(len)?,
            ..Default::default()
        };
        let copy_frame = |index, dest: &mut [u8]| {
            let micros = unsafe { copy_rgba(index, dest.as_mut_ptr(), dest.len()) };
            if !micros.is_finite() || micros < 0.0 {
                return Err(invalid());
            }
            Ok(Duration::from_micros(micros as u64))
        };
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
