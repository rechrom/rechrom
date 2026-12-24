//! The video decoders the pipeline's VideoDecoderStream selects from
//! (media::VideoDecoder, media/base/video_decoder.h, and the DecoderSelector
//! of media/filters/decoder_selector.cc at 6c1d401f).
//!
//! Chromium decodes video with platform decoders (D3D11VideoDecoder and the
//! MediaFoundation renderer on Windows, VideoToolbox on macOS, VA-API on
//! Linux) and in-process software decoders (FFmpegVideoDecoder,
//! VpxVideoDecoder, Dav1dVideoDecoder). Here the platform decoders are the
//! embedder's [`VideoDecoderService`] (Media Foundation in `apps/rechrom_desktop` on
//! Windows; [`NullVideoDecoderService`] elsewhere and when none is
//! installed), and the in-process software decoder is
//! [`crate::dav1d_video_decoder`] for AV1 (rav1d, the Rust dav1d). The
//! [`VideoDecoderSelection`] tries the platform service first, then the
//! software decoders, as DecoderSelector walks its decoder list.
//!
//! Every decoder outputs NV12 frames (`image_resource::VideoFrameResource`,
//! the planes behind `Arc`s) in presentation order. The pipeline assigns
//! presentation timestamps (see `pipeline::VideoDecoderStream`), so a
//! decoder only has to keep the order.

use std::sync::Arc;

pub use image_resource::VideoFrameResource;

/// media::VideoCodec (media/base/video_codecs.h), the codecs a `<video>`
/// can carry here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
}

impl VideoCodec {
    pub const ALL: [VideoCodec; 5] = [Self::H264, Self::Hevc, Self::Vp8, Self::Vp9, Self::Av1];
}

/// The codecs some decoder supports (media::IsSupportedVideoType's answer
/// for each codec, from the decoders' SupportedVideoDecoderConfigs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoCodecSupport {
    pub h264: bool,
    pub hevc: bool,
    pub vp8: bool,
    pub vp9: bool,
    pub av1: bool,
}

impl VideoCodecSupport {
    pub fn Supports(&self, codec: VideoCodec) -> bool {
        match codec {
            VideoCodec::H264 => self.h264,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::Vp8 => self.vp8,
            VideoCodec::Vp9 => self.vp9,
            VideoCodec::Av1 => self.av1,
        }
    }
    pub fn Add(&mut self, codec: VideoCodec) {
        match codec {
            VideoCodec::H264 => self.h264 = true,
            VideoCodec::Hevc => self.hevc = true,
            VideoCodec::Vp8 => self.vp8 = true,
            VideoCodec::Vp9 => self.vp9 = true,
            VideoCodec::Av1 => self.av1 = true,
        }
    }
    pub fn Union(self, other: Self) -> Self {
        Self {
            h264: self.h264 || other.h264,
            hevc: self.hevc || other.hevc,
            vp8: self.vp8 || other.vp8,
            vp9: self.vp9 || other.vp9,
            av1: self.av1 || other.av1,
        }
    }
}

/// media::VideoDecoderConfig: what the demuxer knows of the stream.
#[derive(Clone, Debug)]
pub struct VideoDecoderConfig {
    pub codec: VideoCodec,
    /// The container's coded size (the visible size until the decoder
    /// reports its own).
    pub coded_width: u32,
    pub coded_height: u32,
    /// The codec configuration record (avcC, hvcC, vpcC, av1C), as the
    /// container carries it. H.264 and HEVC buffers reach the decoder in
    /// Annex B form with their parameter sets in band (the pipeline converts
    /// them, as Chromium's MP4StreamParser does for the platform decoders),
    /// so a decoder needs this only for AV1's configOBUs.
    pub extra_data: Vec<u8>,
}

/// media::DecoderBuffer: one compressed frame.
#[derive(Clone, Copy, Debug)]
pub struct DecoderBuffer<'a> {
    pub data: &'a [u8],
    /// The packet's timestamp, in seconds (decode order for MP4, whose
    /// composition offsets the demuxer does not apply).
    pub timestamp: f64,
    pub duration: f64,
    pub is_keyframe: bool,
}

/// A decoder failure (media::DecoderStatus codes the stream distinguishes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoDecodeError {
    /// DecoderStatus::Codes::kFailed: the stream cannot continue.
    Failed(String),
}

// Kept: media::VideoDecoder (media/base/video_decoder.h), impl in rechrom_app
// (Media Foundation) and here (Dav1dVideoDecoder).
/// One configured decoder, used on the media thread that created it.
pub trait VideoDecoder: Send {
    /// VideoDecoder::Decode: the frames the buffer completed, in
    /// presentation order (zero or more).
    fn Decode(&mut self, buffer: &DecoderBuffer<'_>) -> Result<Vec<VideoFrameResource>, VideoDecodeError>;
    /// VideoDecoder::Decode(DecoderBuffer::CreateEOSBuffer()): drain the
    /// frames still held for reordering.
    fn Flush(&mut self) -> Result<Vec<VideoFrameResource>, VideoDecodeError>;
    /// VideoDecoder::Reset: drop every held frame (a seek).
    fn Reset(&mut self);
}

// Kept: embedder service (Chromium's platform video decoders behind
// media::mojom::InterfaceFactory / GpuVideoAcceleratorFactories), impl in
// rechrom_app (Media Foundation on Windows).
/// The embedder's platform video decoders.
pub trait VideoDecoderService: Send + Sync {
    /// The codecs this service decodes (for canPlayType and the decoder
    /// selection).
    fn SupportedCodecs(&self) -> VideoCodecSupport;
    /// VideoDecoder::Initialize: a decoder for `config`, created on the
    /// calling (media) thread; None when the platform cannot decode it.
    fn CreateVideoDecoder(&self, config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>>;
}

/// The service of a platform without a translated platform decoder (macOS
/// and Linux for now, and every process whose embedder installed none): it
/// decodes nothing, so only the software decoders remain.
#[derive(Default)]
pub struct NullVideoDecoderService;

impl VideoDecoderService for NullVideoDecoderService {
    fn SupportedCodecs(&self) -> VideoCodecSupport {
        VideoCodecSupport::default()
    }
    fn CreateVideoDecoder(&self, _config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>> {
        None
    }
}

/// DecoderSelector over the embedder's platform service and the in-process
/// software decoders (media/filters/decoder_selector.cc: the platform
/// decoders come first in the renderer factory's list, then Dav1d).
#[derive(Clone)]
pub struct VideoDecoderSelection {
    platform: Arc<dyn VideoDecoderService>,
}

impl VideoDecoderSelection {
    pub fn new(platform: Arc<dyn VideoDecoderService>) -> Self {
        Self { platform }
    }

    /// The codecs some decoder of the list decodes.
    pub fn SupportedCodecs(&self) -> VideoCodecSupport {
        self.platform
            .SupportedCodecs()
            .Union(crate::dav1d_video_decoder::SupportedCodecs())
    }

    /// DecoderSelector::SelectDecoder: the first decoder that initializes.
    /// Every candidate is tried in order; each one that cannot take the
    /// config is reported on one stderr line (MediaLog's decoder selection
    /// messages), and only when all fail is there no decoder.
    pub fn SelectDecoder(&self, config: &VideoDecoderConfig) -> Option<Box<dyn VideoDecoder>> {
        let codec = config.codec;
        if self.platform.SupportedCodecs().Supports(codec) {
            match self.platform.CreateVideoDecoder(config) {
                Some(decoder) => return Some(decoder),
                None => eprintln!(
                    "rechrom-media: platform video decoder failed to initialize for {codec:?} {}x{}",
                    config.coded_width, config.coded_height
                ),
            }
        }
        if crate::dav1d_video_decoder::SupportedCodecs().Supports(codec) {
            match crate::dav1d_video_decoder::Create(config) {
                Some(decoder) => return Some(decoder),
                None => eprintln!("rechrom-media: Dav1dVideoDecoder failed to initialize for {codec:?}"),
            }
        }
        eprintln!("rechrom-media: no video decoder for {codec:?}");
        None
    }
}

impl Default for VideoDecoderSelection {
    fn default() -> Self {
        Self::new(Arc::new(NullVideoDecoderService))
    }
}
