//! BaseAudioContext::decodeAudioData's decoder (AsyncAudioDecoder on its
//! own thread over platform/audio's AudioBus::CreateBusFromInMemoryAudioFile):
//! the decoded file resampled to the context's sample rate.
//!
//! Chromium decodes through content's DecodeAudioFileData over
//! media::AudioFileReader: FFmpeg probes the container by content, the
//! first audio stream is decoded (by FFmpeg, or by SymphoniaAudioDecoder /
//! OpusAudioDecoder where enabled) to planar float in FFmpeg's channel
//! order, and the packets are appended channel by channel. Here Symphonia
//! is the demuxer and decoder (as Chromium's own ENABLE_SYMPHONIA path),
//! with Opus decoded by [`opus`]. Containers: WAV, MP3 (MPEG audio), ADTS
//! AAC, MP4 / M4A, Ogg, WebM / Matroska, FLAC; codecs: PCM (integer, float,
//! A-law, mu-law), MP3, AAC-LC, Vorbis, Opus, FLAC and ALAC. Symphonia's
//! canonical plane order (FL, FR, FC, LFE, BL, BR, FLC, FRC, BC, SL, SR,
//! ...) is FFmpeg's, so channels land in the AudioBuffer in Chromium's
//! order.
//!
//! Not translated: AudioFileReader::MaybeTrimAacFinalBuffer (Symphonia's
//! gapless trimming takes the AAC priming and padding from the MP4 edit
//! list and iTunSMPB instead). Codecs FFmpeg has and Symphonia lacks
//! (AC-3, E-AC-3, AMR, GSM) reject with EncodingError.

mod opus;

use std::io::Cursor;
use std::sync::{Arc, OnceLock};

use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;

use crate::nodes::AudioBufferData;
use crate::renderer::{Notification, NotificationQueue};

/// Blink's AsyncAudioDecoder rejection message (EncodingError).
const DECODE_ERROR_MESSAGE: &str = "Unable to decode audio data";

// Source: media/base/limits.h:41-43
const MAX_SAMPLE_RATE: u32 = 768_000;
const MIN_SAMPLE_RATE: u32 = 3_000;
const MAX_CHANNELS: usize = 32;

/// Codec families from media::AudioType, before the demuxer has a
/// concrete stream configuration. xHE-AAC requires separate support.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    Pcm,
    Mp3,
    Aac,
    XheAac,
    Vorbis,
    Opus,
    Flac,
    Ac3,
    Eac3,
    Ac4,
    Dts,
    Dtse,
    DtsXp2,
}

/// Shared decoder factory for AudioDecoderStream and AudioFileReader.
/// The demuxer hands the configured decoder packets on its media thread.
// Kept: media::DecoderFactory / AudioFileReader, impl in webaudio and embedders.
pub trait AudioDecoderProvider: Send + Sync {
    /// MediaClient::IsDecoderSupportedAudioType. Does not create a decoder.
    fn supports_codec(&self, codec: AudioCodec) -> bool;
    fn create_decoder(&self, params: &AudioCodecParameters) -> Option<Box<dyn AudioDecoder>>;
    fn create_stream_decoder(&self, params: &AudioCodecParameters) -> Option<Box<dyn AudioStreamDecoder>> {
        Some(Box::new(self.create_decoder(params)?))
    }
    fn decode_file(&self, bytes: &[u8], sample_rate: f32) -> Result<AudioBufferData, String>;
}

/// media/base/audio_decoder.h: AudioDecoder::Decode can return output for
/// an earlier input. Preserve its timestamp and drain delayed output at EOS.
/// A synchronous Symphonia decoder completes the current packet immediately.
pub trait AudioStreamDecoder: Send {
    fn reset(&mut self);
    /// None input drains one more buffer. None output while draining means EOS.
    fn decode_packet(
        &mut self,
        input: Option<(&Packet, f64)>,
    ) -> symphonia::core::errors::Result<Option<(GenericAudioBufferRef<'_>, f64)>>;
}

impl AudioStreamDecoder for Box<dyn AudioDecoder> {
    fn reset(&mut self) {
        self.as_mut().reset();
    }

    fn decode_packet(
        &mut self,
        input: Option<(&Packet, f64)>,
    ) -> symphonia::core::errors::Result<Option<(GenericAudioBufferRef<'_>, f64)>> {
        let Some((packet, timestamp)) = input else { return Ok(None) };
        Ok(Some((self.decode(packet)?, timestamp)))
    }
}

pub struct BuiltinAudioDecoders;

impl AudioDecoderProvider for BuiltinAudioDecoders {
    fn supports_codec(&self, codec: AudioCodec) -> bool {
        use symphonia::core::codecs::audio::well_known::*;
        let id = match codec {
            // WAV codec "1" is integer PCM. Stream creation refines the bit depth.
            AudioCodec::Pcm => CODEC_ID_PCM_S16LE,
            AudioCodec::Mp3 => CODEC_ID_MP3,
            AudioCodec::Aac => CODEC_ID_AAC,
            AudioCodec::Vorbis => CODEC_ID_VORBIS,
            AudioCodec::Opus => CODEC_ID_OPUS,
            AudioCodec::Flac => CODEC_ID_FLAC,
            AudioCodec::Ac3 => CODEC_ID_AC3,
            AudioCodec::Eac3 => CODEC_ID_EAC3,
            AudioCodec::Ac4 => CODEC_ID_AC4,
            AudioCodec::XheAac | AudioCodec::Dts | AudioCodec::Dtse | AudioCodec::DtsXp2 => return false,
        };
        FileReaderCodecs().get_audio_decoder(id).is_some()
    }

    fn create_decoder(&self, params: &AudioCodecParameters) -> Option<Box<dyn AudioDecoder>> {
        FileReaderCodecs().make_audio_decoder(params, &AudioDecoderOptions::default()).ok()
    }

    fn decode_file(&self, bytes: &[u8], sample_rate: f32) -> Result<AudioBufferData, String> {
        DecodeAudioFile(bytes, sample_rate)
    }
}

/// Start decoding `bytes` on a decoder thread; the result is posted as
/// `Notification::DecodeComplete { request }`.
pub fn DecodeAudioData(
    decoder: Option<Arc<dyn AudioDecoderProvider>>,
    bytes: Vec<u8>,
    sample_rate: f32,
    request: u64,
    notifications: Arc<NotificationQueue>,
) {
    let Some(decoder) = decoder else {
        // Use the usual asynchronous EncodingError path without a decoder thread.
        notifications.Post(Notification::DecodeComplete {
            request,
            result: Err(DECODE_ERROR_MESSAGE.into()),
        });
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("webaudio-decoder".into())
        .spawn({
            let notifications = notifications.clone();
            move || {
                let result = decoder.decode_file(&bytes, sample_rate);
                notifications.Post(Notification::DecodeComplete { request, result });
            }
        });
    if spawned.is_err() {
        notifications.Post(Notification::DecodeComplete {
            request,
            result: Err(DECODE_ERROR_MESSAGE.into()),
        });
    }
}

/// Decode and resample synchronously.
// Source: third_party/blink/renderer/platform/audio/audio_bus.cc:815-832
// (AudioBus::CreateBusFromInMemoryAudioFile with mix_to_mono = false).
pub fn DecodeAudioFile(bytes: &[u8], sample_rate: f32) -> Result<AudioBufferData, String> {
    DecodeAudioFileWith(&BuiltinAudioDecoders, bytes, sample_rate)
}

/// Use only the selected packet decoders. A platform file reader can defer
/// unsupported files here without pulling in the full software registry.
pub fn DecodeAudioFileWith(
    provider: &dyn AudioDecoderProvider,
    bytes: &[u8],
    sample_rate: f32,
) -> Result<AudioBufferData, String> {
    let decoded = DecodeAudioFileData(provider, bytes).ok_or_else(|| DECODE_ERROR_MESSAGE.to_owned())?;
    if (decoded.sample_rate - sample_rate).abs() < f32::EPSILON || sample_rate <= 0.0 {
        return Ok(decoded);
    }
    let channels: Vec<Vec<f32>> = decoded
        .channels
        .iter()
        .map(|channel| Resample(channel, decoded.sample_rate as f64, sample_rate as f64))
        .collect();
    let length = channels.first().map_or(0, Vec::len);
    Ok(AudioBufferData {
        sample_rate,
        length,
        channels,
    })
}

/// Symphonia's built-in decoders plus [`opus::OpusAudioDecoder`]: the
/// decoder set AudioFileReader::OpenDecoder chooses from, and the one the
/// media engine's AudioDecoderStream selects from (media's decoder factory).
pub fn FileReaderCodecs() -> &'static CodecRegistry {
    static REGISTRY: OnceLock<CodecRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder::<opus::OpusAudioDecoder>();
        registry
    })
}

// Source: content/renderer/media/audio_decoder.cc:36-114 (DecodeAudioFileData)
// over media/filters/audio_file_reader.cc:55-215 (Open, Read) and :316-344
// (OnOutput).
fn DecodeAudioFileData(provider: &dyn AudioDecoderProvider, bytes: &[u8]) -> Option<AudioBufferData> {
    // AudioFileReader::OpenDemuxer: probe the container by content (no MIME
    // type or extension hint; FFmpegGlue::OpenContext probes the bytes),
    // then take the first audio stream.
    let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), source, FormatOptions::default(), MetadataOptions::default())
        .ok()?;
    let (track_id, codec_params) = format.tracks().iter().find_map(|track| match &track.codec_params {
        Some(CodecParameters::Audio(params)) => Some((track.id, params.clone())),
        _ => None,
    })?;

    // AudioFileReader::OpenDecoder.
    let mut decoder = provider.create_decoder(&codec_params)?;

    // AudioFileReader::Read: decode every packet of the stream. The end of
    // the stream, a demuxer error, a decode error, or (OnOutput) a midstream
    // sample rate or channel count change ends the read and keeps what was
    // decoded so far. Symphonia's ResetRequired (a chained Ogg stream with
    // a new configuration) is such a change.
    let mut sample_rate: Option<u32> = None;
    let mut channels: Vec<Vec<f32>> = Vec::new();
    let mut planes: Vec<Vec<f32>> = Vec::new();
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != track_id {
            continue;
        }
        let Ok(buffer) = decoder.decode(&packet) else {
            break;
        };
        if buffer.frames() == 0 {
            continue;
        }
        let rate = buffer.spec().rate();
        let channel_count = buffer.spec().channels().count();
        match sample_rate {
            None => {
                sample_rate = Some(rate);
                channels = vec![Vec::new(); channel_count];
            }
            Some(expected) if expected != rate || channel_count != channels.len() => break,
            Some(_) => {}
        }
        buffer.copy_to_vecs_planar::<f32>(&mut planes);
        for (channel, plane) in channels.iter_mut().zip(&planes) {
            channel.extend_from_slice(plane);
        }
    }

    // DecodeAudioFileData's sanity checks and empty-result rejection.
    let sample_rate = sample_rate?;
    let length = channels.first().map_or(0, Vec::len);
    if channels.is_empty()
        || channels.len() > MAX_CHANNELS
        || !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate)
        || length == 0
    {
        return None;
    }
    Some(AudioBufferData {
        sample_rate: sample_rate as f32,
        length,
        channels,
    })
}

/// A windowed-sinc resampler (media::SincResampler's kernel shape: 32
/// taps, Blackman window, cut off below the lower Nyquist).
fn Resample(source: &[f32], from: f64, to: f64) -> Vec<f32> {
    let ratio = from / to;
    let length = ((source.len() as f64) / ratio).round().max(1.0) as usize;
    let cutoff = (to / from).min(1.0) * 0.97;
    let half_taps = 16i64;
    let pi = std::f64::consts::PI;
    let mut output = Vec::with_capacity(length);
    for n in 0..length {
        let center = n as f64 * ratio;
        let base = center.floor() as i64;
        let mut sum = 0.0f64;
        for k in (base - half_taps + 1)..=(base + half_taps) {
            if k < 0 || k as usize >= source.len() {
                continue;
            }
            let x = center - k as f64;
            let sinc = if x == 0.0 { cutoff } else { (pi * cutoff * x).sin() / (pi * x) };
            let t = (x / half_taps as f64 + 1.0) * 0.5;
            let window = if (0.0..=1.0).contains(&t) {
                0.42 - 0.5 * (2.0 * pi * t).cos() + 0.08 * (4.0 * pi * t).cos()
            } else {
                0.0
            };
            sum += source[k as usize] as f64 * sinc * window;
        }
        output.push(sum as f32);
    }
    output
}
