//! media::Dav1dVideoDecoder (media/filters/dav1d_video_decoder.cc at
//! 6c1d401f): the in-process software AV1 decoder, over rav1d (the Rust
//! dav1d the AVIF decoder already uses).
//!
//! Each output picture is copied once into NV12 planes (the conversion to
//! the compositor's frame format: Chromium wraps dav1d's I420 planes and the
//! VideoResourceUpdater converts them); 10- and 12-bit pictures are reduced
//! to 8 bits. Deviations: full-range content is tagged limited range (the
//! frame vocabulary has no full range yet), and 4:2:2 / 4:4:4 pictures are
//! subsampled to 4:2:0 by taking every other chroma sample.

use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::Arc;

use image_resource::{
    ImageOrientation, VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace, VideoPixelFormat,
    VideoTransferFunction,
};
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422, DAV1D_PIXEL_LAYOUT_I444,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_flush, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

use crate::video_decoder::{
    DecoderBuffer, VideoCodec, VideoCodecSupport, VideoDecodeError, VideoDecoder, VideoDecoderConfig,
    VideoFrameResource,
};

/// DAV1D_ERR(EAGAIN): rav1d reports errno values negated (libc's EAGAIN:
/// 35 on Apple platforms, 11 elsewhere, MSVC included).
#[cfg(any(target_os = "macos", target_os = "ios"))]
const DAV1D_EAGAIN: i32 = -35;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
const DAV1D_EAGAIN: i32 = -11;

/// The most pictures one call drains before it gives up (a decoder that
/// neither accepts data nor returns pictures).
const MAX_ITERATIONS: usize = 1024;

/// The codecs this software decoder covers.
pub fn SupportedCodecs() -> VideoCodecSupport {
    VideoCodecSupport {
        av1: true,
        ..Default::default()
    }
}

/// Dav1dVideoDecoder::Initialize for an AV1 config; None for any other
/// codec or when rav1d fails to open.
pub fn Create(config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>> {
    if config.codec != VideoCodec::Av1 {
        return None;
    }
    let decoder = Dav1dVideoDecoder::Open(config)?;
    Some(Box::new(decoder))
}

struct PictureWrapper(Dav1dPicture);

impl Drop for PictureWrapper {
    fn drop(&mut self) {
        // SAFETY: the picture is default-initialized or filled by
        // dav1d_get_picture, and unref'd only here.
        unsafe { dav1d_picture_unref(NonNull::new(&mut self.0 as *mut Dav1dPicture)) };
    }
}

struct DataWrapper(Dav1dData);

impl DataWrapper {
    fn Wrap(payload: &[u8]) -> Option<Self> {
        if payload.is_empty() {
            return None;
        }
        let mut wrapper = Self(Dav1dData::default());
        // SAFETY: dav1d_data_create allocates `payload.len()` bytes owned by
        // the data, which the copy fills.
        unsafe {
            let data = dav1d_data_create(Some(NonNull::from(&mut wrapper.0)), payload.len());
            if data.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(payload.as_ptr(), data, payload.len());
        }
        Some(wrapper)
    }
    fn HasData(&self) -> bool {
        self.0.sz > 0 && self.0.data.is_some()
    }
}

impl Drop for DataWrapper {
    fn drop(&mut self) {
        // SAFETY: live data storage, unref'd only here.
        unsafe { dav1d_data_unref(NonNull::new(&mut self.0 as *mut Dav1dData)) };
    }
}

pub struct Dav1dVideoDecoder {
    context: Option<Dav1dContext>,
    /// av1C's configOBUs, sent before the first buffer after (re)opening.
    config_obus: Vec<u8>,
    config_sent: bool,
}

// SAFETY: the context is a reference-counted rav1d context; the decoder is
// used by one media thread at a time (VideoDecoder's sequence).
unsafe impl Send for Dav1dVideoDecoder {}

impl Dav1dVideoDecoder {
    // dav1d_video_decoder.cc Initialize: dav1d_default_settings, the thread
    // count for the coded size, dav1d_open.
    fn Open(config: &VideoDecoderConfig) -> Option<Self> {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        // SAFETY: dav1d_default_settings writes the whole struct.
        let mut settings = unsafe {
            dav1d_default_settings(NonNull::new(settings.as_mut_ptr())?);
            settings.assume_init()
        };
        // GetDecoderThreadCounts (dav1d_video_decoder.cc): more threads for
        // larger frames, bounded by the processors.
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        let wanted = if config.coded_height >= 1080 {
            8
        } else if config.coded_height >= 720 {
            4
        } else {
            2
        };
        settings.n_threads = wanted.min(processors).max(1) as i32;
        // One frame in flight: each temporal unit's picture comes out of
        // the send that decoded it (the pipeline stamps it with that
        // packet's time), and dav1d_get_picture never waits on frame
        // threads that have not finished (dav1d_video_decoder.cc sets the
        // same for low-delay streams).
        settings.max_frame_delay = 1;
        let mut context: Option<Dav1dContext> = None;
        // SAFETY: valid settings and output slot.
        let result = unsafe { dav1d_open(Some(NonNull::from(&mut context)), Some(NonNull::from(&mut settings))).0 };
        if result != 0 || context.is_none() {
            eprintln!("rechrom-media: dav1d_open returned {result}");
            return None;
        }
        // av1C (ISO/IEC 14496-15 AV1CodecConfigurationRecord): 4 bytes, then
        // the configOBUs.
        let config_obus = config.extra_data.get(4..).map(<[u8]>::to_vec).unwrap_or_default();
        Some(Self {
            context,
            config_obus,
            config_sent: false,
        })
    }

    fn SendData(&mut self, payload: &[u8], frames: &mut Vec<VideoFrameResource>) -> Result<(), VideoDecodeError> {
        let Some(mut data) = DataWrapper::Wrap(payload) else {
            return Ok(());
        };
        let context = self.context;
        for _ in 0..MAX_ITERATIONS {
            let mut sent = false;
            if data.HasData() {
                // SAFETY: live context and data.
                let result = unsafe { dav1d_send_data(context, NonNull::new(&mut data.0 as *mut Dav1dData)).0 };
                if result < 0 && result != DAV1D_EAGAIN {
                    return Err(VideoDecodeError::Failed(format!("dav1d_send_data returned {result}")));
                }
                sent = result == 0;
            }
            match self.GetPicture()? {
                Some(frame) => frames.push(frame),
                None if data.HasData() => {
                    // Neither accepted nor output: the decoder's threads
                    // are still working on the frame in flight.
                    if !sent {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
                None => return Ok(()),
            }
        }
        Err(VideoDecodeError::Failed("dav1d made no progress".into()))
    }

    // dav1d_get_picture: Some(frame), or None on EAGAIN.
    fn GetPicture(&mut self) -> Result<Option<VideoFrameResource>, VideoDecodeError> {
        let mut picture = PictureWrapper(Dav1dPicture::default());
        // SAFETY: live context and picture storage.
        let result = unsafe { dav1d_get_picture(self.context, NonNull::new(&mut picture.0 as *mut Dav1dPicture)).0 };
        if result == DAV1D_EAGAIN {
            return Ok(None);
        }
        if result < 0 {
            return Err(VideoDecodeError::Failed(format!("dav1d_get_picture returned {result}")));
        }
        ConvertPicture(&picture.0)
            .map(Some)
            .ok_or_else(|| VideoDecodeError::Failed("invalid rav1d picture".into()))
    }
}

impl VideoDecoder for Dav1dVideoDecoder {
    fn Decode(&mut self, buffer: &DecoderBuffer<'_>) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
        let mut frames = Vec::new();
        if !self.config_sent {
            self.config_sent = true;
            if !self.config_obus.is_empty() {
                let config = std::mem::take(&mut self.config_obus);
                let sent = self.SendData(&config, &mut frames);
                self.config_obus = config;
                sent?;
            }
        }
        self.SendData(buffer.data, &mut frames)?;
        Ok(frames)
    }

    fn Flush(&mut self) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
        let mut frames = Vec::new();
        for _ in 0..MAX_ITERATIONS {
            match self.GetPicture()? {
                Some(frame) => frames.push(frame),
                None => break,
            }
        }
        Ok(frames)
    }

    fn Reset(&mut self) {
        if let Some(context) = self.context {
            // SAFETY: live context.
            unsafe { dav1d_flush(context) };
        }
        self.config_sent = false;
    }
}

impl Drop for Dav1dVideoDecoder {
    fn drop(&mut self) {
        if self.context.is_some() {
            // SAFETY: the context from dav1d_open, closed once.
            unsafe { dav1d_close(Some(NonNull::from(&mut self.context))) };
        }
        self.context = None;
    }
}

// The picture's planes as NV12 (Y, then interleaved U/V at 4:2:0).
fn ConvertPicture(picture: &Dav1dPicture) -> Option<VideoFrameResource> {
    let width = usize::try_from(picture.p.w).ok().filter(|width| *width > 0)?;
    let height = usize::try_from(picture.p.h).ok().filter(|height| *height > 0)?;
    let bpc = picture.p.bpc;
    if !matches!(bpc, 8 | 10 | 12) {
        return None;
    }
    let layout = picture.p.layout;
    let high = bpc > 8;
    let shift = (bpc - 8) as u32;
    let sample = |plane: *const u8, stride: isize, x: usize, y: usize| -> u8 {
        // SAFETY: x < plane width and y < plane height, checked by the
        // callers against the picture's dimensions; strides are dav1d's.
        unsafe {
            let row = plane.offset(stride * y as isize);
            if high {
                let value = *(row as *const u16).add(x);
                (value >> shift).min(255) as u8
            } else {
                *row.add(x)
            }
        }
    };
    let y_plane = picture.data[0]?.as_ptr() as *const u8;
    let y_stride = picture.stride[0];
    if y_stride <= 0 {
        return None;
    }
    let mut y = vec![0u8; width * height];
    for row in 0..height {
        if high {
            for column in 0..width {
                y[row * width + column] = sample(y_plane, y_stride, column, row);
            }
        } else {
            // SAFETY: an 8-bit row holds `width` samples at its stride.
            let source = unsafe { std::slice::from_raw_parts(y_plane.offset(y_stride * row as isize), width) };
            y[row * width..(row + 1) * width].copy_from_slice(source);
        }
    }
    let chroma_width = width.div_ceil(2);
    let chroma_height = height.div_ceil(2);
    let uv_stride = chroma_width * 2;
    let mut uv = vec![128u8; uv_stride * chroma_height];
    if layout != DAV1D_PIXEL_LAYOUT_I400 {
        let u_plane = picture.data[1]?.as_ptr() as *const u8;
        let v_plane = picture.data[2]?.as_ptr() as *const u8;
        let c_stride = picture.stride[1];
        if c_stride <= 0 {
            return None;
        }
        // The source chroma sample for an output 4:2:0 position.
        let (x_step, y_step) = match layout {
            DAV1D_PIXEL_LAYOUT_I420 => (1, 1),
            DAV1D_PIXEL_LAYOUT_I422 => (1, 2),
            DAV1D_PIXEL_LAYOUT_I444 => (2, 2),
            _ => return None,
        };
        for row in 0..chroma_height {
            for column in 0..chroma_width {
                let source_x = column * x_step;
                let source_y = row * y_step;
                uv[row * uv_stride + column * 2] = sample(u_plane, c_stride, source_x, source_y);
                uv[row * uv_stride + column * 2 + 1] = sample(v_plane, c_stride, source_x, source_y);
            }
        }
    }
    // The sequence header's color description (AV1 spec 6.4.2:
    // 1 = BT.709, 5 = BT.470BG, 6 = SMPTE 170M).
    let (matrix, primaries) = match picture.seq_hdr {
        // SAFETY: the sequence header lives as long as the picture.
        Some(header) => {
            let header = unsafe { header.as_ref() };
            (
                match header.mtrx {
                    5 | 6 => VideoColorMatrix::Smpte170M,
                    _ => VideoColorMatrix::Bt709,
                },
                match header.pri {
                    5 | 6 => VideoColorPrimaries::Smpte170M,
                    _ => VideoColorPrimaries::Bt709,
                },
            )
        }
        None => (VideoColorMatrix::Bt709, VideoColorPrimaries::Bt709),
    };
    let resource = VideoFrameResource {
        width: width as u32,
        height: height as u32,
        orientation: ImageOrientation::kDefault,
        format: VideoPixelFormat::Nv12,
        color_space: VideoColorSpace {
            primaries,
            transfer: VideoTransferFunction::Bt709,
            matrix,
            range: VideoColorRange::Limited,
        },
        y_stride: width,
        uv_stride,
        y_plane: Arc::new(y),
        uv_plane: Arc::new(uv),
    };
    resource.Validate().then_some(resource)
}
