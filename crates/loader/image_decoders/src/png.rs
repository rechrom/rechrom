//! Blink png_image_decoder.cc and skia_image_decoder_base.cc:66-111.
//! OnSetData exposes the codec's image info before reading any pixels.
use image::{codecs::png::PngDecoder, ImageDecoder as _};
use image_codec::StaticImageMetadata;
use image_resource::{ImageOrientation, IntrinsicSize, PaintImageAlphaType};
use std::io::Cursor;

pub(crate) fn Reader(bytes: &[u8]) -> image::ImageResult<PngDecoder<Cursor<&[u8]>>> {
    let mut decoder = PngDecoder::with_limits(Cursor::new(bytes), image::Limits::default())?;
    decoder.set_limits(image::Limits::default())?;
    Ok(decoder)
}

/// DeferredImageDecoder::ActivateLazyDecoding (deferred_image_decoder.cc:
/// 333-355). Leave animation, incomplete data and orientation-dependent
/// snapshots with the frame decoder that owns their presentation metadata.
pub fn DecodeSize(bytes: &[u8]) -> Option<StaticImageMetadata> {
    if !bytes.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82") {
        return None;
    }
    let mut decoder = Reader(bytes).ok()?;
    if decoder.is_apng().ok()?
        || decoder.orientation().ok()? != image::metadata::Orientation::NoTransforms
    {
        return None;
    }
    let (width, height) = decoder.dimensions();
    Some(StaticImageMetadata {
        filename_extension: Some("png"),
        size: IntrinsicSize { width, height },
        orientation: ImageOrientation::kDefault,
        alpha_type: PaintImageAlphaType::Unpremultiplied,
        opaque: !decoder.color_type().has_alpha(),
    })
}
