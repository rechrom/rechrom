//! Blink jpeg_image_decoder.cc:518-530,1086-1093. Read through the JPEG
//! header and stop before starting pixel decompression.
use image_codec::StaticImageMetadata;
use image_resource::{ImageOrientation, IntrinsicSize};
use zune_jpeg::{zune_core::bytestream::ZCursor, JpegDecoder, SampleRatios};

pub fn DecodeSize(bytes: &[u8]) -> Option<(StaticImageMetadata, Vec<IntrinsicSize>)> {
    let (metadata, sampling) = ReadHeader(bytes)?;
    Some((metadata, GetSupportedDecodeSizes(metadata.size, sampling)))
}

pub(crate) fn ReadHeader(bytes: &[u8]) -> Option<(StaticImageMetadata, SampleRatios)> {
    // Keep incomplete responses on the codec's normal validation path.
    if !bytes.ends_with(&[0xff, 0xd9]) {
        return None;
    }
    let mut header = JpegDecoder::new(ZCursor::new(bytes));
    header.decode_headers().ok()?;
    let info = header.info()?;
    let orientation = info
        .exif_data
        .as_deref()
        .and_then(image::metadata::Orientation::from_exif_chunk)
        .map_or(ImageOrientation::kDefault, |o| {
            ImageOrientation::from_exif(o.to_exif())
        });
    let size = IntrinsicSize {
        width: info.width.into(),
        height: info.height.into(),
    };
    let metadata = StaticImageMetadata {
        size,
        orientation,
        filename_extension: Some("jpg"),
        alpha_type: image_resource::PaintImageAlphaType::Unpremultiplied,
        opaque: true,
    };
    Some((metadata, info.sample_ratio))
}

// Blink jpeg_image_decoder.cc:331-344,428-462. A partial MCU can expose
// padding from the encoder at reduced resolution.
fn GetSupportedDecodeSizes(size: IntrinsicSize, sampling: SampleRatios) -> Vec<IntrinsicSize> {
    let (h, v) = match sampling {
        SampleRatios::None => (1, 1),
        SampleRatios::H => (2, 1),
        SampleRatios::V => (1, 2),
        SampleRatios::HV => (2, 2),
        SampleRatios::Generic(h @ 1..=4, v @ 1..=4) => (h as u32, v as u32),
        _ => return Vec::new(),
    };
    let IntrinsicSize { width, height } = size;
    if width % (h * 8) != 0 || height % (v * 8) != 0 {
        return Vec::new();
    }
    (1..=8)
        .map(|n| IntrinsicSize {
            width: width / 8 * n,
            height: height / 8 * n,
        })
        .collect()
}
