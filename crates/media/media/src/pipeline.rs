//! media::PipelineImpl (media/base/pipeline_impl.cc) and its
//! RendererWrapper on the media thread, with the demuxer (FFmpegDemuxer's
//! role, over a Symphonia format reader) and the audio decoder stream.
//!
//! One thread per player runs the pipeline: it opens the demuxer on the
//! MultiBufferDataSource (blocking in reads while the bytes download, as
//! FFmpegDemuxer's blocking thread does), reports the metadata, decodes
//! packets while the AudioRendererImpl's queue has room (AttemptRead /
//! DecodedAudioReady), and runs the document thread's commands (rate,
//! volume, pitch, seek, stop) in order. Results go back to the document
//! thread as [`PipelineNotification`]s on the ExecutionContext's queue.
//!
//! Deviations: Chromium runs the pipeline on a shared media thread and the
//! demuxer's reads on a separate blocking thread; here one thread per
//! player does both (Symphonia's reader blocks its caller). Only the first
//! audio stream is opened: video streams wait for the
//! [`crate::video_renderer::VideoRenderer`] of the next round, and a
//! video-only resource plays a silent stream as its time source (Chromium
//! renders against a WallClockTimeSource when there is no audio). A seek
//! the container cannot do reopens the demuxer and decodes up to the
//! target.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

use webaudio::platform::{AudioDevice, AudioDeviceFactory, AudioDeviceParams};

use crate::audio_buffer_queue::AudioBuffer;
use crate::audio_renderer::{AudioRendererImpl, SinkCallback};
use crate::data_source::{DataSourceReader, MultiBufferDataSource};
use crate::notification::{MediaNotificationQueue, PipelineMetadata, PipelineNotification, PipelineStatus};

/// The hardware buffer the algorithm's thresholds assume before the
/// device is open (10 ms at 48 kHz, the fake output stream's buffer).
const DEFAULT_FRAMES_PER_BUFFER: usize = 480;

/// The rate and block size of a video-only resource's silent time source.
const SILENT_SAMPLE_RATE: u32 = 48000;
const SILENT_FRAMES_PER_READ: usize = 1024;

/// A document-thread call into the pipeline (PipelineImpl's methods posting
/// to the media task runner).
#[derive(Clone, Copy, Debug)]
pub enum PipelineCommand {
    /// Pipeline::SetPlaybackRate (0 pauses).
    SetPlaybackRate(f64),
    /// Pipeline::SetVolume.
    SetVolume(f32),
    /// Pipeline::SetPreservesPitch.
    SetPreservesPitch(bool),
    /// Pipeline::Seek.
    Seek(f64),
    /// Pipeline::Stop.
    Stop,
}

#[derive(Default)]
struct ControlState {
    commands: VecDeque<PipelineCommand>,
    woken: bool,
}

/// The media thread's task runner for one pipeline.
#[derive(Default)]
pub struct PipelineControl {
    state: Mutex<ControlState>,
    wake: Condvar,
}

impl PipelineControl {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn Post(&self, command: PipelineCommand) {
        if let Ok(mut state) = self.state.lock() {
            state.commands.push_back(command);
        }
        self.wake.notify_one();
    }
    /// AttemptRead posted by the renderer: the loop decodes again.
    pub fn Notify(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.woken = true;
        }
        self.wake.notify_one();
    }
    fn Take(&self) -> Vec<PipelineCommand> {
        self.state
            .lock()
            .map(|mut state| {
                state.woken = false;
                state.commands.drain(..).collect()
            })
            .unwrap_or_default()
    }
    fn Wait(&self, timeout: Duration) {
        let Ok(state) = self.state.lock() else {
            return;
        };
        if !state.commands.is_empty() || state.woken {
            return;
        }
        let _ = self.wake.wait_timeout(state, timeout);
    }
}

/// What the pipeline thread is started with.
pub struct PipelineParams {
    pub player: u64,
    pub source: Arc<MultiBufferDataSource>,
    pub renderer: Arc<AudioRendererImpl>,
    pub control: Arc<PipelineControl>,
    pub notifications: Arc<MediaNotificationQueue>,
    pub devices: Arc<dyn AudioDeviceFactory>,
}

/// Pipeline::Start: the media thread for one player.
pub fn StartPipeline(params: PipelineParams) -> Option<JoinHandle<()>> {
    let notifications = params.notifications.clone();
    let player = params.player;
    let spawned = std::thread::Builder::new()
        .name("media-pipeline".into())
        .spawn(move || PipelineThread::new(params).Run());
    match spawned {
        Ok(handle) => Some(handle),
        Err(_) => {
            notifications.Post(player, PipelineNotification::Error(PipelineStatus::DemuxerErrorCouldNotOpen));
            None
        }
    }
}

/// The opened container and the selected audio stream's decoder.
struct Demuxer {
    format: Box<dyn FormatReader>,
    /// None for a video-only resource, whose time source is a silent
    /// stream (Chromium's WallClockTimeSource when no audio renders).
    decoder: Option<Box<dyn AudioDecoder>>,
    /// The container has a video stream (not rendered yet: the
    /// VideoRenderer seam).
    has_video: bool,
    track_id: u32,
    time_base: Option<TimeBase>,
    sample_rate: u32,
    channels: usize,
    duration: f64,
    /// The media time after the last decoded frame (timestamps of streams
    /// without a time base continue from it).
    next_timestamp: f64,
    planes: Vec<Vec<f32>>,
}

enum ReadResult {
    Buffer(AudioBuffer),
    /// A packet produced no frames (or was undecodable and skipped).
    Nothing,
    EndOfStream,
    Error(PipelineStatus),
    Aborted,
}

impl Demuxer {
    /// FFmpegDemuxer::Initialize + AudioDecoderStream initialization:
    /// probe the container by content and open its first audio stream.
    fn Open(source: &Arc<MultiBufferDataSource>) -> Result<Self, PipelineStatus> {
        let reader = DataSourceReader::new(source.clone());
        let stream = MediaSourceStream::new(Box::new(reader), Default::default());
        let format = symphonia::default::get_probe()
            .probe(&Hint::new(), stream, FormatOptions::default(), MetadataOptions::default())
            .map_err(|error| match error {
                SymphoniaError::IoError(error) if error.kind() == std::io::ErrorKind::ConnectionAborted => {
                    PipelineStatus::PipelineErrorNetwork
                }
                _ => PipelineStatus::DemuxerErrorCouldNotOpen,
            })?;
        let has_video = format
            .tracks()
            .iter()
            .any(|track| matches!(track.codec_params, Some(CodecParameters::Video(_))));
        let audio = format.tracks().iter().find_map(|track| match &track.codec_params {
            Some(CodecParameters::Audio(params)) => {
                Some((track.id, params.clone(), track.time_base, track.duration, track.num_frames))
            }
            _ => None,
        });
        let Some((track_id, params, time_base, track_duration, num_frames)) = audio else {
            // A video-only resource: its video stream's duration with a
            // silent time source (the video frames wait for the
            // VideoRenderer).
            let video = format.tracks().iter().find_map(|track| match &track.codec_params {
                Some(CodecParameters::Video(_)) => Some((track.id, track.time_base, track.duration)),
                _ => None,
            });
            let Some((track_id, time_base, track_duration)) = video else {
                return Err(PipelineStatus::DemuxerErrorNoSupportedStreams);
            };
            let duration = match (time_base, track_duration) {
                (Some(time_base), Some(duration)) => time_base.calc_duration(duration).map(|time| time.as_secs_f64()),
                _ => None,
            };
            let Some(duration) = duration.filter(|duration| duration.is_finite()) else {
                return Err(PipelineStatus::DemuxerErrorNoSupportedStreams);
            };
            return Ok(Self {
                format,
                decoder: None,
                has_video,
                track_id,
                time_base,
                sample_rate: SILENT_SAMPLE_RATE,
                channels: 1,
                duration,
                next_timestamp: 0.0,
                planes: Vec::new(),
            });
        };
        let decoder = webaudio::decode::FileReaderCodecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|_| PipelineStatus::DecoderErrorNotSupported)?;
        let sample_rate = params.sample_rate.unwrap_or(0);
        let channels = params.channels.as_ref().map_or(0, |channels| channels.count());
        // FFmpegDemuxer's duration: the stream's, else unknown (infinite
        // until the end of stream reveals it).
        let duration = match (time_base, track_duration) {
            (Some(time_base), Some(duration)) => time_base.calc_duration(duration).map(|time| time.as_secs_f64()),
            _ => None,
        }
        .or_else(|| match (num_frames, sample_rate) {
            (Some(frames), rate) if rate > 0 => Some(frames as f64 / rate as f64),
            _ => None,
        })
        .unwrap_or(f64::INFINITY);
        Ok(Self {
            format,
            decoder: Some(decoder),
            has_video,
            track_id,
            time_base,
            sample_rate,
            channels,
            duration,
            next_timestamp: 0.0,
            planes: Vec::new(),
        })
    }

    /// FFmpegDemuxer::Seek on the audio stream; false when the container
    /// cannot seek.
    fn Seek(&mut self, time: f64) -> bool {
        if self.decoder.is_none() {
            self.next_timestamp = time.max(0.0).min(self.duration);
            return true;
        }
        let Some(target) = Time::try_from_secs_f64(time.max(0.0)) else {
            return false;
        };
        match self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: target,
                track_id: Some(self.track_id),
            },
        ) {
            Ok(seeked) => {
                if let Some(decoder) = &mut self.decoder {
                    decoder.reset();
                }
                self.next_timestamp = self
                    .time_base
                    .and_then(|time_base| time_base.calc_time(seeked.actual_ts))
                    .map_or(time, |time| time.as_secs_f64());
                true
            }
            Err(_) => false,
        }
    }

    /// A video-only resource's time source: silence up to the duration.
    fn ReadSilence(&mut self) -> ReadResult {
        let remaining = self.duration - self.next_timestamp;
        if !(remaining > 0.0) {
            return ReadResult::EndOfStream;
        }
        let frames = ((remaining * SILENT_SAMPLE_RATE as f64).ceil() as usize).min(SILENT_FRAMES_PER_READ);
        let timestamp = self.next_timestamp;
        self.next_timestamp += frames as f64 / SILENT_SAMPLE_RATE as f64;
        ReadResult::Buffer(AudioBuffer {
            channels: vec![vec![0.0; frames]],
            sample_rate: SILENT_SAMPLE_RATE,
            timestamp,
        })
    }

    /// One DemuxerStream::Read + AudioDecoder::Decode.
    fn Read(&mut self) -> ReadResult {
        if self.decoder.is_none() {
            return self.ReadSilence();
        }
        let packet = match self.format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => return ReadResult::EndOfStream,
            Err(SymphoniaError::IoError(error)) => {
                return match error.kind() {
                    std::io::ErrorKind::Interrupted => ReadResult::Aborted,
                    std::io::ErrorKind::ConnectionAborted => ReadResult::Error(PipelineStatus::PipelineErrorNetwork),
                    _ => ReadResult::EndOfStream,
                };
            }
            // A chained stream with a new configuration, or a malformed
            // tail: the stream ends here (AudioFileReader keeps what it
            // decoded).
            Err(_) => return ReadResult::EndOfStream,
        };
        if packet.track_id != self.track_id {
            return ReadResult::Nothing;
        }
        let timestamp = self
            .time_base
            .and_then(|time_base| time_base.calc_time(packet.pts))
            .map(|time| time.as_secs_f64());
        let Some(decoder) = self.decoder.as_mut() else {
            return ReadResult::EndOfStream;
        };
        let buffer = match decoder.decode(&packet) {
            Ok(buffer) => buffer,
            Err(SymphoniaError::DecodeError(_)) | Err(SymphoniaError::IoError(_)) => return ReadResult::Nothing,
            Err(_) => return ReadResult::Error(PipelineStatus::PipelineErrorDecode),
        };
        let frames = buffer.frames();
        if frames == 0 {
            return ReadResult::Nothing;
        }
        let rate = buffer.spec().rate();
        let channels = buffer.spec().channels().count();
        // A mid-stream format change is dropped (AudioRendererImpl's
        // AudioBufferConverter is not translated).
        if rate != self.sample_rate || channels != self.channels {
            if self.sample_rate == 0 && self.channels == 0 {
                self.sample_rate = rate;
                self.channels = channels;
            } else {
                return ReadResult::Nothing;
            }
        }
        buffer.copy_to_vecs_planar::<f32>(&mut self.planes);
        let timestamp = timestamp.unwrap_or(self.next_timestamp);
        self.next_timestamp = timestamp + frames as f64 / rate.max(1) as f64;
        let channels = self.planes.iter().take(channels).map(|plane| plane[..frames.min(plane.len())].to_vec()).collect();
        ReadResult::Buffer(AudioBuffer {
            channels,
            sample_rate: rate,
            timestamp,
        })
    }
}

struct PipelineThread {
    params: PipelineParams,
    device: Option<Box<dyn AudioDevice>>,
    output_rate: Arc<AtomicU32>,
    sink_running: bool,
    end_of_stream: bool,
    duration: f64,
}

impl PipelineThread {
    fn new(params: PipelineParams) -> Self {
        Self {
            params,
            device: None,
            output_rate: Arc::new(AtomicU32::new(48000f32.to_bits())),
            sink_running: false,
            end_of_stream: false,
            duration: f64::INFINITY,
        }
    }

    fn Post(&self, notification: PipelineNotification) {
        self.params.notifications.Post(self.params.player, notification);
    }

    /// Commands that arrive before the pipeline started (or after it
    /// failed) wait here until Stop.
    fn WaitForStop(&self) {
        loop {
            for command in self.params.control.Take() {
                if let PipelineCommand::Stop = command {
                    return;
                }
            }
            self.params.control.Wait(Duration::from_millis(250));
        }
    }

    // PipelineImpl::RendererWrapper::Start -> InitializeDemuxer ->
    // InitializeRenderer -> ReportMetadata -> StartPlayback.
    fn Run(mut self) {
        let mut demuxer = match Demuxer::Open(&self.params.source) {
            Ok(demuxer) => demuxer,
            Err(status) => {
                self.Post(PipelineNotification::Error(status));
                self.WaitForStop();
                return;
            }
        };
        self.duration = demuxer.duration;
        self.params
            .renderer
            .Initialize(demuxer.channels, demuxer.sample_rate, DEFAULT_FRAMES_PER_BUFFER);
        self.Post(PipelineNotification::Metadata(PipelineMetadata {
            has_audio: demuxer.decoder.is_some(),
            has_video: demuxer.has_video,
            duration: demuxer.duration,
            channels: demuxer.channels as u32,
            sample_rate: demuxer.sample_rate,
        }));
        self.params.renderer.StartPlayingFrom(0.0);

        loop {
            for command in self.params.control.Take() {
                match command {
                    PipelineCommand::SetPlaybackRate(rate) => {
                        let run = self.params.renderer.SetPlaybackRate(rate);
                        self.SetSinkRunning(run);
                    }
                    PipelineCommand::SetVolume(volume) => self.params.renderer.SetVolume(volume),
                    PipelineCommand::SetPreservesPitch(preserves) => self.params.renderer.SetPreservesPitch(preserves),
                    PipelineCommand::Seek(time) => {
                        demuxer = self.Seek(demuxer, time);
                    }
                    PipelineCommand::Stop => {
                        self.SetSinkRunning(false);
                        self.device = None;
                        return;
                    }
                }
            }
            if !self.end_of_stream && self.params.renderer.CanRead() {
                match demuxer.Read() {
                    ReadResult::Buffer(buffer) => self.params.renderer.EnqueueBuffer(buffer),
                    ReadResult::Nothing => {}
                    ReadResult::EndOfStream => self.EndOfStream(&demuxer),
                    ReadResult::Error(status) => {
                        self.Post(PipelineNotification::Error(status));
                        self.SetSinkRunning(false);
                        self.WaitForStop();
                        return;
                    }
                    ReadResult::Aborted => {
                        self.SetSinkRunning(false);
                        self.WaitForStop();
                        return;
                    }
                }
                continue;
            }
            self.params.control.Wait(Duration::from_millis(100));
        }
    }

    fn EndOfStream(&mut self, demuxer: &Demuxer) {
        self.end_of_stream = true;
        self.params.renderer.MarkEndOfStream();
        // The demuxer learns an unknown duration at the end of the stream
        // (Pipeline::Client::OnDurationChange).
        if !self.duration.is_finite() && demuxer.next_timestamp > 0.0 {
            self.duration = demuxer.next_timestamp;
            self.Post(PipelineNotification::DurationChanged(self.duration));
        }
    }

    // PipelineImpl::RendererWrapper::Seek: flush the renderer, seek the
    // demuxer, restart reading from the target.
    fn Seek(&mut self, mut demuxer: Demuxer, time: f64) -> Demuxer {
        self.params.renderer.Flush();
        if !demuxer.Seek(time) {
            // The container cannot seek: reopen it and let the renderer
            // drop what precedes the target.
            if let Ok(reopened) = Demuxer::Open(&self.params.source) {
                demuxer = reopened;
            }
        }
        self.end_of_stream = false;
        self.params.renderer.StartPlayingFrom(time);
        self.Post(PipelineNotification::Seeked);
        demuxer
    }

    // AudioRendererImpl::StartRendering_Locked / StopRendering_Locked: the
    // sink plays (opened on first use: Platform::CreateAudioDevice).
    fn SetSinkRunning(&mut self, run: bool) {
        if run == self.sink_running {
            return;
        }
        if run && self.device.is_none() {
            let callback = SinkCallback {
                renderer: self.params.renderer.clone(),
                output_rate: self.output_rate.clone(),
            };
            let device = self.params.devices.CreateAudioDevice(
                &AudioDeviceParams {
                    sample_rate: None,
                    latency_hint: 0.0,
                },
                Box::new(callback),
            );
            self.output_rate.store(device.Info().sample_rate.to_bits(), Ordering::Release);
            self.device = Some(device);
        }
        if let Some(device) = &mut self.device {
            if run {
                device.Start();
            } else {
                device.Stop();
            }
        }
        self.sink_running = run;
    }
}
