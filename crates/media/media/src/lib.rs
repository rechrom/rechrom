//! `media`: Chromium media/ playback and Blink platform/media's
//! WebMediaPlayerImpl at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15 as a
//! script-free side engine (AGENTS.md 1.4).
//!
//! The pieces, as in Chromium:
//!
//! - [`MediaProvider`] supplies a Page's selected decoders and creates its players.
//! - [`web_media_player::WebMediaPlayerImpl`] (document thread): one per
//!   media element load; network / ready states, paused / seeking / ended,
//!   current time, buffered and seekable ranges, and the client calls the
//!   element (HTMLMediaElement in the bindings) runs.
//! - [`data_source::MultiBufferDataSource`]: the progressively fetched
//!   resource, fed on the document thread by the element's loader (HTTP
//!   range requests through the frame's URL loader) and read on the media
//!   thread by the demuxer, which blocks until its bytes arrive
//!   (BlockingUrlProtocol).
//! - [`pipeline`] (one media thread per player): PipelineImpl with the
//!   demuxer (a Symphonia format reader probing the content, FFmpegDemuxer's
//!   role) and the audio decoder stream (the decoders `webaudio::decode`
//!   registers: MP3, AAC, Vorbis, Opus, FLAC, ALAC, PCM).
//! - [`audio_renderer::AudioRendererImpl`]: decoded buffers queued in the
//!   [`audio_renderer_algorithm::AudioRendererAlgorithm`] (WSOLA for
//!   playbackRate with preservesPitch), pulled by the output device's audio
//!   thread (the embedder's `webaudio::platform::AudioDeviceFactory`:
//!   WASAPI on Windows, the timer-driven null device headless, which renders
//!   in real time so currentTime and `ended` advance as in headless Chrome),
//!   and the AudioClock the current time reads.
//! - [`audio_renderer::WebAudioSourceProviderImpl`]: a
//!   MediaElementAudioSourceNode takes the element's audio through it; the
//!   graph then pulls the renderer and the device renders silence.
//! - [`mime_util`]: canPlayType and the `<source type>` checks, over the
//!   video codecs the decoders support.
//! - The video stream: the demuxer's video packets (converted to Annex B
//!   for H.264 / HEVC, [`video_bitstream`]) feed the decoder the
//!   [`video_decoder::VideoDecoderSelection`] picks (the embedder's
//!   platform [`video_decoder::VideoDecoderService`]: Media Foundation on
//!   Windows; then the software AV1 decoder,
//!   [`dav1d_video_decoder`]); [`video_renderer::VideoRendererImpl`] keeps
//!   the decoded NV12 frames ahead of the AudioClock and its sink picks the
//!   current one with the [`video_renderer_algorithm::VideoRendererAlgorithm`];
//!   the document thread takes it for the element's VideoFrameSubmitter
//!   (the compositor's child Surface, in the Page).
//!
//! Results reach the document thread as [`notification::PlayerNotification`]s
//! on the ExecutionContext's [`notification::MediaNotificationQueue`]; the
//! bindings run each as a task. The engine names `webaudio` (its platform
//! audio half: output devices and decoders), the `image_resource` value
//! root (the video frame value) and no other engine or script crate.
#![allow(non_snake_case)]

pub mod audio_buffer_queue;
pub mod audio_renderer;
pub mod audio_renderer_algorithm;
pub mod data_source;
pub mod dav1d_video_decoder;
pub mod mime_util;
mod mp4_timing;
pub mod notification;
pub mod pipeline;
mod provider;
pub mod ranges;
pub mod video_bitstream;
pub mod video_decoder;
pub mod video_renderer;
pub mod video_renderer_algorithm;
pub mod web_media_player;

pub use audio_renderer::WebAudioSourceProviderImpl;
pub use data_source::MultiBufferDataSource;
pub use notification::{MediaNotificationQueue, PipelineNotification, PlayerNotification, Wake};
pub use provider::{DefaultMediaProvider, MediaDecoders, MediaPlayerFactory, MediaProvider};
pub use webaudio::decode::{AudioCodec, AudioDecoderProvider};
pub use ranges::Ranges;
pub use video_decoder::{
    VideoCodec, VideoCodecSupport, VideoDecoderSelection, VideoDecoderService,
    VideoFrameResource,
};
pub use video_renderer::{VideoFramePresentationMetadata, VideoPlaybackStatistics};
pub use web_media_player::{ClientCall, NetworkState, Preload, ReadyState, WebMediaPlayer, WebMediaPlayerImpl, WebMediaPlayerParams};
// The platform audio services a player is created with (the embedder's
// output devices) and the provider interface a MediaElementAudioSourceNode
// pulls.
pub use webaudio::platform::{AudioDeviceFactory, MediaElementAudioSourceProvider, NullAudioDeviceFactory};
