//! GIFImageDecoder delegates frame enumeration to the codec (gif_image_decoder.cc:45-55,
//! skia_image_decoder_base.cc:135-174,190-198,234-239 at 6c1d401f).
//! Read descriptors and timing without expanding LZW data or retaining frame bodies.
use image_resource::IntrinsicSize;
use std::time::Duration;

pub struct GifTimeline {
    pub size: IntrinsicSize,
    pub durations: Vec<Duration>,
    pub repetition_count: i32,
}

/// A still, an unsupported header or an incomplete timeline leaves the
/// original bytes to the selected full decoder for its normal admission.
pub fn AnimationTimeline(bytes: &[u8], max_frames: usize) -> Option<GifTimeline> {
    let mut options = ::gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let mut reader = options.read_info(bytes).ok()?;
    let size = IntrinsicSize {
        width: u32::from(reader.width()),
        height: u32::from(reader.height()),
    };
    let mut durations = Vec::new();
    while let Some(frame) = reader.next_frame_info().ok()? {
        if durations.len() >= max_frames {
            return None;
        }
        durations.push(Duration::from_millis(u64::from(frame.delay) * 10));
    }
    if durations.len() < 2 {
        return None;
    }
    // BitmapImage::RepetitionCount, bitmap_image.cc:636-656. A positive
    // GIF repeat count omits the initial play. Zero here denotes loop once.
    let repetition_count = match reader.repeat() {
        ::gif::Repeat::Infinite => -1,
        ::gif::Repeat::Finite(0) => 0,
        ::gif::Repeat::Finite(count) => i32::from(count) + 1,
    };
    Some(GifTimeline {
        size,
        durations,
        repetition_count,
    })
}
