//! `media`: Chromium media/ playback and Blink platform/media's
//! WebMediaPlayerImpl at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15 as a
//! script-free side engine (AGENTS.md 1.4).
//!
//! The pieces, as in Chromium:
//!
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
//! - [`mime_util`]: canPlayType and the `<source type>` checks.
//! - [`video_renderer::VideoRenderer`]: the seam the next round fills
//!   (video decoding and the compositor's video frames).
//!
//! Results reach the document thread as [`notification::PlayerNotification`]s
//! on the ExecutionContext's [`notification::MediaNotificationQueue`]; the
//! bindings run each as a task. The engine names `webaudio` (its platform
//! audio half: output devices and decoders) and no other engine or script
//! crate.
#![allow(non_snake_case)]

pub mod audio_buffer_queue;
pub mod audio_renderer;
pub mod audio_renderer_algorithm;
pub mod data_source;
pub mod mime_util;
pub mod notification;
pub mod pipeline;
pub mod ranges;
pub mod video_renderer;
pub mod web_media_player;

pub use audio_renderer::WebAudioSourceProviderImpl;
pub use data_source::MultiBufferDataSource;
pub use notification::{MediaNotificationQueue, PipelineNotification, PlayerNotification, Wake};
pub use ranges::Ranges;
pub use web_media_player::{ClientCall, NetworkState, Preload, ReadyState, WebMediaPlayerImpl, WebMediaPlayerParams};
// The platform audio services a player is created with (the embedder's
// output devices) and the provider interface a MediaElementAudioSourceNode
// pulls.
pub use webaudio::platform::{AudioDeviceFactory, MediaElementAudioSourceProvider, NullAudioDeviceFactory};
