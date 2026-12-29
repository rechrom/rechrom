//! WebCodecs still-image adapter. Each Wasm thread has its own Worker and
//! owns at most one pending VideoFrame between decode and copy.
use image_decoders::{image_decoder::DecodedImage, DefaultImageProvider, ImageProvider};
use image_resource::{ImageOrientation, PaintImageAnimationInfo, PaintImageAnimationMetadata};
use std::io;

#[link(wasm_import_module = "avif")]
extern "C" {
    fn available() -> bool;
    fn decode(bytes: *const u8, len: usize, dimensions: *mut u32) -> bool;
    fn copy_rgba(pixels: *mut u8, len: usize) -> bool;
    fn discard();
}

pub fn images() -> impl ImageProvider {
    DefaultImageProvider::with_avif(unsafe { available() }.then_some(decode_avif))
}

fn decode_avif(bytes: &[u8]) -> io::Result<DecodedImage> {
    // Match the built-in still AVIF budget before handing out an RGBA buffer.
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let mut dimensions = [0u32; 3];
    if bytes.len() > 64 * 1024 * 1024
        || !unsafe { decode(bytes.as_ptr(), bytes.len(), dimensions.as_mut_ptr()) }
    {
        return Err(invalid());
    }
    let [width, height, orientation] = dimensions;
    if !(1..=32768).contains(&width) || !(1..=32768).contains(&height)
        || width * height > 16 * 1024 * 1024
    {
        unsafe { discard() };
        return Err(invalid());
    }
    let len = (width * height * 4) as usize;
    let mut rgba8 = Vec::new();
    if rgba8.try_reserve_exact(len).is_err() {
        unsafe { discard() };
        return Err(io::ErrorKind::OutOfMemory.into());
    }
    rgba8.resize(len, 0);
    // The suspending import returns only once copyTo has released the slice.
    if !unsafe { copy_rgba(rgba8.as_mut_ptr(), len) } {
        return Err(invalid());
    }
    Ok(DecodedImage {
        filename_extension: Some("avif"),
        width,
        height,
        orientation: ImageOrientation::from_exif(orientation as u8),
        animation: PaintImageAnimationMetadata::Known(PaintImageAnimationInfo::confirmed_static()),
        rgba8,
        ..Default::default()
    })
}
