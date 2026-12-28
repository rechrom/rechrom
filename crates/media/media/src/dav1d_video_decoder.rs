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
//!
//! As in Chromium, the decoder runs dav1d's thread pool with frame
//! threading (GetDecoderThreadCounts / GetRecommendedThreadCount), so a
//! picture may come out of a later Decode than its buffer's; the pipeline's
//! VideoDecoderStream gives each output its input timestamp in order.
//! rav1d is built without its `asm` feature (its x86 assembly needs NASM,
//! a system tool the build does not require), so the DSP runs its Rust
//! fallbacks.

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

/// rav1d reports the target's negated errno (including WASI's EAGAIN).
const DAV1D_EAGAIN: i32 = -libc::EAGAIN;

/// The most send / get rounds one call makes before it gives up (a decoder
/// that neither accepts data nor returns pictures).
const MAX_ITERATIONS: usize = 1024;

/// media::limits::kMinVideoDecodeThreads / kMaxVideoDecodeThreads
/// (media/base/limits.h:96-99).
const MIN_VIDEO_DECODE_THREADS: usize = 2;
const MAX_VIDEO_DECODE_THREADS: usize = 16;
/// media::limits::kMaxCanvas (media/base/limits.h:24): 23170 x 23170.
const MAX_CANVAS: u32 = (1 << 29) - 1;

/// GetDecoderThreadCounts (dav1d_video_decoder.cc:32-56): (tile threads,
/// frame threads) for the coded height.
fn GetDecoderThreadCounts(coded_height: u32) -> (usize, usize) {
    if coded_height >= 700 {
        (4, 3)
    } else if coded_height >= 300 {
        (3, 2)
    } else {
        (2, 2)
    }
}

/// VideoDecoder::GetRecommendedThreadCount (media/base/video_decoder.cc:
/// 39-64): the desired count bounded by the logical processors, then
/// clamped to [kMinVideoDecodeThreads, kMaxVideoDecodeThreads] (two threads
/// at least, so decoding progresses outside each Decode call).
fn GetRecommendedThreadCount(desired_threads: usize) -> i32 {
    // rav1d uses parking_lot for its private pool. Its wasm32 parker
    // panics on contention, even under WASI threads. Decode on the
    // pipeline's existing media thread, including during flush and close.
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    desired_threads
        .min(processors)
        .clamp(MIN_VIDEO_DECODE_THREADS, MAX_VIDEO_DECODE_THREADS) as i32
}

/// The optional software AV1 service. Image/avif uses its own container decoder.
pub struct Dav1dDecoderService;

impl crate::VideoDecoderService for Dav1dDecoderService {
    fn SupportedCodecs(&self) -> VideoCodecSupport {
        VideoCodecSupport { av1: true, ..Default::default() }
    }

    fn CreateVideoDecoder(&self, config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>> {
        if config.codec != VideoCodec::Av1 {
            return None;
        }
        Some(Box::new(Dav1dVideoDecoder::Open(config)?))
    }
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
        // dav1d_video_decoder.cc:291-303: the tile and frame thread counts
        // for the coded height, as one pool of
        // frame_threads * (tile_threads + 1), through
        // VideoDecoder::GetRecommendedThreadCount.
        let (tile_threads, frame_threads) = GetDecoderThreadCounts(config.coded_height);
        settings.n_threads = GetRecommendedThreadCount(frame_threads * (tile_threads + 1));
        // dav1d_video_decoder.cc:305-309: max_frame_delay = 1 only for
        // low-delay (realtime) streams; a media element's stream keeps
        // dav1d's default frame threading, so a Decode returns while its
        // frame decodes on the pool and the picture comes out of a later
        // Decode (the pipeline gives it its own input timestamp).
        // Only the highest spatial layer (dav1d_video_decoder.cc:311-312).
        settings.all_layers = 0;
        // dav1d_video_decoder.cc:317-318: limits::kMaxCanvas.
        settings.frame_size_limit = MAX_CANVAS;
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

    // Dav1dVideoDecoder::DecodeBuffer (dav1d_video_decoder.cc:427-516) for
    // a buffer: while the data is not fully taken, dav1d_send_data (EAGAIN:
    // a picture must be taken first), then one dav1d_get_picture, whose
    // EAGAIN only means no picture is ready yet. The loop ends right after
    // the get that follows the send which took the last byte: a further
    // get would drain (block on) the frames still decoding on the pool,
    // which is what frame threading lets the next Decode overlap.
    fn SendData(&mut self, payload: &[u8], frames: &mut Vec<VideoFrameResource>) -> Result<(), VideoDecodeError> {
        let Some(mut data) = DataWrapper::Wrap(payload) else {
            return Ok(());
        };
        let context = self.context;
        for _ in 0..MAX_ITERATIONS {
            if !data.HasData() {
                return Ok(());
            }
            // SAFETY: live context and data.
            let result = unsafe { dav1d_send_data(context, NonNull::new(&mut data.0 as *mut Dav1dData)).0 };
            if result < 0 && result != DAV1D_EAGAIN {
                return Err(VideoDecodeError::Failed(format!("dav1d_send_data returned {result}")));
            }
            // Even if dav1d_send_data returned EAGAIN, try dav1d_get_picture.
            if let Some(frame) = self.GetPicture()? {
                frames.push(frame);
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
        if !high && layout == DAV1D_PIXEL_LAYOUT_I420 {
            // 8-bit 4:2:0 (the common case): interleave whole rows.
            for row in 0..chroma_height {
                // SAFETY: an 8-bit 4:2:0 chroma row holds `chroma_width`
                // samples at its stride, for `chroma_height` rows.
                let (u_row, v_row) = unsafe {
                    (
                        std::slice::from_raw_parts(u_plane.offset(c_stride * row as isize), chroma_width),
                        std::slice::from_raw_parts(v_plane.offset(c_stride * row as isize), chroma_width),
                    )
                };
                let out = &mut uv[row * uv_stride..(row + 1) * uv_stride];
                for ((pair, u), v) in out.chunks_exact_mut(2).zip(u_row).zip(v_row) {
                    pair[0] = *u;
                    pair[1] = *v;
                }
            }
        } else {
            for row in 0..chroma_height {
                for column in 0..chroma_width {
                    let source_x = column * x_step;
                    let source_y = row * y_step;
                    uv[row * uv_stride + column * 2] = sample(u_plane, c_stride, source_x, source_y);
                    uv[row * uv_stride + column * 2 + 1] = sample(v_plane, c_stride, source_x, source_y);
                }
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
