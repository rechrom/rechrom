//! media::VideoRendererImpl (media/renderers/video_renderer_impl.cc at
//! 6c1d401f) with its sink, media::NullVideoSink (media/base/
//! null_video_sink.cc).
//!
//! Threads, as in Chromium: the media thread (the pipeline's
//! VideoDecoderStream) enqueues decoded frames, flushes and starts playing
//! from a time; the sink's thread calls Render for each display interval
//! and the VideoRendererAlgorithm picks the frame against the TimeSource
//! (the AudioRendererImpl's AudioClock; a video-only resource plays a
//! silent audio stream as its clock, Chromium's WallClockTimeSource role);
//! the document thread takes the new current frame
//! (`TakeCurrentFrame`) when the posted [`PipelineNotification::NewVideoFrame`]
//! runs, and hands it to the compositor (WebMediaPlayerImpl -> the
//! element's VideoFrameSubmitter).
//!
//! Before time starts, the first frame at the start time is made current
//! as soon as it decodes (VideoRendererImpl::PaintFirstFrame), so a paused
//! or preloaded video shows its frame.
//!
//! Deviations: Chromium's sink is the VideoFrameCompositor, driven by the
//! compositor's BeginFrames (VideoFrameSubmitter's
//! BeginFrameObserver); here the NullVideoSink's own timer at 60 Hz drives
//! Render, and the selected frame reaches the compositor through the
//! document thread, whose child CompositorFrame rides with the next main
//! frame. The render interval is shifted by `PRESENTATION_DELAY` to cover
//! that path's latency, as Chromium's deadlines name the future vsync.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::audio_renderer::{AudioRendererImpl, PipelineWake};
use crate::notification::{MediaNotificationQueue, PipelineNotification};
use crate::video_decoder::VideoFrameResource;
use crate::video_renderer_algorithm::VideoRendererAlgorithm;

/// media::limits::kMaxVideoFrames: decoded frames held ahead of the clock.
const MAX_VIDEO_FRAMES: usize = 4;
/// NullVideoSink's interval: one 60 Hz display refresh.
const SINK_INTERVAL: Duration = Duration::from_micros(16_667);
/// The time from the sink's Render to the frame reaching the display (the
/// document task, the main frame that carries the child frame, the
/// compositor and display frames).
const PRESENTATION_DELAY: Duration = Duration::from_micros(33_333);

/// One decoded video frame (media::VideoFrame): its presentation time and
/// its NV12 planes.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    /// The frame's media time, in seconds.
    pub timestamp: f64,
    pub resource: VideoFrameResource,
}

impl VideoFrame {
    pub fn NaturalSize(&self) -> (u32, u32) {
        (self.resource.width, self.resource.height)
    }
}

/// PipelineStatistics' video counts (media/base/pipeline_status.h), read by
/// HTMLVideoElement::getVideoPlaybackQuality.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VideoPlaybackStatistics {
    /// video_frames_decoded.
    pub frames_decoded: u64,
    /// video_frames_dropped.
    pub frames_dropped: u64,
    /// The frames that became the sink's current frame.
    pub frames_presented: u64,
}

/// WebMediaPlayer::VideoFramePresentationMetadata (third_party/blink/public/
/// platform/web_media_player.h), the last presented frame's facts
/// requestVideoFrameCallback reports.
#[derive(Clone, Copy, Debug)]
pub struct VideoFramePresentationMetadata {
    /// The frames presented since the load.
    pub presented_frames: u64,
    /// When the frame was handed to the compositor.
    pub presentation_time: Instant,
    /// When the frame is expected on the display.
    pub expected_display_time: Instant,
    pub width: u32,
    pub height: u32,
    /// The frame's media timestamp, in seconds.
    pub media_time: f64,
    /// The sink's render interval, in seconds.
    pub rendering_interval: f64,
    /// The stream's average frame duration, in seconds.
    pub average_frame_duration: f64,
}

/// What the document thread takes when a NewVideoFrame notification runs.
#[derive(Clone, Debug, Default)]
pub struct VideoFrameUpdate {
    /// The new current frame, if it changed since the last take.
    pub frame: Option<Arc<VideoFrame>>,
    /// The renderer painted its first frame since the last
    /// StartPlayingFrom (or reached the end of its stream without one):
    /// its share of the pipeline's HAVE_ENOUGH (RendererImpl waits for
    /// both renderers).
    pub has_first_frame: bool,
}

struct VideoState {
    algorithm: VideoRendererAlgorithm,
    /// state_ == kPlaying: StartPlayingFrom ran since the last Flush.
    playing_state: bool,
    start_timestamp: f64,
    received_end_of_stream: bool,
    /// PaintFirstFrame ran since the last StartPlayingFrom.
    first_frame_painted: bool,
    current: Option<Arc<VideoFrame>>,
    /// When the current frame became current and when it is expected on
    /// the display (VideoFrameCompositor's last_presentation_time_ and
    /// last_expected_display_time_).
    presentation_time: Option<Instant>,
    expected_display_time: Option<Instant>,
    current_serial: u64,
    taken_serial: u64,
    /// A NewVideoFrame notification is posted and not yet taken.
    notification_pending: bool,
    statistics: VideoPlaybackStatistics,
}

/// One player's VideoRendererImpl.
pub struct VideoRendererImpl {
    player: u64,
    state: Mutex<VideoState>,
    notifications: Arc<MediaNotificationQueue>,
    wake_pipeline: PipelineWake,
    time_source: Arc<AudioRendererImpl>,
    sink_stopped: AtomicBool,
}

impl VideoRendererImpl {
    pub fn new(
        player: u64,
        notifications: Arc<MediaNotificationQueue>,
        wake_pipeline: PipelineWake,
        time_source: Arc<AudioRendererImpl>,
    ) -> Arc<Self> {
        Arc::new(Self {
            player,
            state: Mutex::new(VideoState {
                algorithm: VideoRendererAlgorithm::new(),
                playing_state: false,
                start_timestamp: 0.0,
                received_end_of_stream: false,
                first_frame_painted: false,
                current: None,
                presentation_time: None,
                expected_display_time: None,
                current_serial: 0,
                taken_serial: 0,
                notification_pending: false,
                statistics: VideoPlaybackStatistics::default(),
            }),
            notifications,
            wake_pipeline,
            time_source,
            sink_stopped: AtomicBool::new(false),
        })
    }

    /// VideoRendererImpl::StartSink: the NullVideoSink's thread, which
    /// renders every interval until the renderer is gone or StopSink.
    pub fn StartSink(self: &Arc<Self>) {
        let renderer: Weak<Self> = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("media-video-sink".into()).spawn(move || {
            // NullVideoSink::CallRender: ticks at fixed intervals from the
            // start, skipping the ones a late wake missed.
            let start = std::time::Instant::now();
            loop {
                {
                    let Some(renderer) = renderer.upgrade() else {
                        return;
                    };
                    if renderer.sink_stopped.load(Ordering::Acquire) {
                        return;
                    }
                    renderer.Render();
                }
                let now = std::time::Instant::now();
                let elapsed = now.saturating_duration_since(start);
                let tick = (elapsed.as_secs_f64() / SINK_INTERVAL.as_secs_f64()) as u32 + 1;
                let next = start + SINK_INTERVAL * tick;
                std::thread::sleep(next.saturating_duration_since(now));
            }
        });
    }

    /// VideoRendererImpl::StopSink (the pipeline stopped).
    pub fn StopSink(&self) {
        self.sink_stopped.store(true, Ordering::Release);
    }

    /// VideoRendererImpl::Flush: the queued frames go (a seek); the current
    /// frame stays on screen until the first frame after the seek.
    pub fn Flush(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.algorithm.Reset();
            state.playing_state = false;
            state.received_end_of_stream = false;
            state.first_frame_painted = false;
        }
    }

    /// VideoRendererImpl::StartPlayingFrom.
    pub fn StartPlayingFrom(&self, time: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.start_timestamp = time;
            state.playing_state = true;
        }
    }

    fn CanReadLocked(state: &VideoState) -> bool {
        state.playing_state && !state.received_end_of_stream && state.algorithm.FramesQueued() < MAX_VIDEO_FRAMES
    }

    /// VideoRendererImpl::HaveReachedBufferingCap's complement: the decoder
    /// stream should decode another frame.
    pub fn CanRead(&self) -> bool {
        self.state.lock().map(|state| Self::CanReadLocked(&state)).unwrap_or(false)
    }

    /// VideoRendererImpl::FrameReady: queue a decoded frame; the first one
    /// at the start time becomes current (PaintFirstFrame).
    pub fn EnqueueFrame(&self, frame: VideoFrame) {
        let mut post = false;
        if let Ok(mut state) = self.state.lock() {
            if !state.playing_state {
                return;
            }
            state.statistics.frames_decoded += 1;
            let timestamp = frame.timestamp;
            state.algorithm.EnqueueFrame(Arc::new(frame));
            let dropped = state.algorithm.TakeFramesDroppedDuringEnqueue() as u64;
            state.statistics.frames_dropped += dropped;
            if !state.first_frame_painted {
                let start = state.start_timestamp;
                state.algorithm.DropFramesBefore(start);
                // The first frame is known once a frame at or after the start
                // time decoded (the last one before it is then the frame at the
                // start time), or the queue is full.
                if timestamp >= start || state.algorithm.FramesQueued() >= MAX_VIDEO_FRAMES {
                    post = Self::PaintFirstFrameLocked(&mut state);
                }
            }
        }
        if post {
            self.notifications.Post(self.player, PipelineNotification::NewVideoFrame);
        }
    }

    // VideoRendererImpl::PaintFirstFrame: the frame at the start time
    // becomes current. Returns whether a notification should be posted.
    fn PaintFirstFrameLocked(state: &mut VideoState) -> bool {
        state.first_frame_painted = true;
        if let Some(frame) = state.algorithm.FirstFrameFor(state.start_timestamp) {
            let now = Instant::now();
            Self::SetCurrentLocked(state, frame, now, now);
        }
        Self::PostLocked(state)
    }

    // A new current frame (VideoFrameCompositor::ProcessNewFrame and its
    // presentation counter).
    fn SetCurrentLocked(state: &mut VideoState, frame: Arc<VideoFrame>, presented: Instant, expected: Instant) {
        state.current = Some(frame);
        state.current_serial += 1;
        state.statistics.frames_presented += 1;
        state.presentation_time = Some(presented);
        state.expected_display_time = Some(expected);
    }

    fn PostLocked(state: &mut VideoState) -> bool {
        if state.notification_pending {
            return false;
        }
        state.notification_pending = true;
        true
    }

    /// The decoder stream ended (or failed: the video stream stops while
    /// the audio plays on). Without a first frame the renderer still
    /// reports its share of HAVE_ENOUGH.
    pub fn MarkEndOfStream(&self) {
        let mut post = false;
        if let Ok(mut state) = self.state.lock() {
            if !state.playing_state {
                return;
            }
            state.received_end_of_stream = true;
            if !state.first_frame_painted {
                post = Self::PaintFirstFrameLocked(&mut state);
            }
        }
        if post {
            self.notifications.Post(self.player, PipelineNotification::NewVideoFrame);
        }
    }

    /// VideoRendererImpl::Render for the sink's interval starting now: the
    /// algorithm's frame for the media-time interval the TimeSource maps
    /// it to; a changed frame is posted to the document thread.
    fn Render(&self) {
        let (media_time, rate) = self.time_source.MediaTimeAndRate();
        let mut post = false;
        let can_read;
        {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            // Time stopped (paused, buffering) or the first frame is not
            // painted yet: the current frame stays (OnTimeStopped).
            if !state.playing_state || !state.first_frame_painted || rate <= 0.0 {
                return;
            }
            let deadline_min = media_time + PRESENTATION_DELAY.as_secs_f64() * rate;
            let deadline_max = deadline_min + SINK_INTERVAL.as_secs_f64() * rate;
            let (frame, dropped) = state.algorithm.Render(deadline_min, deadline_max);
            state.statistics.frames_dropped += dropped as u64;
            if let Some(frame) = frame {
                let changed = state.current.as_ref().is_none_or(|current| !Arc::ptr_eq(current, &frame));
                if changed {
                    let now = Instant::now();
                    Self::SetCurrentLocked(&mut state, frame, now, now + PRESENTATION_DELAY);
                    post = Self::PostLocked(&mut state);
                }
            }
            can_read = Self::CanReadLocked(&state);
        }
        if post {
            self.notifications.Post(self.player, PipelineNotification::NewVideoFrame);
        }
        if can_read {
            (self.wake_pipeline)();
        }
    }

    /// The document thread's take of the current frame (VideoFrameCompositor::
    /// GetCurrentFrame for WebMediaPlayerImpl's Repaint), once per change.
    pub fn TakeCurrentFrame(&self) -> VideoFrameUpdate {
        let Ok(mut state) = self.state.lock() else {
            return VideoFrameUpdate::default();
        };
        state.notification_pending = false;
        let frame = if state.current_serial != state.taken_serial {
            state.taken_serial = state.current_serial;
            state.current.clone()
        } else {
            None
        };
        VideoFrameUpdate {
            frame,
            has_first_frame: state.first_frame_painted,
        }
    }

    /// The first frame since the last StartPlayingFrom is painted (or the
    /// stream ended without one).
    pub fn HasFirstFrame(&self) -> bool {
        self.state.lock().map(|state| state.first_frame_painted).unwrap_or(false)
    }

    /// VideoFrameCompositor::GetLastPresentedFrameMetadata: the current
    /// frame's presentation facts (None before a first frame).
    pub fn PresentationMetadata(&self) -> Option<VideoFramePresentationMetadata> {
        let state = self.state.lock().ok()?;
        let frame = state.current.as_ref()?;
        let presentation_time = state.presentation_time?;
        Some(VideoFramePresentationMetadata {
            presented_frames: state.statistics.frames_presented,
            presentation_time,
            expected_display_time: state.expected_display_time.unwrap_or(presentation_time),
            width: frame.resource.width,
            height: frame.resource.height,
            media_time: frame.timestamp,
            rendering_interval: SINK_INTERVAL.as_secs_f64(),
            average_frame_duration: state.algorithm.AverageFrameDuration(),
        })
    }

    /// The video counts of PipelineStatistics.
    pub fn Statistics(&self) -> VideoPlaybackStatistics {
        self.state.lock().map(|state| state.statistics).unwrap_or_default()
    }
}

impl Drop for VideoRendererImpl {
    fn drop(&mut self) {
        self.StopSink();
    }
}
