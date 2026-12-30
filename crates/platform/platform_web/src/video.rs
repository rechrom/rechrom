//! WebCodecs behind media::VideoDecoder (Chromium 6c1d401f,
//! media/base/video_decoder.h:76-115). The pipeline owns the demuxer,
//! Annex B conversion, presentation timestamps and playback clock.
#![allow(non_snake_case)]

use image_resource::{
    ImageOrientation, VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace,
    VideoPixelFormat, VideoTransferFunction,
};
use media::video_decoder::{
    DecoderBuffer, VideoCodec, VideoCodecSupport, VideoDecodeError, VideoDecoder,
    VideoDecoderConfig, VideoDecoderService, VideoFrameResource,
};
use std::sync::{Arc, OnceLock};

#[link(wasm_import_module = "video")]
extern "C" {
    fn supports(codec: *const u8, len: usize) -> bool;
    fn configure(codec: *const u8, len: usize, width: u32, height: u32) -> u32;
    fn decode(
        id: u32,
        data: *const u8,
        len: usize,
        timestamp_us: f64,
        key: bool,
        info: *mut u32,
    ) -> bool;
    fn flush(id: u32, info: *mut u32) -> bool;
    fn copy_nv12(
        id: u32,
        y: *mut u8,
        y_len: usize,
        uv: *mut u8,
        uv_len: usize,
        info: *mut u32,
    ) -> bool;
    fn reset(id: u32) -> bool;
    fn close_decoder(id: u32);
}

pub struct WebVideoDecoderService;

// WebCodecs codec registry strings for the 8-bit 4:2:0 formats the
// compositor accepts. Check the actual stream again at initialization.
fn codec_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "avc1.42E01E",
        VideoCodec::Hevc => "hev1.1.6.L93.B0",
        VideoCodec::Vp8 => "vp8",
        VideoCodec::Vp9 => "vp09.00.10.08",
        VideoCodec::Av1 => "av01.0.04M.08",
    }
}

impl VideoDecoderService for WebVideoDecoderService {
    fn SupportedCodecs(&self) -> VideoCodecSupport {
        static SUPPORT: OnceLock<VideoCodecSupport> = OnceLock::new();
        *SUPPORT.get_or_init(|| {
            let mut support = VideoCodecSupport::default();
            for codec in VideoCodec::ALL {
                let name = codec_name(codec);
                if unsafe { supports(name.as_ptr(), name.len()) } {
                    support.Add(codec);
                }
            }
            support
        })
    }

    fn CreateVideoDecoder(&self, config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>> {
        let avc;
        let name = match (config.codec, config.extra_data.as_slice()) {
            (VideoCodec::H264, [1, profile, compatibility, level, ..]) => {
                avc = format!("avc1.{profile:02X}{compatibility:02X}{level:02X}");
                avc.as_str()
            }
            _ => codec_name(config.codec),
        };
        let id = unsafe {
            configure(
                name.as_ptr(),
                name.len(),
                config.coded_width,
                config.coded_height,
            )
        };
        if id == 0 {
            return None;
        }
        Some(Box::new(WebVideoDecoder { id, ready: true }))
    }
}

// Reopening a non-seekable demuxer can briefly put two decoders on one
// media thread. Each one owns its port until its own Drop.
struct WebVideoDecoder {
    id: u32,
    ready: bool,
}

impl Drop for WebVideoDecoder {
    fn drop(&mut self) {
        unsafe { close_decoder(self.id) }
    }
}

fn failure() -> VideoDecodeError {
    VideoDecodeError::Failed("WebCodecs video decode failed".into())
}

fn plane(len: usize) -> Result<Vec<u8>, VideoDecodeError> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len).map_err(|_| failure())?;
    bytes.resize(len, 0);
    Ok(bytes)
}

// Each successful reply describes the next available frame. Width zero
// means the decoder needs more input or has finished draining at EOS.
fn frames(id: u32, mut info: [u32; 3]) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
    let mut output = Vec::new();
    while info[0] != 0 {
        let [width, height, bt601] = info;
        let y_stride = width as usize;
        let uv_stride = y_stride.div_ceil(2) * 2;
        let rows = height as usize;
        let mut y = plane(y_stride.checked_mul(rows).ok_or_else(failure)?)?;
        let mut uv = plane(
            uv_stride
                .checked_mul(rows.div_ceil(2))
                .ok_or_else(failure)?,
        )?;
        if !unsafe {
            copy_nv12(
                id,
                y.as_mut_ptr(),
                y.len(),
                uv.as_mut_ptr(),
                uv.len(),
                info.as_mut_ptr(),
            )
        } {
            return Err(failure());
        }
        let (primaries, matrix) = if bt601 != 0 {
            (VideoColorPrimaries::Smpte170M, VideoColorMatrix::Smpte170M)
        } else {
            (VideoColorPrimaries::Bt709, VideoColorMatrix::Bt709)
        };
        output.push(VideoFrameResource {
            width,
            height,
            orientation: ImageOrientation::kDefault,
            format: VideoPixelFormat::Nv12,
            color_space: VideoColorSpace {
                primaries,
                transfer: VideoTransferFunction::Bt709,
                matrix,
                range: VideoColorRange::Limited,
            },
            y_stride,
            uv_stride,
            y_plane: Arc::new(y),
            uv_plane: Arc::new(uv),
        });
    }
    Ok(output)
}

impl VideoDecoder for WebVideoDecoder {
    fn Decode(
        &mut self,
        buffer: &DecoderBuffer<'_>,
    ) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
        let mut info = [0; 3];
        if !self.ready
            || !unsafe {
                decode(
                    self.id,
                    buffer.data.as_ptr(),
                    buffer.data.len(),
                    (buffer.timestamp * 1e6).round(),
                    buffer.is_keyframe,
                    info.as_mut_ptr(),
                )
            }
        {
            return Err(failure());
        }
        frames(self.id, info)
    }

    fn Flush(&mut self) -> Result<Vec<VideoFrameResource>, VideoDecodeError> {
        let mut info = [0; 3];
        if !self.ready || !unsafe { flush(self.id, info.as_mut_ptr()) } {
            return Err(failure());
        }
        frames(self.id, info)
    }

    fn Reset(&mut self) {
        self.ready = unsafe { reset(self.id) };
    }
}
