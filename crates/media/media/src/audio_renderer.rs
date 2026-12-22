//! media::AudioRendererImpl (media/renderers/audio_renderer_impl.cc at
//! 6c1d401f) with its AudioClock (media/renderers/audio_clock.cc) and the
//! sink side of WebAudioSourceProviderImpl (third_party/blink/renderer/
//! platform/media/web_audio_source_provider_impl.cc).
//!
//! Threads, as in Chromium: the media thread (the pipeline) enqueues
//! decoded buffers, flushes, and starts / stops rendering; the output
//! device's audio thread pulls `Render` for each hardware buffer (the
//! AudioRendererSink callback); a MediaElementAudioSourceNode's render
//! thread pulls `ProvideInput` instead once it took the element's audio
//! (WebAudioSourceProviderImpl::SetClient); the document thread reads the
//! media time (AudioRendererImpl::CurrentMediaTime through the pipeline's
//! TimeSource). They share the renderer state under one lock (lock_).
//!
//! Deviations: the decoded sample rate is converted to the output rate by
//! linear interpolation (Chromium's AudioRendererMixerInput /
//! AudioConverter use a SincResampler); more channels than the output has
//! keep the first ones (Chromium's ChannelMixer downmixes); the AudioClock
//! keeps one written buffer's [front, back) span and interpolates within
//! it by wall time instead of tracking the hardware delay of each buffer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::audio_buffer_queue::AudioBuffer;
use crate::audio_renderer_algorithm::AudioRendererAlgorithm;
use crate::notification::{BufferingState, MediaNotificationQueue, PipelineNotification};

/// The media thread's wake (AudioRendererImpl posting AttemptRead to its
/// task runner).
pub type PipelineWake = Arc<dyn Fn() + Send + Sync>;

/// The AudioClock: the media time span of the last buffer written to the
/// sink, at the wall time it was written.
#[derive(Clone, Copy, Debug)]
struct AudioClock {
    front: f64,
    back: f64,
    written_at: Option<Instant>,
    rate: f64,
}

impl AudioClock {
    fn new(start: f64) -> Self {
        Self {
            front: start,
            back: start,
            written_at: None,
            rate: 0.0,
        }
    }
    /// AudioClock::WroteAudio: `frames` output frames at `output_rate`
    /// played at `playback_rate` span that much media time.
    fn WroteAudio(&mut self, frames: usize, output_rate: f64, playback_rate: f64, now: Instant) {
        self.front = self.back;
        self.back += frames as f64 / output_rate * playback_rate;
        self.written_at = Some(now);
        self.rate = playback_rate;
    }
    /// The media time being heard now (AudioRendererImpl::CurrentMediaTime
    /// interpolated like TimeDeltaInterpolator).
    fn CurrentMediaTime(&self, now: Instant, rendering: bool) -> f64 {
        match self.written_at {
            Some(at) if rendering => {
                let elapsed = now.saturating_duration_since(at).as_secs_f64();
                (self.front + elapsed * self.rate).min(self.back)
            }
            _ => self.front,
        }
    }
    /// StopRendering: time holds where playback stopped.
    fn Freeze(&mut self, now: Instant) {
        let time = self.CurrentMediaTime(now, true);
        self.front = time;
        self.back = time;
        self.written_at = None;
    }
}

/// AudioRendererMixerInput's rate conversion from the decoded rate to the
/// output rate (linear interpolation, see the module deviations).
#[derive(Default)]
struct SinkConverter {
    /// Input frames not yet consumed (at least the one interpolated from).
    carry: Vec<Vec<f32>>,
    position: f64,
    chunk: Vec<Vec<f32>>,
}

impl SinkConverter {
    fn Reset(&mut self) {
        for channel in &mut self.carry {
            channel.clear();
        }
        self.position = 0.0;
    }
}

struct RendererState {
    algorithm: Option<AudioRendererAlgorithm>,
    input_rate: u32,
    channels: usize,
    /// AudioRendererImpl::playback_rate_ (0 while paused).
    playback_rate: f64,
    volume: f32,
    preserves_pitch: bool,
    /// state_ == kPlaying (StartPlayingFrom ran since the last Flush).
    playing_state: bool,
    /// AudioRendererImpl::rendering_ with a non-zero rate: the sink runs.
    rendering: bool,
    start_timestamp: f64,
    received_end_of_stream: bool,
    rendered_end_of_stream: bool,
    ended_timestamp: f64,
    buffering_state: BufferingState,
    clock: AudioClock,
    /// WebAudioSourceProviderImpl's client: the graph pulls ProvideInput
    /// and the device callback renders silence.
    webaudio_client: bool,
    converter: SinkConverter,
    scratch: Vec<Vec<f32>>,
}

/// One player's AudioRendererImpl.
pub struct AudioRendererImpl {
    player: u64,
    state: Mutex<RendererState>,
    notifications: Arc<MediaNotificationQueue>,
    wake_pipeline: PipelineWake,
}

impl AudioRendererImpl {
    pub fn new(player: u64, notifications: Arc<MediaNotificationQueue>, wake_pipeline: PipelineWake) -> Arc<Self> {
        Arc::new(Self {
            player,
            state: Mutex::new(RendererState {
                algorithm: None,
                input_rate: 0,
                channels: 0,
                playback_rate: 0.0,
                volume: 1.0,
                preserves_pitch: true,
                playing_state: false,
                rendering: false,
                start_timestamp: 0.0,
                received_end_of_stream: false,
                rendered_end_of_stream: false,
                ended_timestamp: f64::INFINITY,
                buffering_state: BufferingState::HaveNothing,
                clock: AudioClock::new(0.0),
                webaudio_client: false,
                converter: SinkConverter::default(),
                scratch: Vec::new(),
            }),
            notifications,
            wake_pipeline,
        })
    }

    /// AudioRendererImpl::Initialize: the decoded stream's format and the
    /// sink's buffer size.
    pub fn Initialize(&self, channels: usize, sample_rate: u32, frames_per_buffer: usize) {
        if let Ok(mut state) = self.state.lock() {
            let mut algorithm = AudioRendererAlgorithm::new(channels.max(1), sample_rate.max(1), frames_per_buffer);
            algorithm.SetPreservesPitch(state.preserves_pitch);
            state.algorithm = Some(algorithm);
            state.input_rate = sample_rate.max(1);
            state.channels = channels.max(1);
            state.converter = SinkConverter::default();
        }
    }

    /// The decoded stream's channel count (0 before Initialize).
    pub fn NumberOfChannels(&self) -> usize {
        self.state.lock().map(|state| state.channels).unwrap_or(0)
    }

    /// AudioRendererImpl::Flush: drop every queued buffer (a seek).
    pub fn Flush(&self) {
        if let Ok(mut state) = self.state.lock() {
            if let Some(algorithm) = &mut state.algorithm {
                algorithm.FlushBuffers();
            }
            state.converter.Reset();
            state.playing_state = false;
            state.received_end_of_stream = false;
            state.rendered_end_of_stream = false;
            state.ended_timestamp = f64::INFINITY;
            state.buffering_state = BufferingState::HaveNothing;
        }
    }

    /// AudioRendererImpl::StartPlayingFrom: reads resume, buffers before
    /// `time` are discarded and the clock starts at it.
    pub fn StartPlayingFrom(&self, time: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.start_timestamp = time;
            state.playing_state = true;
            state.clock = AudioClock::new(time);
        }
    }

    /// AudioRendererImpl::CanRead_Locked: the pipeline should decode more.
    pub fn CanRead(&self) -> bool {
        self.state
            .lock()
            .map(|state| {
                state.playing_state
                    && !state.received_end_of_stream
                    && state.algorithm.as_ref().is_some_and(|algorithm| !algorithm.IsQueueFull())
            })
            .unwrap_or(false)
    }

    /// AudioRendererImpl::DecodedAudioReady / HandleDecodedBuffer_Locked:
    /// queue a decoded buffer (trimming what precedes the start time) and
    /// report HAVE_ENOUGH once the queue is adequate.
    pub fn EnqueueBuffer(&self, mut buffer: AudioBuffer) {
        let mut post = None;
        if let Ok(mut state) = self.state.lock() {
            if !state.playing_state {
                return;
            }
            let duration = buffer.frames() as f64 / buffer.sample_rate.max(1) as f64;
            // IsBeforeStartTime: the whole buffer precedes the start time.
            if buffer.timestamp + duration < state.start_timestamp {
                return;
            }
            if buffer.timestamp < state.start_timestamp {
                let trim = ((state.start_timestamp - buffer.timestamp) * buffer.sample_rate as f64).round() as usize;
                buffer.TrimStart(trim);
            }
            if buffer.frames() == 0 {
                return;
            }
            if let Some(algorithm) = &mut state.algorithm {
                algorithm.EnqueueBuffer(buffer);
            }
            post = self.MaybeHaveEnough(&mut state);
        }
        if let Some(notification) = post {
            self.notifications.Post(self.player, notification);
        }
    }

    /// The decoder stream ended (an end-of-stream buffer).
    pub fn MarkEndOfStream(&self) {
        let mut post = None;
        if let Ok(mut state) = self.state.lock() {
            if !state.playing_state {
                return;
            }
            state.received_end_of_stream = true;
            if let Some(algorithm) = &mut state.algorithm {
                algorithm.MarkEndOfStream();
            }
            post = self.MaybeHaveEnough(&mut state);
        }
        if let Some(notification) = post {
            self.notifications.Post(self.player, notification);
        }
    }

    // HandleDecodedBuffer_Locked (audio_renderer_impl.cc:1180-1207).
    fn MaybeHaveEnough(&self, state: &mut RendererState) -> Option<PipelineNotification> {
        let adequate = state.received_end_of_stream
            || state.algorithm.as_ref().is_some_and(|algorithm| algorithm.IsQueueAdequateForPlayback());
        if adequate && state.buffering_state == BufferingState::HaveNothing {
            state.buffering_state = BufferingState::HaveEnough;
            return Some(PipelineNotification::BufferingStateChanged(BufferingState::HaveEnough));
        }
        None
    }

    /// AudioRendererImpl::SetPlaybackRate (audio_renderer_impl.cc:
    /// 1250-1283): a rate change from or to 0 starts or stops rendering.
    /// Returns whether the sink should run.
    pub fn SetPlaybackRate(&self, playback_rate: f64) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let was_rendering = state.rendering;
        state.playback_rate = playback_rate.max(0.0);
        state.rendering = state.playback_rate > 0.0;
        if was_rendering && !state.rendering {
            state.clock.Freeze(Instant::now());
        }
        state.rendering
    }

    /// AudioRendererImpl::SetVolume (the sink's volume).
    pub fn SetVolume(&self, volume: f32) {
        if let Ok(mut state) = self.state.lock() {
            state.volume = volume;
        }
    }

    /// AudioRendererImpl::SetPreservesPitch.
    pub fn SetPreservesPitch(&self, preserves_pitch: bool) {
        if let Ok(mut state) = self.state.lock() {
            state.preserves_pitch = preserves_pitch;
            if let Some(algorithm) = &mut state.algorithm {
                algorithm.SetPreservesPitch(preserves_pitch);
            }
        }
    }

    /// WebAudioSourceProviderImpl::SetClient on this renderer.
    pub fn SetWebAudioClient(&self, attached: bool) {
        if let Ok(mut state) = self.state.lock() {
            state.webaudio_client = attached;
        }
    }

    /// TimeSource::CurrentMediaTime.
    pub fn CurrentMediaTime(&self) -> f64 {
        self.state
            .lock()
            .map(|state| state.clock.CurrentMediaTime(Instant::now(), state.rendering))
            .unwrap_or(0.0)
    }

    /// The TimeSource's state for the video renderer (TimeSource::
    /// GetWallClockTimes): the media time now and the rate media time
    /// advances per wall second, 0 while time is stopped (paused, not yet
    /// rendering, or starved: the clock's last written span is empty).
    pub fn MediaTimeAndRate(&self) -> (f64, f64) {
        self.state
            .lock()
            .map(|state| {
                let time = state.clock.CurrentMediaTime(Instant::now(), state.rendering);
                let progressing = state.rendering
                    && state.playing_state
                    && state.clock.written_at.is_some()
                    && state.clock.back > state.clock.front;
                (time, if progressing { state.clock.rate } else { 0.0 })
            })
            .unwrap_or((0.0, 0.0))
    }

    /// AudioRendererImpl::Render (audio_renderer_impl.cc:1291-1520) for the
    /// output device: `frames` interleaved frames of `channels` channels at
    /// `output_rate`.
    pub fn Render(&self, destination: &mut [f32], channels: usize, frames: usize, output_rate: f32) {
        destination.iter_mut().for_each(|sample| *sample = 0.0);
        let mut post = Vec::new();
        let can_read;
        {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if state.webaudio_client {
                return;
            }
            let mut scratch = std::mem::take(&mut state.scratch);
            let source_channels = state.channels.max(1);
            Planar(&mut scratch, source_channels, frames);
            let written = self.RenderLocked(&mut state, &mut scratch, frames, output_rate as f64, &mut post);
            let volume = state.volume;
            for frame in 0..written {
                for out in 0..channels {
                    let sample = if source_channels == 1 {
                        scratch[0][frame]
                    } else if channels == 1 {
                        scratch.iter().map(|channel| channel[frame]).sum::<f32>() / source_channels as f32
                    } else if out < source_channels {
                        scratch[out][frame]
                    } else {
                        0.0
                    };
                    destination[frame * channels + out] = sample * volume;
                }
            }
            state.scratch = scratch;
            can_read = Self::CanReadLocked(&state);
        }
        for notification in post {
            self.notifications.Post(self.player, notification);
        }
        if can_read {
            (self.wake_pipeline)();
        }
    }

    /// WebAudioSourceProviderImpl::ProvideInput for the attached
    /// MediaElementAudioSourceNode: `frames` planar frames at
    /// `sample_rate`.
    pub fn ProvideInput(&self, destination: &mut [Vec<f32>], frames: usize, sample_rate: f32) {
        for channel in destination.iter_mut() {
            let end = frames.min(channel.len());
            channel[..end].iter_mut().for_each(|sample| *sample = 0.0);
        }
        let mut post = Vec::new();
        let can_read;
        {
            let Ok(mut state) = self.state.lock() else {
                return;
            };
            if !state.webaudio_client {
                return;
            }
            let mut scratch = std::mem::take(&mut state.scratch);
            let source_channels = state.channels.max(1);
            Planar(&mut scratch, source_channels, frames);
            let written = self.RenderLocked(&mut state, &mut scratch, frames, sample_rate as f64, &mut post);
            let volume = state.volume;
            for (channel, out) in destination.iter_mut().enumerate() {
                let Some(source) = scratch.get(channel) else {
                    continue;
                };
                let end = written.min(out.len());
                for frame in 0..end {
                    out[frame] = source[frame] * volume;
                }
            }
            state.scratch = scratch;
            can_read = Self::CanReadLocked(&state);
        }
        for notification in post {
            self.notifications.Post(self.player, notification);
        }
        if can_read {
            (self.wake_pipeline)();
        }
    }

    fn CanReadLocked(state: &RendererState) -> bool {
        state.playing_state
            && !state.received_end_of_stream
            && state.algorithm.as_ref().is_some_and(|algorithm| !algorithm.IsQueueFull())
    }

    // The body of Render under lock_: fill `planar` with up to `frames`
    // frames at `output_rate`, update the clock, and detect underflow and
    // the end of playback.
    fn RenderLocked(
        &self,
        state: &mut RendererState,
        planar: &mut [Vec<f32>],
        frames: usize,
        output_rate: f64,
        post: &mut Vec<PipelineNotification>,
    ) -> usize {
        let now = Instant::now();
        if state.algorithm.is_none() || state.playback_rate == 0.0 || !state.playing_state || !state.rendering {
            state.clock.WroteAudio(0, output_rate, state.playback_rate, now);
            return 0;
        }
        let playback_rate = state.playback_rate;
        let mut frames_written = Self::FillConverted(state, planar, frames, output_rate, playback_rate);

        // audio_renderer_impl.cc:1446-1475: the end of stream, or an
        // underflow.
        let mut frames_after_end_of_stream = 0;
        if frames_written == 0 {
            if state.received_end_of_stream {
                if state.ended_timestamp == f64::INFINITY {
                    state.ended_timestamp = state.clock.back;
                }
                frames_after_end_of_stream = frames;
            } else if state.playing_state && state.buffering_state != BufferingState::HaveNothing {
                if let Some(algorithm) = &mut state.algorithm {
                    algorithm.IncreasePlaybackThreshold();
                }
                state.buffering_state = BufferingState::HaveNothing;
                post.push(PipelineNotification::BufferingStateChanged(BufferingState::HaveNothing));
            }
        } else if frames_written < frames
            && !state.received_end_of_stream
            && state.playing_state
            && state.buffering_state != BufferingState::HaveNothing
        {
            if let Some(algorithm) = &mut state.algorithm {
                algorithm.IncreasePlaybackThreshold();
            }
            state.buffering_state = BufferingState::HaveNothing;
            post.push(PipelineNotification::BufferingStateChanged(BufferingState::HaveNothing));
        }
        state
            .clock
            .WroteAudio(frames_written + frames_after_end_of_stream, output_rate, playback_rate, now);
        // audio_renderer_impl.cc:1496-1502: OnPlaybackEnded once the clock
        // passed the last written frame.
        if state.clock.front >= state.ended_timestamp && !state.rendered_end_of_stream {
            state.rendered_end_of_stream = true;
            post.push(PipelineNotification::Ended);
        }
        if frames_written > frames {
            frames_written = frames;
        }
        frames_written
    }

    // AudioRendererAlgorithm::FillBuffer at the decoded rate, converted to
    // `output_rate`.
    fn FillConverted(
        state: &mut RendererState,
        planar: &mut [Vec<f32>],
        frames: usize,
        output_rate: f64,
        playback_rate: f64,
    ) -> usize {
        let input_rate = state.input_rate as f64;
        let channels = state.channels.max(1);
        let Some(algorithm) = state.algorithm.as_mut() else {
            return 0;
        };
        if (input_rate - output_rate).abs() < 0.5 {
            return algorithm.FillBuffer(planar, 0, frames, playback_rate);
        }
        let converter = &mut state.converter;
        if converter.carry.len() != channels {
            converter.carry = vec![Vec::new(); channels];
        }
        const CHUNK: usize = 512;
        if converter.chunk.len() != channels || converter.chunk.first().is_some_and(|c| c.len() != CHUNK) {
            converter.chunk = vec![vec![0.0; CHUNK]; channels];
        }
        let step = input_rate / output_rate;
        let mut produced = 0usize;
        while produced < frames {
            let index = converter.position.floor() as usize;
            // The two input frames this output frame interpolates between.
            while converter.carry[0].len() < index + 2 {
                let filled = algorithm.FillBuffer(&mut converter.chunk, 0, CHUNK, playback_rate);
                if filled == 0 {
                    break;
                }
                for (carry, chunk) in converter.carry.iter_mut().zip(&converter.chunk) {
                    carry.extend_from_slice(&chunk[..filled]);
                }
            }
            if converter.carry[0].len() < index + 2 {
                break;
            }
            let fraction = (converter.position - index as f64) as f32;
            for (channel, carry) in converter.carry.iter().enumerate() {
                let first = carry[index];
                let second = carry[index + 1];
                planar[channel][produced] = first + (second - first) * fraction;
            }
            produced += 1;
            converter.position += step;
            let consumed = converter.position.floor() as usize;
            if consumed > 0 {
                let consumed = consumed.min(converter.carry[0].len());
                for carry in &mut converter.carry {
                    carry.drain(..consumed);
                }
                converter.position -= consumed as f64;
            }
        }
        produced
    }
}

fn Planar(buffer: &mut Vec<Vec<f32>>, channels: usize, frames: usize) {
    if buffer.len() != channels {
        buffer.resize_with(channels, Vec::new);
    }
    for channel in buffer.iter_mut() {
        if channel.len() < frames {
            channel.resize(frames, 0.0);
        }
        channel[..frames].iter_mut().for_each(|sample| *sample = 0.0);
    }
}

/// The output device's render callback (the AudioRendererSink's
/// RenderCallback) of one renderer.
pub(crate) struct SinkCallback {
    pub renderer: Arc<AudioRendererImpl>,
    /// The opened device's rate (f32 bits), set once the device exists.
    pub output_rate: Arc<std::sync::atomic::AtomicU32>,
}

impl webaudio::platform::AudioDeviceCallback for SinkCallback {
    fn Render(&mut self, destination: &mut [f32], channels: usize, frames: usize) {
        let output_rate = f32::from_bits(self.output_rate.load(Ordering::Acquire));
        self.renderer.Render(destination, channels, frames, output_rate);
    }
}

/// WebAudioSourceProviderImpl: the element's audio for a
/// MediaElementAudioSourceNode. It outlives each load's renderer
/// (HTMLMediaElement::AudioSourceProviderImpl::Wrap rewraps the new
/// player's provider) and remembers whether a node took the audio.
#[derive(Default)]
pub struct WebAudioSourceProviderImpl {
    renderer: Mutex<Option<Arc<AudioRendererImpl>>>,
    client: AtomicBool,
}

impl WebAudioSourceProviderImpl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    /// AudioSourceProviderImpl::Wrap: the provider of a new player.
    pub fn Wrap(&self, renderer: Option<Arc<AudioRendererImpl>>) {
        if let Some(renderer) = &renderer {
            renderer.SetWebAudioClient(self.client.load(Ordering::Acquire));
        }
        if let Ok(mut current) = self.renderer.lock() {
            *current = renderer;
        }
    }
    fn Renderer(&self) -> Option<Arc<AudioRendererImpl>> {
        self.renderer.lock().ok()?.clone()
    }
}

impl webaudio::platform::MediaElementAudioSourceProvider for WebAudioSourceProviderImpl {
    fn SetClient(&self, attached: bool) {
        self.client.store(attached, Ordering::Release);
        if let Some(renderer) = self.Renderer() {
            renderer.SetWebAudioClient(attached);
        }
    }
    fn HasClient(&self) -> bool {
        self.client.load(Ordering::Acquire)
    }
    fn NumberOfChannels(&self) -> usize {
        self.Renderer().map_or(0, |renderer| renderer.NumberOfChannels())
    }
    fn ProvideInput(&self, destination: &mut [Vec<f32>], frames: usize, sample_rate: f32) {
        match self.Renderer() {
            Some(renderer) => renderer.ProvideInput(destination, frames, sample_rate),
            None => {
                for channel in destination.iter_mut() {
                    let end = frames.min(channel.len());
                    channel[..end].iter_mut().for_each(|sample| *sample = 0.0);
                }
            }
        }
    }
}
