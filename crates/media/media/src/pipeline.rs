//! media::PipelineImpl (media/base/pipeline_impl.cc) and its
//! RendererWrapper on the media thread, with the demuxer (FFmpegDemuxer's
//! role, over a Symphonia format reader) and the audio and video decoder
//! streams (media/filters/decoder_stream.cc).
//!
//! One thread per player runs the pipeline: it opens the demuxer on the
//! MultiBufferDataSource (blocking in reads while the bytes download, as
//! FFmpegDemuxer's blocking thread does), reports the metadata, decodes
//! packets while a renderer's queue has room (the AudioRendererImpl's
//! AttemptRead / DecodedAudioReady, the VideoRendererImpl's
//! AttemptRead_Locked / FrameReady), and runs the document thread's
//! commands (rate, volume, pitch, seek, stop) in order. Results go back to
//! the document thread as [`PipelineNotification`]s on the
//! ExecutionContext's queue.
//!
//! The demuxer reads the container's interleaved packets once and keeps the
//! packets of the stream not being read in that stream's queue
//! (FFmpegDemuxerStream's buffer_queue_), so the audio and video decoder
//! streams read independently.
//!
//! Deviations: Chromium runs the pipeline on a shared media thread and the
//! demuxer's reads on a separate blocking thread; here one thread per
//! player does both (Symphonia's reader blocks its caller), and the video
//! decoder decodes on it too (Chromium's VideoDecoderStream runs on the
//! media thread as well; its platform decoders hand the work to the GPU
//! process). A video-only resource plays a silent stream as its time
//! source (Chromium renders against a WallClockTimeSource when there is no
//! audio). A seek the container cannot do reopens the demuxer and decodes
//! up to the target. The MP4 reader skips ctts and stss, so the
//! video stream recovers composition times from the track's sample table
//! and seeks back to a bitstream keyframe. Compressed packets stay in
//! decode order. The decoder returns pictures in presentation order, and
//! the pending timestamps account for delayed output. A video element whose video
//! stream no decoder takes fails
//! with DECODER_ERROR_NOT_SUPPORTED, and a video decode error fails the
//! pipeline with PIPELINE_ERROR_DECODE, as in Chromium.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use webaudio::decode::{AudioDecoderProvider, AudioStreamDecoder};
use symphonia::core::codecs::video::well_known::extra_data::{
    VIDEO_EXTRA_DATA_ID_AV1_DECODER_CONFIG, VIDEO_EXTRA_DATA_ID_AVC_DECODER_CONFIG,
    VIDEO_EXTRA_DATA_ID_HEVC_DECODER_CONFIG, VIDEO_EXTRA_DATA_ID_VP9_DECODER_CONFIG,
};
use symphonia::core::codecs::video::well_known::{CODEC_ID_AV1, CODEC_ID_H264, CODEC_ID_HEVC, CODEC_ID_VP8, CODEC_ID_VP9};
use symphonia::core::codecs::video::{VideoCodecParameters, CODEC_ID_NULL_VIDEO};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase};

use webaudio::platform::{AudioDevice, AudioDeviceFactory, AudioDeviceParams};

use crate::audio_buffer_queue::AudioBuffer;
use crate::audio_renderer::{AudioRendererImpl, SinkCallback};
use crate::data_source::{DataSourceReader, MultiBufferDataSource};
use crate::mp4_timing::CompositionOffsets;
use crate::notification::{MediaNotificationQueue, PipelineMetadata, PipelineNotification, PipelineStatus};
use crate::video_bitstream::{self, ParameterSets};
use crate::video_decoder::{DecoderBuffer, VideoCodec, VideoDecoder, VideoDecoderConfig, VideoDecoderSelection};
use crate::video_renderer::{VideoFrame, VideoRendererImpl};

/// The hardware buffer the algorithm's thresholds assume before the
/// device is open (10 ms at 48 kHz, the fake output stream's buffer).
const DEFAULT_FRAMES_PER_BUFFER: usize = 480;

/// The rate and block size of a video-only resource's silent time source.
const SILENT_SAMPLE_RATE: u32 = 48000;
const SILENT_FRAMES_PER_READ: usize = 1024;

/// The decoder's reorder depth the pending timestamps cover (H.264's
/// max_num_reorder_frames bound): older ones belong to frames the decoder
/// dropped.
const MAX_PENDING_TIMESTAMPS: usize = 16;

/// The most audio reads one pipeline turn makes before the video stream
/// decodes and the commands run again.
const MAX_AUDIO_READS_PER_TURN: usize = 64;

/// How far back (seconds) a video seek searches for a keyframe, in turn,
/// before it starts from the beginning.
const KEYFRAME_SEARCH: [f64; 7] = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];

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
    /// AttemptRead posted by a renderer: the loop decodes again.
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

/// The video half of a pipeline: the renderer and the decoders the video
/// decoder stream selects from (RendererFactory's video renderer and its
/// decoder list).
pub struct VideoPipelineParams {
    pub renderer: Arc<VideoRendererImpl>,
    pub decoders: VideoDecoderSelection,
}

/// What the pipeline thread is started with.
pub struct PipelineParams {
    pub player: u64,
    pub source: Arc<MultiBufferDataSource>,
    pub renderer: Arc<AudioRendererImpl>,
    pub control: Arc<PipelineControl>,
    pub notifications: Arc<MediaNotificationQueue>,
    pub devices: Arc<dyn AudioDeviceFactory>,
    pub audio: Option<Arc<dyn AudioDecoderProvider>>,
    /// None: the element renders no video (an `<audio>` element), so a
    /// video stream is not decoded.
    pub video: Option<VideoPipelineParams>,
}

impl PipelineParams {
    fn OpenDemuxer(&self) -> Result<Demuxer, PipelineStatus> {
        Demuxer::Open(
            &self.source,
            self.audio.as_deref(),
            self.video.as_ref().map(|video| &video.decoders),
        )
    }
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

/// The selected video stream and its decoder stream (VideoDecoderStream).
struct VideoStream {
    track_id: u32,
    time_base: Option<TimeBase>,
    codec: VideoCodec,
    /// H.264 / HEVC: the configuration record's NAL length size and
    /// parameter sets (frames are converted to Annex B).
    parameter_sets: Option<ParameterSets>,
    composition: Option<CompositionOffsets>,
    decoder: Box<dyn VideoDecoder>,
    /// After an open or a seek the decoder takes a keyframe first.
    awaiting_keyframe: bool,
    /// The input timestamps (microseconds) not yet given to an output frame.
    pending_timestamps: BinaryHeap<Reverse<i64>>,
    /// The time after the last packet (for packets without a time base).
    next_timestamp: f64,
    annexb: Vec<u8>,
}

impl VideoStream {
    fn Reset(&mut self) {
        self.decoder.Reset();
        self.awaiting_keyframe = true;
        self.pending_timestamps.clear();
    }

    // The presentation timestamp of the next output frame.
    fn NextOutputTimestamp(&mut self, fallback: f64) -> f64 {
        match self.pending_timestamps.pop() {
            Some(Reverse(micros)) => micros as f64 / 1_000_000.0,
            None => fallback,
        }
    }

    fn Frames(&mut self, resources: Vec<crate::video_decoder::VideoFrameResource>, fallback: f64) -> Vec<VideoFrame> {
        resources
            .into_iter()
            .map(|resource| VideoFrame {
                timestamp: self.NextOutputTimestamp(fallback),
                resource,
            })
            .collect()
    }
}

/// The opened container, the selected audio stream's decoder and the
/// selected video stream.
struct Demuxer {
    format: Box<dyn FormatReader>,
    /// None for a video-only resource, whose time source is a silent
    /// stream (Chromium's WallClockTimeSource when no audio renders).
    decoder: Option<Box<dyn AudioStreamDecoder>>,
    /// The container has a video stream.
    has_video: bool,
    /// The video stream's natural size from its config.
    natural_size: Option<(u32, u32)>,
    /// The video stream being decoded (None: no video stream, no decoder
    /// for it, or the element renders no video).
    video: Option<VideoStream>,
    track_id: u32,
    time_base: Option<TimeBase>,
    sample_rate: u32,
    channels: usize,
    duration: f64,
    /// The media time after the last decoded frame (timestamps of streams
    /// without a time base continue from it).
    next_timestamp: f64,
    planes: Vec<Vec<f32>>,
    /// The packets read for the stream that was not being read
    /// (FFmpegDemuxerStream::buffer_queue_), by track.
    queued: HashMap<u32, VecDeque<Packet>>,
    /// The container has no more packets.
    format_ended: bool,
}

enum ReadResult {
    Buffer(AudioBuffer),
    /// A packet produced no frames (or was undecodable and skipped).
    Nothing,
    EndOfStream,
    Error(PipelineStatus),
    Aborted,
}

enum VideoReadResult {
    Frames(Vec<VideoFrame>),
    /// The stream ended; the decoder's drained frames.
    EndOfStream(Vec<VideoFrame>),
    /// The decoder failed: the video stream ends.
    DecodeError,
    Error(PipelineStatus),
    Aborted,
}

enum PacketRead {
    Packet(Packet),
    EndOfStream,
    Error(PipelineStatus),
    Aborted,
}

/// The ISO-BMFF sample entry types (`stsd` entries) seen in the bytes the
/// demuxer read while opening. Symphonia's MP4 reader names only the codecs
/// whose configuration box it parses (avcC, hvcC, esds): an `av01`, `vp09`
/// or `vp08` sample entry reaches the pipeline as a video track with no
/// codec id, so the pipeline takes the codec from the entry's type, as
/// Chromium's MP4StreamParser does from the VisualSampleEntry format
/// (media/formats/mp4/box_definitions.cc).
struct SampleEntryScanner {
    inner: DataSourceReader,
    entries: Arc<Mutex<Vec<[u8; 4]>>>,
    active: Arc<AtomicBool>,
    /// The tail of the previous read (a box header split across reads).
    carry: Vec<u8>,
}

/// `stsd` + version/flags + entry_count + the first entry's size, then the
/// entry's type.
const STSD_ENTRY_TYPE_OFFSET: usize = 4 + 4 + 4 + 4;

impl SampleEntryScanner {
    fn Scan(&mut self, bytes: &[u8]) {
        let mut window = std::mem::take(&mut self.carry);
        window.extend_from_slice(bytes);
        let mut found = Vec::new();
        let mut at = 0;
        while at + STSD_ENTRY_TYPE_OFFSET + 4 <= window.len() {
            if &window[at..at + 4] == b"stsd" {
                let start = at + STSD_ENTRY_TYPE_OFFSET;
                let mut entry = [0u8; 4];
                entry.copy_from_slice(&window[start..start + 4]);
                found.push(entry);
            }
            at += 1;
        }
        let keep = window.len().min(STSD_ENTRY_TYPE_OFFSET + 3);
        self.carry = window[window.len() - keep..].to_vec();
        if !found.is_empty() {
            if let Ok(mut entries) = self.entries.lock() {
                for entry in found {
                    if !entries.contains(&entry) {
                        entries.push(entry);
                    }
                }
            }
        }
    }
}

impl std::io::Read for SampleEntryScanner {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = std::io::Read::read(&mut self.inner, buffer)?;
        if self.active.load(Ordering::Relaxed) {
            self.Scan(&buffer[..count]);
        }
        Ok(count)
    }
}

impl std::io::Seek for SampleEntryScanner {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.carry.clear();
        std::io::Seek::seek(&mut self.inner, to)
    }
}

impl symphonia::core::io::MediaSource for SampleEntryScanner {
    fn is_seekable(&self) -> bool {
        symphonia::core::io::MediaSource::is_seekable(&self.inner)
    }
    fn byte_len(&self) -> Option<u64> {
        symphonia::core::io::MediaSource::byte_len(&self.inner)
    }
}

// The codec of a video track Symphonia left without a codec id, from the
// one video sample entry type of the container.
fn CodecFromSampleEntries(entries: &[[u8; 4]]) -> Option<VideoCodec> {
    let mut codecs = entries.iter().filter_map(|entry| match entry {
        b"av01" => Some(VideoCodec::Av1),
        b"vp09" => Some(VideoCodec::Vp9),
        b"vp08" => Some(VideoCodec::Vp8),
        _ => None,
    });
    let codec = codecs.next()?;
    codecs.all(|other| other == codec).then_some(codec)
}

// The decoder config of a Symphonia video track (FFmpegDemuxerStream's
// VideoDecoderConfig from AVStreamToVideoDecoderConfig).
fn VideoConfig(
    params: &VideoCodecParameters,
    sample_entries: &[[u8; 4]],
) -> Result<(VideoDecoderConfig, Option<ParameterSets>), String> {
    let (codec, extra_data_id) = match params.codec {
        CODEC_ID_H264 => (VideoCodec::H264, Some(VIDEO_EXTRA_DATA_ID_AVC_DECODER_CONFIG)),
        CODEC_ID_HEVC => (VideoCodec::Hevc, Some(VIDEO_EXTRA_DATA_ID_HEVC_DECODER_CONFIG)),
        CODEC_ID_VP8 => (VideoCodec::Vp8, None),
        CODEC_ID_VP9 => (VideoCodec::Vp9, Some(VIDEO_EXTRA_DATA_ID_VP9_DECODER_CONFIG)),
        CODEC_ID_AV1 => (VideoCodec::Av1, Some(VIDEO_EXTRA_DATA_ID_AV1_DECODER_CONFIG)),
        CODEC_ID_NULL_VIDEO => match CodecFromSampleEntries(sample_entries) {
            Some(codec) => (codec, None),
            None => return Err("the video track names no codec".into()),
        },
        other => return Err(format!("unsupported video codec id {other}")),
    };
    let extra_data = extra_data_id
        .and_then(|id| params.extra_data.iter().find(|extra| extra.id == id))
        .map(|extra| extra.data.to_vec())
        .unwrap_or_default();
    let parameter_sets = match codec {
        VideoCodec::H264 => Some(
            video_bitstream::ParseAVCDecoderConfigurationRecord(&extra_data)
                .ok_or("invalid AVCDecoderConfigurationRecord")?,
        ),
        VideoCodec::Hevc => Some(
            video_bitstream::ParseHEVCDecoderConfigurationRecord(&extra_data)
                .ok_or("invalid HEVCDecoderConfigurationRecord")?,
        ),
        _ => None,
    };
    Ok((
        VideoDecoderConfig {
            codec,
            coded_width: params.width.map_or(0, u32::from),
            coded_height: params.height.map_or(0, u32::from),
            extra_data,
        },
        parameter_sets,
    ))
}
impl Demuxer {
    /// FFmpegDemuxer::Initialize + the decoder streams' initialization:
    /// probe the container by content, open its first audio stream and,
    /// when `video` is given, its first video stream with the first decoder
    /// of the selection that accepts it.
    fn Open(
        source: &Arc<MultiBufferDataSource>,
        audio_decoder: Option<&dyn AudioDecoderProvider>,
        video: Option<&VideoDecoderSelection>,
    ) -> Result<Self, PipelineStatus> {
        let sample_entries = Arc::new(Mutex::new(Vec::new()));
        let scanning = Arc::new(AtomicBool::new(true));
        let reader = SampleEntryScanner {
            inner: DataSourceReader::new(source.clone()),
            entries: sample_entries.clone(),
            active: scanning.clone(),
            carry: Vec::new(),
        };
        let stream = MediaSourceStream::new(Box::new(reader), Default::default());
        let format = symphonia::default::get_probe()
            .probe(&Hint::new(), stream, FormatOptions::default(), MetadataOptions::default())
            .map_err(|error| match error {
                SymphoniaError::IoError(error) if error.kind() == std::io::ErrorKind::ConnectionAborted => {
                    PipelineStatus::PipelineErrorNetwork
                }
                _ => PipelineStatus::DemuxerErrorCouldNotOpen,
            })?;
        // The moov (and its stsd boxes) has been read.
        scanning.store(false, Ordering::Relaxed);
        let sample_entries = sample_entries.lock().map(|entries| entries.clone()).unwrap_or_default();
        let video_track = format.tracks().iter().find_map(|track| match &track.codec_params {
            Some(CodecParameters::Video(params)) => Some((track.id, params.clone(), track.time_base, track.duration)),
            _ => None,
        });
        let has_video = video_track.is_some();
        let natural_size = video_track.as_ref().and_then(|(_, params, _, _)| match (params.width, params.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => Some((u32::from(width), u32::from(height))),
            _ => None,
        });
        // VideoDecoderStream initialization: the first decoder that takes the
        // config (DecoderSelector). Without one, VideoRendererImpl::
        // Initialize fails with DECODER_ERROR_NOT_SUPPORTED and so does the
        // whole pipeline (RendererImpl::OnVideoRendererInitializeDone), even
        // when the resource also has audio.
        let video_stream = match (video, &video_track) {
            (Some(selection), Some((track_id, params, time_base, _))) => match VideoConfig(params, &sample_entries) {
                Err(reason) => {
                    eprintln!("rechrom-media: video stream not decodable: {reason}");
                    None
                }
                Ok((config, parameter_sets)) => selection.SelectDecoder(&config).map(|decoder| VideoStream {
                    track_id: *track_id,
                    time_base: *time_base,
                    codec: config.codec,
                    composition: if format.format_info().format == symphonia::core::formats::well_known::FORMAT_ID_ISOMP4 {
                        CompositionOffsets::FromSource(source, *track_id)
                    } else {
                        None
                    },
                    parameter_sets,
                    decoder,
                    awaiting_keyframe: true,
                    pending_timestamps: BinaryHeap::new(),
                    next_timestamp: 0.0,
                    annexb: Vec::new(),
                }),
            },
            _ => None,
        };
        if video.is_some() && video_track.is_some() && video_stream.is_none() {
            return Err(PipelineStatus::VideoDecoderErrorNotSupported);
        }
        // An absent audio service leaves the video renderer on the existing
        // silent clock. Never create a clock-only player for an unplayable file.
        let audio = audio_decoder.and_then(|provider| {
            format.tracks().iter().find_map(|track| match &track.codec_params {
                Some(CodecParameters::Audio(params)) => {
                    Some((provider, track.id, params.clone(), track.time_base, track.duration, track.num_frames))
                }
                _ => None,
            })
        });
        let Some((provider, track_id, params, time_base, track_duration, num_frames)) = audio else {
            if video_stream.is_none() {
                return Err(PipelineStatus::DemuxerErrorNoSupportedStreams);
            }
            // A video-only resource: its video stream's duration with a
            // silent time source.
            let Some((track_id, _, time_base, track_duration)) = video_track else {
                return Err(PipelineStatus::DemuxerErrorNoSupportedStreams);
            };
            let duration = match (time_base, track_duration) {
                (Some(time_base), Some(duration)) => time_base.calc_duration(duration).map(|time| time.as_secs_f64()),
                _ => None,
            };
            // WebM stores the segment duration in the container, often
            // without a separate track duration (FFmpegDemuxer::GetDuration).
            let duration = duration.or_else(|| {
                let info = format.media_info();
                info.time_base?.calc_duration(info.duration?).map(|time| time.as_secs_f64())
            });
            let Some(duration) = duration.filter(|duration| duration.is_finite()) else {
                return Err(PipelineStatus::DemuxerErrorNoSupportedStreams);
            };
            return Ok(Self {
                format,
                decoder: None,
                has_video,
                natural_size,
                video: video_stream,
                track_id,
                time_base,
                sample_rate: SILENT_SAMPLE_RATE,
                channels: 1,
                duration,
                next_timestamp: 0.0,
                planes: Vec::new(),
                queued: HashMap::new(),
                format_ended: false,
            });
        };
        let decoder = provider.create_stream_decoder(&params).ok_or(PipelineStatus::DecoderErrorNotSupported)?;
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
            natural_size,
            video: video_stream,
            track_id,
            time_base,
            sample_rate,
            channels,
            duration,
            next_timestamp: 0.0,
            planes: Vec::new(),
            queued: HashMap::new(),
            format_ended: false,
        })
    }

    // Whether packets of `track` are read by a decoder stream.
    fn IsReadTrack(&self, track: u32) -> bool {
        (self.decoder.is_some() && track == self.track_id) || self.video.as_ref().is_some_and(|video| video.track_id == track)
    }

    /// FFmpegDemuxerStream::Read: the next packet of `track`, from its
    /// queue or the container (queuing the other read stream's packets).
    fn NextPacket(&mut self, track: u32) -> PacketRead {
        if let Some(packet) = self.queued.get_mut(&track).and_then(VecDeque::pop_front) {
            return PacketRead::Packet(packet);
        }
        loop {
            if self.format_ended {
                return PacketRead::EndOfStream;
            }
            match self.format.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id == track {
                        return PacketRead::Packet(packet);
                    }
                    if self.IsReadTrack(packet.track_id) {
                        self.queued.entry(packet.track_id).or_default().push_back(packet);
                    }
                }
                Ok(None) => {
                    self.format_ended = true;
                    return PacketRead::EndOfStream;
                }
                Err(SymphoniaError::IoError(error)) => match error.kind() {
                    std::io::ErrorKind::Interrupted => return PacketRead::Aborted,
                    std::io::ErrorKind::ConnectionAborted => return PacketRead::Error(PipelineStatus::PipelineErrorNetwork),
                    _ => {
                        self.format_ended = true;
                        return PacketRead::EndOfStream;
                    }
                },
                // A chained stream with a new configuration, or a malformed
                // tail: the streams end here (AudioFileReader keeps what it
                // decoded).
                Err(_) => {
                    self.format_ended = true;
                    return PacketRead::EndOfStream;
                }
            }
        }
    }

    // The container seek of every stream to `time` (the video track's
    // when there is one, so its keyframe search sees its own packets).
    fn SeekContainer(&mut self, time: f64) -> bool {
        let Some(target) = Time::try_from_secs_f64(time.max(0.0)) else {
            return false;
        };
        let track_id = self.video.as_ref().map_or(self.track_id, |video| video.track_id);
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: target,
                track_id: Some(track_id),
            },
        );
        if seeked.is_err() {
            return false;
        }
        self.queued.clear();
        self.format_ended = false;
        if let Some(decoder) = &mut self.decoder {
            decoder.reset();
        }
        if let Some(video) = &mut self.video {
            video.Reset();
            video.next_timestamp = time;
        }
        self.next_timestamp = time;
        true
    }

    // Whether the video stream's first packet after the current position
    // starts a keyframe (None: no packet).
    fn VideoStartsWithKeyframe(&mut self) -> Option<bool> {
        let track = self.video.as_ref()?.track_id;
        let PacketRead::Packet(packet) = self.NextPacket(track) else {
            return None;
        };
        let video = self.video.as_mut()?;
        Some(match &video.parameter_sets {
            Some(parameter_sets) => {
                let mut scratch = Vec::new();
                video_bitstream::ConvertFrameToAnnexB(video.codec, parameter_sets, &packet.data, &mut scratch)
                    .unwrap_or(false)
            }
            None => video_bitstream::IsKeyframe(video.codec, &packet.data),
        })
    }

    // If the container cannot seek, reopen it and let the renderers drop
    // what precedes the target. Keep the existing video stream selection.
    fn SeekOrReopen(&mut self, time: f64, reopen: impl FnOnce() -> Result<Self, PipelineStatus>) {
        if self.Seek(time) {
            return;
        }
        if let Ok(reopened) = reopen() {
            if reopened.video.is_some() == self.video.is_some() {
                *self = reopened;
            }
        }
    }

    /// FFmpegDemuxer::Seek; false when the container cannot seek. With a
    /// video stream the position moves back to a keyframe at or before
    /// `time` (FFmpeg's AVSEEK_FLAG_BACKWARD); the renderers drop what
    /// precedes `time`.
    fn Seek(&mut self, time: f64) -> bool {
        if self.decoder.is_none() && self.video.is_none() {
            self.next_timestamp = time.max(0.0).min(self.duration);
            return true;
        }
        if self.video.is_none() {
            let Some(target) = Time::try_from_secs_f64(time.max(0.0)) else {
                return false;
            };
            return match self.format.seek(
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
                    self.queued.clear();
                    self.format_ended = false;
                    self.next_timestamp = self
                        .time_base
                        .and_then(|time_base| time_base.calc_time(seeked.actual_ts))
                        .map_or(time, |time| time.as_secs_f64());
                    true
                }
                Err(_) => false,
            };
        }
        for back in KEYFRAME_SEARCH {
            let target = (time - back).max(0.0);
            if !self.SeekContainer(target) {
                return false;
            }
            match self.VideoStartsWithKeyframe() {
                Some(false) if target > 0.0 => continue,
                _ => return self.SeekContainer(target) && self.SetSilentStart(time),
            }
        }
        self.SeekContainer(0.0) && self.SetSilentStart(time)
    }

    // A video-only resource's silent time source starts at the seek time.
    fn SetSilentStart(&mut self, time: f64) -> bool {
        if self.decoder.is_none() {
            self.next_timestamp = time.max(0.0).min(self.duration);
        }
        true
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
        let packet = match self.NextPacket(self.track_id) {
            PacketRead::Packet(packet) => Some(packet),
            PacketRead::EndOfStream => None,
            PacketRead::Error(status) => return ReadResult::Error(status),
            PacketRead::Aborted => return ReadResult::Aborted,
        };
        let input = packet.as_ref().map(|packet| {
            let timestamp = self.time_base.and_then(|base| base.calc_time(packet.pts))
                .map_or(self.next_timestamp, |time| time.as_secs_f64());
            (packet, timestamp)
        });
        let Some(decoder) = self.decoder.as_mut() else {
            return ReadResult::EndOfStream;
        };
        let (buffer, timestamp) = match decoder.decode_packet(input) {
            Ok(Some(output)) => output,
            Ok(None) if input.is_none() => return ReadResult::EndOfStream,
            Ok(None) => return ReadResult::Nothing,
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
        self.next_timestamp = timestamp + frames as f64 / rate.max(1) as f64;
        let channels = self.planes.iter().take(channels).map(|plane| plane[..frames.min(plane.len())].to_vec()).collect();
        ReadResult::Buffer(AudioBuffer {
            channels,
            sample_rate: rate,
            timestamp,
        })
    }

    /// One video DemuxerStream::Read + VideoDecoder::Decode
    /// (VideoDecoderStream::ReadFromDemuxerStream / DecodeInternal).
    fn ReadVideo(&mut self) -> VideoReadResult {
        let Some(track) = self.video.as_ref().map(|video| video.track_id) else {
            return VideoReadResult::EndOfStream(Vec::new());
        };
        let packet = match self.NextPacket(track) {
            PacketRead::Packet(packet) => packet,
            PacketRead::EndOfStream => {
                let Some(video) = self.video.as_mut() else {
                    return VideoReadResult::EndOfStream(Vec::new());
                };
                let fallback = video.next_timestamp;
                let drained = video.decoder.Flush().unwrap_or_default();
                return VideoReadResult::EndOfStream(video.Frames(drained, fallback));
            }
            PacketRead::Error(status) => return VideoReadResult::Error(status),
            PacketRead::Aborted => return VideoReadResult::Aborted,
        };
        let Some(video) = self.video.as_mut() else {
            return VideoReadResult::EndOfStream(Vec::new());
        };
        let pts = video.composition.as_ref().map_or(packet.pts, |offsets| offsets.PresentationTime(packet.pts));
        let timestamp = video
            .time_base
            .and_then(|time_base| time_base.calc_time(pts))
            .map(|time| time.as_secs_f64())
            .unwrap_or(video.next_timestamp);
        let duration = video
            .time_base
            .and_then(|time_base| time_base.calc_duration(packet.dur))
            .map(|time| time.as_secs_f64())
            .filter(|duration| *duration > 0.0)
            .unwrap_or(1.0 / 30.0);
        video.next_timestamp = timestamp + duration;
        let mut annexb = std::mem::take(&mut video.annexb);
        let (data, keyframe): (&[u8], bool) = match &video.parameter_sets {
            Some(parameter_sets) => {
                match video_bitstream::ConvertFrameToAnnexB(video.codec, parameter_sets, &packet.data, &mut annexb) {
                    Some(keyframe) => (annexb.as_slice(), keyframe),
                    None => {
                        video.annexb = annexb;
                        return VideoReadResult::Frames(Vec::new());
                    }
                }
            }
            None => (&packet.data[..], video_bitstream::IsKeyframe(video.codec, &packet.data)),
        };
        // A decoder after a reset starts at a keyframe; the frames before
        // the next one cannot be decoded.
        if video.awaiting_keyframe && !keyframe {
            video.annexb = annexb;
            return VideoReadResult::Frames(Vec::new());
        }
        video.awaiting_keyframe = false;
        // Every input's timestamp waits for its output frame: H.264 / HEVC
        // reorder pictures, and a frame-threaded
        // decoder (Dav1dVideoDecoder) outputs a packet's frame from a later
        // Decode, as Chromium's decoders carry the buffer timestamp through
        // (dav1d's Dav1dData::m.timestamp).
        video.pending_timestamps.push(Reverse((timestamp * 1_000_000.0).round() as i64));
        let decoded = video.decoder.Decode(&DecoderBuffer {
            data,
            timestamp,
            duration,
            is_keyframe: keyframe,
        });
        video.annexb = annexb;
        match decoded {
            Ok(resources) => {
                let frames = video.Frames(resources, timestamp);
                // Timestamps of frames the decoder dropped.
                while video.pending_timestamps.len() > MAX_PENDING_TIMESTAMPS {
                    video.pending_timestamps.pop();
                }
                VideoReadResult::Frames(frames)
            }
            Err(_) => VideoReadResult::DecodeError,
        }
    }
}

struct PipelineThread {
    params: PipelineParams,
    device: Option<Box<dyn AudioDevice>>,
    output_rate: Arc<AtomicU32>,
    sink_running: bool,
    end_of_stream: bool,
    video_end_of_stream: bool,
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
            video_end_of_stream: false,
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

    fn VideoRenderer(&self) -> Option<Arc<VideoRendererImpl>> {
        self.params.video.as_ref().map(|video| video.renderer.clone())
    }

    fn StopVideo(&self) {
        if let Some(renderer) = self.VideoRenderer() {
            renderer.StopSink();
        }
    }

    // PipelineImpl::RendererWrapper::Start -> InitializeDemuxer ->
    // InitializeRenderer -> ReportMetadata -> StartPlayback.
    fn Run(mut self) {
        let mut demuxer = match self.params.OpenDemuxer() {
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
        let video_renderer = if demuxer.video.is_some() { self.VideoRenderer() } else { None };
        self.Post(PipelineNotification::Metadata(PipelineMetadata {
            has_audio: demuxer.decoder.is_some(),
            has_video: demuxer.has_video,
            duration: demuxer.duration,
            channels: demuxer.channels as u32,
            sample_rate: demuxer.sample_rate,
            natural_size: demuxer.natural_size,
            video_rendering: video_renderer.is_some(),
        }));
        self.params.renderer.StartPlayingFrom(0.0);
        if let Some(renderer) = &video_renderer {
            renderer.StartPlayingFrom(0.0);
            renderer.StartSink();
        }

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
                        self.Seek(&mut demuxer, time, video_renderer.as_ref());
                    }
                    PipelineCommand::Stop => {
                        self.SetSinkRunning(false);
                        self.StopVideo();
                        self.device = None;
                        return;
                    }
                }
            }
            let mut worked = false;
            // The audio decoder stream reads until the AudioRendererImpl's
            // queue is full before the video stream decodes its next
            // buffer: in Chromium each decoded audio buffer posts the next
            // AttemptRead at once, and a video decode does not hold the
            // media thread (its decoders work on their own threads), so a
            // slow video frame never starves the audio clock. Here one
            // thread does both, so the audio side catches up first.
            for _ in 0..MAX_AUDIO_READS_PER_TURN {
                if self.end_of_stream || !self.params.renderer.CanRead() {
                    break;
                }
                worked = true;
                match demuxer.Read() {
                    ReadResult::Buffer(buffer) => self.params.renderer.EnqueueBuffer(buffer),
                    ReadResult::Nothing => {}
                    ReadResult::EndOfStream => self.EndOfStream(&demuxer),
                    ReadResult::Error(status) => {
                        self.Fail(status);
                        return;
                    }
                    ReadResult::Aborted => {
                        self.Abort();
                        return;
                    }
                }
            }
            if let Some(renderer) = &video_renderer {
                if !self.video_end_of_stream && renderer.CanRead() {
                    worked = true;
                    match demuxer.ReadVideo() {
                        VideoReadResult::Frames(frames) => {
                            for frame in frames {
                                renderer.EnqueueFrame(frame);
                            }
                        }
                        VideoReadResult::EndOfStream(frames) => {
                            for frame in frames {
                                renderer.EnqueueFrame(frame);
                            }
                            self.video_end_of_stream = true;
                            renderer.MarkEndOfStream();
                        }
                        // VideoDecoderStream's decode error fails the
                        // pipeline (PIPELINE_ERROR_DECODE).
                        VideoReadResult::DecodeError => {
                            self.Fail(PipelineStatus::PipelineErrorDecode);
                            return;
                        }
                        VideoReadResult::Error(status) => {
                            self.Fail(status);
                            return;
                        }
                        VideoReadResult::Aborted => {
                            self.Abort();
                            return;
                        }
                    }
                }
            }
            if !worked {
                self.params.control.Wait(Duration::from_millis(100));
            }
        }
    }

    // Pipeline::Client::OnError; the thread then waits for Stop.
    fn Fail(&mut self, status: PipelineStatus) {
        self.Post(PipelineNotification::Error(status));
        self.SetSinkRunning(false);
        self.StopVideo();
        self.WaitForStop();
    }

    // The data source was aborted (the player is going away).
    fn Abort(&mut self) {
        self.SetSinkRunning(false);
        self.StopVideo();
        self.WaitForStop();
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

    // PipelineImpl::RendererWrapper::Seek: flush the renderers, seek the
    // demuxer, restart reading from the target.
    fn Seek(
        &mut self,
        demuxer: &mut Demuxer,
        time: f64,
        video_renderer: Option<&Arc<VideoRendererImpl>>,
    ) {
        self.params.renderer.Flush();
        if let Some(renderer) = video_renderer {
            renderer.Flush();
        }
        demuxer.SeekOrReopen(time, || self.params.OpenDemuxer());
        self.end_of_stream = false;
        self.video_end_of_stream = false;
        self.params.renderer.StartPlayingFrom(time);
        if let Some(renderer) = video_renderer {
            renderer.StartPlayingFrom(time);
        }
        self.Post(PipelineNotification::Seeked);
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
