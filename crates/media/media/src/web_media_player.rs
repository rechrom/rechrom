//! WebMediaPlayerImpl (third_party/blink/renderer/platform/media/
//! web_media_player_impl.cc at 6c1d401f): the document thread's player of
//! one media element. It owns the MultiBufferDataSource and the pipeline
//! (through PipelineController), keeps the network and ready states, the
//! paused / seeking / ended flags and the times WebMediaPlayer reports, and
//! turns the pipeline's notifications into the client calls
//! (WebMediaPlayerClient: NetworkStateChanged, ReadyStateChanged,
//! TimeChanged, DurationChanged) the element runs.
//!
//! The element (the bindings' HTMLMediaElement) calls the methods below on
//! the document thread and runs each [`ClientCall`] the player returns, as
//! WebMediaPlayerImpl calls its client synchronously.

use std::sync::Arc;
use std::thread::JoinHandle;

use webaudio::platform::AudioDeviceFactory;

use crate::audio_renderer::{AudioRendererImpl, WebAudioSourceProviderImpl};
use crate::data_source::MultiBufferDataSource;
use crate::notification::{BufferingState, MediaNotificationQueue, PipelineNotification, PipelineStatus};
use crate::pipeline::{PipelineCommand, PipelineControl, PipelineParams, StartPipeline, VideoPipelineParams};
use crate::ranges::Ranges;
use crate::video_decoder::{VideoDecoderSelection, VideoFrameResource};
use crate::video_renderer::{VideoFrame, VideoFramePresentationMetadata, VideoPlaybackStatistics, VideoRendererImpl};

/// WebMediaPlayer::NetworkState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkState {
    Empty,
    Idle,
    Loading,
    Loaded,
    FormatError,
    NetworkError,
    DecodeError,
}

/// WebMediaPlayer::ReadyState.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReadyState {
    HaveNothing,
    HaveMetadata,
    HaveCurrentData,
    HaveFutureData,
    HaveEnoughData,
}

/// WebMediaPlayer::Preload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preload {
    None,
    MetaData,
    Auto,
}

/// WebMediaPlayerClient calls the element runs, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientCall {
    NetworkStateChanged,
    ReadyStateChanged,
    TimeChanged,
    DurationChanged,
    /// WebMediaPlayerClient::SizeChanged (OnVideoNaturalSizeChange): the
    /// natural size changed.
    SizeChanged,
    /// WebMediaPlayerClient::OnFirstFrame: the first video frame is
    /// available (HTMLVideoElement's display mode may leave the poster).
    FirstFrame,
    /// WebMediaPlayerClient::Repaint: a new current frame waits in
    /// `TakePresentedFrame` for the element's compositor layer.
    Repaint,
}

/// WebMediaPlayerImpl's construction values (LocalFrameClient::
/// CreateWebMediaPlayer's WebMediaPlayerParams).
pub struct WebMediaPlayerParams {
    /// The player's id on the ExecutionContext's notification queue.
    pub id: u64,
    /// The embedder's audio output (Platform::CreateAudioDevice).
    pub devices: Option<Arc<dyn AudioDeviceFactory>>,
    pub notifications: Arc<MediaNotificationQueue>,
    /// The element's WebAudioSourceProviderImpl (it outlives each player).
    pub audio_source_provider: Arc<WebAudioSourceProviderImpl>,
    /// Only video elements request a video renderer.
    pub is_video: bool,
}

struct Pipeline {
    control: Arc<PipelineControl>,
    thread: Option<JoinHandle<()>>,
}

pub struct WebMediaPlayerImpl {
    id: u64,
    devices: Arc<dyn AudioDeviceFactory>,
    audio_decoder: Option<Arc<dyn crate::AudioDecoderProvider>>,
    notifications: Arc<MediaNotificationQueue>,
    audio_source_provider: Arc<WebAudioSourceProviderImpl>,
    data_source: Option<Arc<MultiBufferDataSource>>,
    renderer: Option<Arc<AudioRendererImpl>>,
    pipeline: Option<Pipeline>,
    network_state: NetworkState,
    ready_state: ReadyState,
    highest_ready_state: ReadyState,
    paused: bool,
    paused_time: f64,
    seeking: bool,
    seek_time: f64,
    ended: bool,
    playback_rate: f64,
    volume: f64,
    preserves_pitch: bool,
    duration: f64,
    has_audio: bool,
    has_video: bool,
    should_notify_time_changed: bool,
    pending_seek: bool,
    error_message: String,
    preload: Preload,
    downloading: bool,
    stopped: bool,
    video_decoders: Option<VideoDecoderSelection>,
    video_renderer: Option<Arc<VideoRendererImpl>>,
    /// PipelineMetadata::natural_size, then each new frame's size.
    natural_size: Option<(u32, u32)>,
    /// A decoder renders the video stream.
    video_rendering: bool,
    /// The video renderer painted its first frame since the last load or
    /// seek (its share of HAVE_ENOUGH).
    has_first_frame: bool,
    /// A frame has been presented since the load (HasAvailableVideoFrame).
    has_available_video_frame: bool,
    /// The audio side reported HAVE_ENOUGH before the video's first frame.
    pending_have_enough: bool,
    /// The frame the last Repaint announced, for the element.
    presented_frame: Option<Arc<VideoFrame>>,
}

/// The element-facing portion of blink::WebMediaPlayer
/// (third_party/blink/public/platform/web_media_player.h).
// Kept: blink::WebMediaPlayer, impl in media and embedder player factories.
pub trait WebMediaPlayer {
    fn Load(&mut self, url: String) -> (Arc<MultiBufferDataSource>, Vec<ClientCall>);
    fn Play(&mut self);
    fn Pause(&mut self);
    fn Seek(&mut self, seconds: f64) -> Vec<ClientCall>;
    fn SetRate(&mut self, rate: f64);
    fn SetVolume(&mut self, volume: f64);
    fn SetPreservesPitch(&mut self, preserves_pitch: bool);
    fn SetPreload(&mut self, preload: Preload);
    fn CurrentTime(&self) -> f64;
    fn Duration(&self) -> f64;
    fn MediaTimeForTimeValue(&self, time: f64) -> f64;
    fn Paused(&self) -> bool;
    fn Seeking(&self) -> bool;
    fn IsEnded(&self) -> bool;
    fn GetNetworkState(&self) -> NetworkState;
    fn GetReadyState(&self) -> ReadyState;
    fn GetErrorMessage(&self) -> &str;
    fn GetSrcAfterRedirects(&self) -> Option<String>;
    fn Buffered(&self) -> Ranges;
    fn Seekable(&self) -> Ranges;
    fn DidLoadingProgress(&self) -> bool;
    fn NotifyDownloading(&mut self) -> Vec<ClientCall>;
    fn OnPipelineNotification(&mut self, notification: PipelineNotification) -> Vec<ClientCall>;
    fn NaturalSize(&self) -> (u32, u32);
    fn TakePresentedFrame(&mut self) -> Option<VideoFrameResource>;
    fn GetVideoFramePresentationMetadata(&self) -> Option<VideoFramePresentationMetadata>;
    fn VideoPlaybackStatistics(&self) -> VideoPlaybackStatistics;
    fn Shutdown(&mut self);
}

impl WebMediaPlayerImpl {
    pub fn new(params: WebMediaPlayerParams, decoders: &crate::MediaDecoders) -> Self {
        Self {
            id: params.id,
            // The timer-driven null sink supplies the time source for
            // headless playback, including a silent video-only stream.
            devices: params
                .devices
                .unwrap_or_else(|| Arc::new(crate::NullAudioDeviceFactory)),
            audio_decoder: decoders.audio.clone(),
            notifications: params.notifications,
            audio_source_provider: params.audio_source_provider,
            video_decoders: if params.is_video { decoders.video.clone() } else { None },
            video_renderer: None,
            natural_size: None,
            video_rendering: false,
            has_first_frame: false,
            has_available_video_frame: false,
            pending_have_enough: false,
            presented_frame: None,
            data_source: None,
            renderer: None,
            pipeline: None,
            network_state: NetworkState::Empty,
            ready_state: ReadyState::HaveNothing,
            highest_ready_state: ReadyState::HaveNothing,
            paused: true,
            paused_time: 0.0,
            seeking: false,
            seek_time: 0.0,
            ended: false,
            playback_rate: 1.0,
            volume: 1.0,
            preserves_pitch: true,
            duration: f64::NAN,
            has_audio: false,
            has_video: false,
            should_notify_time_changed: false,
            pending_seek: false,
            error_message: String::new(),
            preload: Preload::Auto,
            downloading: false,
            stopped: false,
        }
    }

    fn Post(&self, command: PipelineCommand) {
        if let Some(pipeline) = &self.pipeline {
            pipeline.control.Post(command);
        }
    }
    pub fn Id(&self) -> u64 {
        self.id
    }

    pub fn GetPreload(&self) -> Preload {
        self.preload
    }

    fn PipelineMediaTime(&self) -> f64 {
        self.renderer
            .as_ref()
            .map_or(0.0, |renderer| renderer.CurrentMediaTime())
    }

    /// WebMediaPlayerImpl::GetCurrentTimeInternal.
    fn CurrentTimeInternal(&self) -> f64 {
        if self.seeking {
            self.seek_time
        } else if self.paused {
            self.paused_time
        } else {
            self.PipelineMediaTime()
        }
    }
    pub fn HasAudio(&self) -> bool {
        self.has_audio
    }
    pub fn HasVideo(&self) -> bool {
        self.has_video
    }
    pub fn GetAudioSourceProvider(&self) -> Arc<WebAudioSourceProviderImpl> {
        self.audio_source_provider.clone()
    }

    // OnBufferingStateChange(BUFFERING_HAVE_ENOUGH).
    fn HaveEnough(&mut self, calls: &mut Vec<ClientCall>) {
        let next = if self.CanPlayThrough() {
            ReadyState::HaveEnoughData
        } else {
            ReadyState::HaveFutureData
        };
        self.SetReadyState(next, calls);
        if self.should_notify_time_changed {
            self.should_notify_time_changed = false;
            calls.push(ClientCall::TimeChanged);
        }
    }

    /// WebMediaPlayerImpl::HasAvailableVideoFrame.
    pub fn HasAvailableVideoFrame(&self) -> bool {
        self.has_available_video_frame
    }

    /// WebMediaPlayerImpl::CanPlayThrough: a fully cached resource, or a
    /// download not streaming (DataSource::AssumeFullyBuffered and the
    /// download-rate estimate of MultiBufferDataSource; deviation: no rate
    /// estimate, so a running download that reached HAVE_ENOUGH plays
    /// through).
    fn CanPlayThrough(&self) -> bool {
        true
    }

    // web_media_player_impl.cc:3106-3112.
    fn SetNetworkState(&mut self, state: NetworkState, calls: &mut Vec<ClientCall>) {
        self.network_state = state;
        calls.push(ClientCall::NetworkStateChanged);
    }

    // web_media_player_impl.cc:3114-3128.
    fn SetReadyState(&mut self, state: ReadyState, calls: &mut Vec<ClientCall>) {
        if state == ReadyState::HaveEnoughData
            && self.data_source.as_ref().is_some_and(|source| source.FullyBuffered())
            && self.network_state == NetworkState::Loading
        {
            self.SetNetworkState(NetworkState::Loaded, calls);
        }
        self.ready_state = state;
        self.highest_ready_state = self.highest_ready_state.max(state);
        calls.push(ClientCall::ReadyStateChanged);
    }

    fn StopPipeline(&mut self) {
        if let Some(source) = &self.data_source {
            source.Abort();
        }
        if let Some(pipeline) = &mut self.pipeline {
            pipeline.control.Post(PipelineCommand::Stop);
            // The pipeline thread exits on its own; never join on the
            // document thread (WebMediaPlayerImpl's DeleteSoon).
            pipeline.thread.take();
        }
    }

    /// The element's data source, while loading.
    pub fn DataSource(&self) -> Option<Arc<MultiBufferDataSource>> {
        self.data_source.clone()
    }
}

impl WebMediaPlayer for WebMediaPlayerImpl {
    /// WebMediaPlayerImpl::Load -> DoLoad -> StartPipeline: the data source
    /// for `url` (which the element's loader feeds) and the pipeline. The
    /// returned client calls run synchronously (Loading, HaveNothing).
    fn Load(&mut self, url: String) -> (Arc<MultiBufferDataSource>, Vec<ClientCall>) {
        let source = MultiBufferDataSource::new(url, self.notifications.clone());
        let control = PipelineControl::new();
        let wake = {
            let control = control.clone();
            Arc::new(move || control.Notify()) as Arc<dyn Fn() + Send + Sync>
        };
        let renderer = AudioRendererImpl::new(self.id, self.notifications.clone(), wake.clone());
        renderer.SetVolume(self.volume as f32);
        renderer.SetPreservesPitch(self.preserves_pitch);
        self.audio_source_provider.Wrap(Some(renderer.clone()));
        // RendererFactory::CreateRenderer: the VideoRendererImpl over the
        // AudioRendererImpl's TimeSource, for a video element.
        let video = self.video_decoders.clone().map(|decoders| {
            let video_renderer =
                VideoRendererImpl::new(self.id, self.notifications.clone(), wake.clone(), renderer.clone());
            self.video_renderer = Some(video_renderer.clone());
            VideoPipelineParams {
                renderer: video_renderer,
                decoders,
            }
        });
        let thread = StartPipeline(PipelineParams {
            player: self.id,
            source: source.clone(),
            renderer: renderer.clone(),
            control: control.clone(),
            notifications: self.notifications.clone(),
            devices: self.devices.clone(),
            audio: self.audio_decoder.clone(),
            video,
        });
        self.data_source = Some(source.clone());
        self.renderer = Some(renderer);
        self.pipeline = Some(Pipeline { control, thread });
        self.downloading = true;
        let mut calls = Vec::new();
        self.SetNetworkState(NetworkState::Loading, &mut calls);
        self.SetReadyState(ReadyState::HaveNothing, &mut calls);
        (source, calls)
    }

    /// WebMediaPlayerImpl::Play.
    fn Play(&mut self) {
        self.paused = false;
        self.Post(PipelineCommand::SetPlaybackRate(self.playback_rate));
    }

    /// WebMediaPlayerImpl::Pause.
    fn Pause(&mut self) {
        self.paused = true;
        self.Post(PipelineCommand::SetPlaybackRate(0.0));
        if self.highest_ready_state > ReadyState::HaveMetadata {
            self.paused_time = self.PipelineMediaTime();
        }
    }

    /// WebMediaPlayerImpl::Seek -> DoSeek (web_media_player_impl.cc:
    /// 1121-1220): the ready state drops to HaveMetadata and the pipeline
    /// seeks; the element hears TimeChanged once the pipeline has enough.
    fn Seek(&mut self, seconds: f64) -> Vec<ClientCall> {
        let mut calls = Vec::new();
        let old_state = self.ready_state;
        if self.ready_state > ReadyState::HaveMetadata {
            self.SetReadyState(ReadyState::HaveMetadata, &mut calls);
        }
        // Eliding a seek to the paused position.
        let seeking_to_same_paused_time = self.paused && self.paused_time == seconds && !self.seeking;
        if seeking_to_same_paused_time && old_state == ReadyState::HaveEnoughData {
            // OnBufferingStateChange(BUFFERING_HAVE_ENOUGH) with a pending
            // time change (posted in Chromium; run at once here).
            self.SetReadyState(ReadyState::HaveEnoughData, &mut calls);
            calls.push(ClientCall::TimeChanged);
            return calls;
        }
        self.ended = false;
        self.seeking = true;
        self.pending_seek = true;
        self.seek_time = seconds;
        // The video renderer paints the first frame at the new time before
        // the pipeline has enough again.
        self.has_first_frame = false;
        self.pending_have_enough = false;
        if self.paused {
            self.paused_time = seconds;
        }
        self.Post(PipelineCommand::Seek(seconds));
        calls
    }

    /// WebMediaPlayerImpl::SetRate.
    fn SetRate(&mut self, rate: f64) {
        self.playback_rate = rate;
        if !self.paused {
            self.Post(PipelineCommand::SetPlaybackRate(rate));
        }
    }

    /// WebMediaPlayerImpl::SetVolume.
    fn SetVolume(&mut self, volume: f64) {
        self.volume = volume;
        self.Post(PipelineCommand::SetVolume(volume as f32));
        if let Some(renderer) = &self.renderer {
            renderer.SetVolume(volume as f32);
        }
    }

    /// WebMediaPlayerImpl::SetPreservesPitch.
    fn SetPreservesPitch(&mut self, preserves_pitch: bool) {
        self.preserves_pitch = preserves_pitch;
        self.Post(PipelineCommand::SetPreservesPitch(preserves_pitch));
    }

    /// WebMediaPlayerImpl::SetPreload. Deviation: the data source loads
    /// the whole resource for every preload (MultiBufferDataSource stops
    /// preloading after the metadata for `metadata`).
    fn SetPreload(&mut self, preload: Preload) {
        self.preload = preload;
    }

    /// WebMediaPlayerImpl::CurrentTime (web_media_player_impl.cc:
    /// 1452-1467): the duration once ended.
    fn CurrentTime(&self) -> f64 {
        let duration = self.Duration();
        if self.ended && duration.is_finite() {
            duration
        } else {
            self.CurrentTimeInternal()
        }
    }

    /// WebMediaPlayerImpl::Duration: NaN before the metadata.
    fn Duration(&self) -> f64 {
        if self.ready_state == ReadyState::HaveNothing {
            return f64::NAN;
        }
        self.duration
    }

    /// WebMediaPlayerImpl::MediaTimeForTimeValue.
    fn MediaTimeForTimeValue(&self, time: f64) -> f64 {
        // base::Seconds(time).InSecondsF(): microsecond precision.
        (time * 1_000_000.0).round() / 1_000_000.0
    }

    fn Paused(&self) -> bool {
        self.paused
    }
    fn Seeking(&self) -> bool {
        self.seeking
    }
    fn IsEnded(&self) -> bool {
        self.ended
    }
    fn GetNetworkState(&self) -> NetworkState {
        self.network_state
    }
    fn GetReadyState(&self) -> ReadyState {
        self.ready_state
    }
    fn GetErrorMessage(&self) -> &str {
        &self.error_message
    }
    /// WebMediaPlayerImpl::GetSrcAfterRedirects.
    fn GetSrcAfterRedirects(&self) -> Option<String> {
        self.data_source.as_ref()?.FinalUrl()
    }

    /// WebMediaPlayerImpl::Buffered (web_media_player_impl.cc:1489-1501):
    /// the cached byte ranges mapped onto the duration
    /// (BufferedDataSourceHostImpl::AddBufferedTimeRanges).
    fn Buffered(&self) -> Ranges {
        let mut ranges = Ranges::new();
        let duration = self.Duration();
        let Some(source) = &self.data_source else {
            return ranges;
        };
        if !duration.is_finite() || duration <= 0.0 {
            return ranges;
        }
        let Some(total) = source.TotalBytes().filter(|total| *total > 0) else {
            return ranges;
        };
        for (start, end) in source.BufferedByteRanges() {
            let start_time = duration * start as f64 / total as f64;
            let end_time = (duration * end as f64 / total as f64).min(duration);
            ranges.Add(start_time, end_time);
        }
        ranges
    }

    /// WebMediaPlayerImpl::Seekable (web_media_player_impl.cc:1503-1525).
    fn Seekable(&self) -> Ranges {
        if self.ready_state < ReadyState::HaveMetadata {
            return Ranges::new();
        }
        let seekable_end = self.Duration();
        let is_streaming = self.data_source.as_ref().is_some_and(|source| source.IsStreaming());
        let is_finite_stream = is_streaming && seekable_end.is_finite();
        Ranges::Single(0.0, if is_finite_stream { 0.0 } else { seekable_end })
    }

    /// WebMediaPlayerImpl::DidLoadingProgress.
    fn DidLoadingProgress(&self) -> bool {
        self.data_source
            .as_ref()
            .is_some_and(|source| source.DidLoadingProgress())
    }

    /// The loader's state changed: BufferedDataSourceHost's downloading
    /// notification (WebMediaPlayerImpl::NotifyDownloading,
    /// web_media_player_impl.cc:2936-2945).
    fn NotifyDownloading(&mut self) -> Vec<ClientCall> {
        let mut calls = Vec::new();
        let Some(source) = &self.data_source else {
            return calls;
        };
        let is_downloading = source.IsDownloading();
        if is_downloading == self.downloading {
            return calls;
        }
        self.downloading = is_downloading;
        if !is_downloading && self.network_state == NetworkState::Loading {
            self.SetNetworkState(NetworkState::Idle, &mut calls);
        } else if is_downloading && self.network_state == NetworkState::Idle {
            self.SetNetworkState(NetworkState::Loading, &mut calls);
        }
        if self.ready_state == ReadyState::HaveFutureData && !is_downloading {
            self.SetReadyState(ReadyState::HaveEnoughData, &mut calls);
        }
        calls
    }

    /// The pipeline's callbacks on the main thread (OnMetadata,
    /// OnBufferingStateChange, OnDurationChange, OnPipelineSeeked, OnEnded,
    /// OnError).
    fn OnPipelineNotification(&mut self, notification: PipelineNotification) -> Vec<ClientCall> {
        let mut calls = Vec::new();
        if self.stopped {
            return calls;
        }
        match notification {
            // web_media_player_impl.cc:2133-2240.
            PipelineNotification::Metadata(metadata) => {
                self.has_audio = metadata.has_audio;
                self.has_video = metadata.has_video;
                self.duration = metadata.duration;
                self.natural_size = metadata.natural_size;
                self.video_rendering = metadata.video_rendering;
                self.SetReadyState(ReadyState::HaveMetadata, &mut calls);
            }
            // web_media_player_impl.cc:2354-2451.
            PipelineNotification::BufferingStateChanged(state) => {
                // Ignore buffering changes while a seek is pending.
                if self.pending_seek {
                    return calls;
                }
                match state {
                    BufferingState::HaveEnough => {
                        // RendererImpl reports HAVE_ENOUGH once every renderer
                        // has enough: the video renderer's share is its first
                        // frame (renderer_impl.cc WaitingForEnoughData).
                        if self.video_rendering && !self.has_first_frame {
                            self.pending_have_enough = true;
                            return calls;
                        }
                        self.HaveEnough(&mut calls);
                    }
                    BufferingState::HaveNothing => {
                        self.pending_have_enough = false;
                        if self.highest_ready_state > ReadyState::HaveCurrentData {
                            self.SetReadyState(ReadyState::HaveCurrentData, &mut calls);
                        }
                    }
                }
            }
            // VideoFrameCompositor's new frame: WebMediaPlayerImpl::
            // OnNewFramePresented, OnVideoNaturalSizeChange
            // (web_media_player_impl.cc:2562-2600), OnFirstFrame and Repaint.
            PipelineNotification::NewVideoFrame => {
                let Some(renderer) = &self.video_renderer else {
                    return calls;
                };
                let update = renderer.TakeCurrentFrame();
                if let Some(frame) = update.frame {
                    let size = frame.NaturalSize();
                    if self.natural_size != Some(size) {
                        self.natural_size = Some(size);
                        if self.ready_state > ReadyState::HaveNothing {
                            calls.push(ClientCall::SizeChanged);
                        }
                    }
                    if !self.has_available_video_frame {
                        self.has_available_video_frame = true;
                        calls.push(ClientCall::FirstFrame);
                    }
                    self.presented_frame = Some(frame);
                    calls.push(ClientCall::Repaint);
                }
                // A notification posted before a pending seek's Seeked
                // describes the renderer before its flush.
                if update.has_first_frame && !self.has_first_frame && !self.pending_seek {
                    self.has_first_frame = true;
                    if std::mem::take(&mut self.pending_have_enough) {
                        self.HaveEnough(&mut calls);
                    }
                }
            }
            // web_media_player_impl.cc:2453-2464.
            PipelineNotification::DurationChanged(duration) => {
                self.duration = duration;
                if self.ready_state != ReadyState::HaveNothing {
                    calls.push(ClientCall::DurationChanged);
                }
            }
            // web_media_player_impl.cc:1866-1910.
            PipelineNotification::Seeked => {
                self.pending_seek = false;
                self.seeking = false;
                self.seek_time = 0.0;
                if self.paused {
                    self.paused_time = self.PipelineMediaTime();
                }
                self.should_notify_time_changed = true;
                // The renderer flushed and restarted before the pipeline
                // posted Seeked: a first frame it already painted (whose
                // coalesced notification ran during the seek) counts now.
                if self
                    .video_renderer
                    .as_ref()
                    .is_some_and(|renderer| renderer.HasFirstFrame())
                {
                    self.has_first_frame = true;
                }
            }
            // web_media_player_impl.cc:2109-2131.
            PipelineNotification::Ended => {
                if self.pending_seek {
                    return calls;
                }
                self.ended = true;
                if !self.paused {
                    calls.push(ClientCall::TimeChanged);
                }
            }
            // web_media_player_impl.cc:2040-2107.
            PipelineNotification::Error(status) => {
                // A data source that failed to start (DataSourceInitialized
                // (false)) reports a format error without a MediaLog message.
                self.error_message =
                    if status == PipelineStatus::PipelineErrorNetwork && self.ready_state == ReadyState::HaveNothing {
                        String::new()
                    } else {
                        ErrorMessage(status).into()
                    };
                let state = if self.ready_state == ReadyState::HaveNothing {
                    NetworkState::FormatError
                } else {
                    PipelineErrorToNetworkState(status)
                };
                self.SetNetworkState(state, &mut calls);
                self.StopPipeline();
            }
        }
        calls
    }

    /// WebMediaPlayerImpl::NaturalSize: the video's size (0x0 before the
    /// metadata or without video).
    fn NaturalSize(&self) -> (u32, u32) {
        self.natural_size.unwrap_or((0, 0))
    }

    /// The frame the last Repaint announced (VideoFrameCompositor::
    /// GetCurrentFrame), taken once for the element's video layer.
    fn TakePresentedFrame(&mut self) -> Option<VideoFrameResource> {
        self.presented_frame.take().map(|frame| frame.resource.clone())
    }

    /// WebMediaPlayerImpl::GetVideoFramePresentationMetadata
    /// (web_media_player_impl.cc): the last presented frame's facts for
    /// requestVideoFrameCallback; None without a presented frame.
    fn GetVideoFramePresentationMetadata(&self) -> Option<VideoFramePresentationMetadata> {
        self.video_renderer.as_ref()?.PresentationMetadata()
    }

    /// WebMediaPlayerImpl::GetPipelineStatistics' video counts
    /// (HTMLVideoElement::getVideoPlaybackQuality).
    fn VideoPlaybackStatistics(&self) -> VideoPlaybackStatistics {
        self.video_renderer
            .as_ref()
            .map(|renderer| renderer.Statistics())
            .unwrap_or_default()
    }

    /// WebMediaPlayerImpl::~WebMediaPlayerImpl via HTMLMediaElement::
    /// ClearMediaPlayer: stop the pipeline and the loads.
    fn Shutdown(&mut self) {
        self.stopped = true;
        self.StopPipeline();
        self.audio_source_provider.Wrap(None);
        if let Some(renderer) = self.video_renderer.take() {
            renderer.StopSink();
        }
        self.presented_frame = None;
        self.renderer = None;
        self.pipeline = None;
    }
}

impl Drop for WebMediaPlayerImpl {
    fn drop(&mut self) {
        if !self.stopped {
            self.Shutdown();
        }
    }
}

// media::PipelineErrorToNetworkState (web_media_player_util.cc).
fn PipelineErrorToNetworkState(status: PipelineStatus) -> NetworkState {
    match status {
        PipelineStatus::PipelineErrorNetwork => NetworkState::NetworkError,
        PipelineStatus::PipelineErrorDecode => NetworkState::DecodeError,
        PipelineStatus::DemuxerErrorCouldNotOpen
        | PipelineStatus::DemuxerErrorNoSupportedStreams
        | PipelineStatus::DecoderErrorNotSupported
        | PipelineStatus::VideoDecoderErrorNotSupported => NetworkState::FormatError,
    }
}

// The MediaLog error message WebMediaPlayerImpl::GetErrorMessage reports
// (media::PipelineStatusToString's names).
fn ErrorMessage(status: PipelineStatus) -> &'static str {
    match status {
        PipelineStatus::DemuxerErrorCouldNotOpen => "DEMUXER_ERROR_COULD_NOT_OPEN: FFmpegDemuxer: open context failed",
        PipelineStatus::DemuxerErrorNoSupportedStreams => {
            "DEMUXER_ERROR_NO_SUPPORTED_STREAMS: FFmpegDemuxer: no supported streams"
        }
        PipelineStatus::DecoderErrorNotSupported => "DECODER_ERROR_NOT_SUPPORTED: audio decoder initialization failed",
        PipelineStatus::VideoDecoderErrorNotSupported => {
            "DECODER_ERROR_NOT_SUPPORTED: video decoder initialization failed"
        }
        PipelineStatus::PipelineErrorNetwork => "PIPELINE_ERROR_NETWORK: network error",
        PipelineStatus::PipelineErrorDecode => "PIPELINE_ERROR_DECODE: audio decode error",
    }
}
