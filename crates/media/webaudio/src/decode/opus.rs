//! media/filters/opus_audio_decoder.cc for decodeAudioData: Symphonia
//! demuxes Opus from Ogg, WebM / Matroska and MP4 (CODEC_ID_OPUS with the
//! OpusHead identification header as extra data) but ships no Opus decoder,
//! so this registers one over the pure-Rust `opus-decoder` multistream
//! decoder (libopus opus_multistream_decoder.c), configured from the
//! OpusHead the way Chromium configures libopus.

use opus_decoder::OpusMultistreamDecoder;
use symphonia::core::audio::{AudioBuffer, AudioMut, AudioSpec, Channels, GenericAudioBufferRef, Position};
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult};
use symphonia::core::codecs::registry::{RegisterableAudioDecoder, SupportedAudioCodec};
use symphonia::core::codecs::CodecInfo;
use symphonia::core::errors::{decode_error, unsupported_error, Result};
use symphonia::core::packet::PacketRef;

/// Opus always decodes at 48 kHz (OpusAudioDecoder::Initialize keeps the
/// config's samples_per_second, which FFmpeg and Symphonia report as 48000
/// for every Opus stream).
const OPUS_DECODE_SAMPLE_RATE: u32 = 48_000;

// Source: media/filters/opus_audio_decoder.cc:37-38
// Maximum packet size used in Xiph's opusdec and FFmpeg's libopusdec.
const MAX_OPUS_OUTPUT_PACKET_SIZE_SAMPLES: usize = 960 * 6;

// Source: media/formats/common/opus_constants.h (OPUS_EXTRADATA_* offsets).
const OPUS_EXTRADATA_SIZE: usize = 19;
const OPUS_EXTRADATA_CHANNELS_OFFSET: usize = 9;
const OPUS_EXTRADATA_GAIN_OFFSET: usize = 16;
const OPUS_EXTRADATA_CHANNEL_MAPPING_OFFSET: usize = 18;
const OPUS_EXTRADATA_NUM_STREAMS_OFFSET: usize = 19;
const OPUS_EXTRADATA_NUM_COUPLED_OFFSET: usize = 20;
const OPUS_EXTRADATA_STREAM_MAP_OFFSET: usize = 21;
const OPUS_CHANNEL_MAPPING_FAMILY_DEFAULT: u8 = 0;
const OPUS_CHANNEL_MAPPING_FAMILY_VORBIS: u8 = 1;
const OPUS_MAX_CHANNELS_WITH_DEFAULT_LAYOUT: usize = 2;
const OPUS_MAX_VORBIS_CHANNELS: usize = 8;

/// GetVorbisToChromiumChannelLayoutOffsets: for each output channel in
/// Chromium order (L, R, C, LFE, BL, BR, ... as FFmpeg produces, which is
/// also Symphonia's canonical plane order), the Vorbis-order input channel.
const VORBIS_TO_CHROMIUM_CHANNEL_LAYOUT_OFFSETS: [&[u8]; OPUS_MAX_VORBIS_CHANNELS] = [
    &[0],
    &[0, 1],
    &[0, 2, 1],
    &[0, 1, 2, 3],
    &[0, 2, 1, 3, 4],
    &[0, 2, 1, 5, 3, 4],
    &[0, 2, 1, 6, 5, 3, 4],
    &[0, 2, 1, 7, 5, 6, 3, 4],
];

/// The speaker positions of a Vorbis-family layout, as a Symphonia mask
/// (its canonical plane order is the Chromium order above).
fn VorbisLayoutPositions(channels: usize) -> Position {
    let front = Position::FRONT_LEFT | Position::FRONT_RIGHT;
    match channels {
        1 => Position::FRONT_LEFT,
        2 => front,
        3 => front | Position::FRONT_CENTER,
        4 => front | Position::REAR_LEFT | Position::REAR_RIGHT,
        5 => front | Position::FRONT_CENTER | Position::REAR_LEFT | Position::REAR_RIGHT,
        6 => front | Position::FRONT_CENTER | Position::LFE1 | Position::REAR_LEFT | Position::REAR_RIGHT,
        7 => {
            front
                | Position::FRONT_CENTER
                | Position::LFE1
                | Position::REAR_CENTER
                | Position::SIDE_LEFT
                | Position::SIDE_RIGHT
        }
        _ => {
            front
                | Position::FRONT_CENTER
                | Position::LFE1
                | Position::REAR_LEFT
                | Position::REAR_RIGHT
                | Position::SIDE_LEFT
                | Position::SIDE_RIGHT
        }
    }
}

// Source: media/filters/opus_audio_decoder.cc:55-65
struct OpusExtraData {
    channels: usize,
    channel_mapping: u8,
    num_streams: usize,
    num_coupled: usize,
    gain_db: i16,
    stream_map: Vec<u8>,
}

// Source: media/filters/opus_audio_decoder.cc:67-177 (ParseOpusExtraData).
// The demuxers always supply the OpusHead, so the WebCodecs branch for an
// absent description is not needed here.
fn ParseOpusExtraData(data: &[u8]) -> Option<OpusExtraData> {
    if data.len() < OPUS_EXTRADATA_SIZE {
        return None;
    }
    let channels = data[OPUS_EXTRADATA_CHANNELS_OFFSET] as usize;
    if channels == 0 {
        return None;
    }
    let gain_db = i16::from_le_bytes([data[OPUS_EXTRADATA_GAIN_OFFSET], data[OPUS_EXTRADATA_GAIN_OFFSET + 1]]);
    let channel_mapping = data[OPUS_EXTRADATA_CHANNEL_MAPPING_OFFSET];
    if channel_mapping == OPUS_CHANNEL_MAPPING_FAMILY_DEFAULT {
        if channels > OPUS_MAX_CHANNELS_WITH_DEFAULT_LAYOUT {
            return None;
        }
        return Some(OpusExtraData {
            channels,
            channel_mapping,
            num_streams: 1,
            num_coupled: usize::from(channels > 1),
            gain_db,
            stream_map: (0..channels as u8).collect(),
        });
    }
    let num_streams = *data.get(OPUS_EXTRADATA_NUM_STREAMS_OFFSET)? as usize;
    let num_coupled = *data.get(OPUS_EXTRADATA_NUM_COUPLED_OFFSET)? as usize;
    let stream_map = data
        .get(OPUS_EXTRADATA_STREAM_MAP_OFFSET..OPUS_EXTRADATA_STREAM_MAP_OFFSET + channels)?
        .to_vec();
    Some(OpusExtraData {
        channels,
        channel_mapping,
        num_streams,
        num_coupled,
        gain_db,
        stream_map,
    })
}

// Source: media/filters/opus_audio_decoder.cc:179-229 (BuildOpusChannelMapping
// and RemapOpusChannelLayout:40-53): the libopus `mapping` array, reordered
// so the decoder writes Chromium's channel order directly.
fn BuildOpusChannelMapping(extra_data: &OpusExtraData) -> Option<Vec<u8>> {
    let channels = extra_data.channels;
    match extra_data.channel_mapping {
        OPUS_CHANNEL_MAPPING_FAMILY_DEFAULT => {
            if channels > OPUS_MAX_CHANNELS_WITH_DEFAULT_LAYOUT {
                return None;
            }
            Some((0..channels as u8).collect())
        }
        OPUS_CHANNEL_MAPPING_FAMILY_VORBIS => {
            if channels > OPUS_MAX_VORBIS_CHANNELS {
                return None;
            }
            let offsets = VORBIS_TO_CHROMIUM_CHANNEL_LAYOUT_OFFSETS[channels - 1];
            Some(
                offsets
                    .iter()
                    .map(|&offset| extra_data.stream_map[offset as usize])
                    .collect(),
            )
        }
        // Family 2 (ambisonics) and 255 (custom) keep the header's map.
        _ => Some(extra_data.stream_map.clone()),
    }
}

pub(super) struct OpusAudioDecoder {
    params: AudioCodecParameters,
    gapless: bool,
    decoder: OpusMultistreamDecoder,
    channels: usize,
    /// OPUS_SET_GAIN: the header's Q7.8 dB output gain as a linear factor.
    gain: f32,
    interleaved: Vec<f32>,
    buf: AudioBuffer<f32>,
}

impl OpusAudioDecoder {
    // Source: media/filters/opus_audio_decoder.cc:334-408 (ConfigureDecoder).
    fn Create(params: &AudioCodecParameters, opts: &AudioDecoderOptions) -> Result<Self> {
        let Some(extra_data) = params.extra_data.as_deref().and_then(ParseOpusExtraData) else {
            return decode_error("opus: invalid extra data");
        };
        let Some(mapping) = BuildOpusChannelMapping(&extra_data) else {
            return unsupported_error("opus: unsupported channel mapping");
        };
        let Ok(decoder) = OpusMultistreamDecoder::new(
            OPUS_DECODE_SAMPLE_RATE,
            extra_data.channels,
            extra_data.num_streams,
            extra_data.num_coupled,
            &mapping,
        ) else {
            return decode_error("opus: failed to create the multistream decoder");
        };
        let channels = match extra_data.channel_mapping {
            OPUS_CHANNEL_MAPPING_FAMILY_DEFAULT | OPUS_CHANNEL_MAPPING_FAMILY_VORBIS => {
                Channels::Positioned(VorbisLayoutPositions(extra_data.channels))
            }
            _ => Channels::Discrete(extra_data.channels as u16),
        };
        let mut params = params.clone();
        params.with_sample_rate(OPUS_DECODE_SAMPLE_RATE).with_channels(channels.clone());
        // libopus OPUS_SET_GAIN: gain in Q8 dB, applied as 10^(g / (20 * 256)).
        let gain = 10f32.powf(extra_data.gain_db as f32 / (20.0 * 256.0));
        Ok(Self {
            params,
            gapless: opts.gapless,
            decoder,
            channels: extra_data.channels,
            gain,
            interleaved: vec![0.0; MAX_OPUS_OUTPUT_PACKET_SIZE_SAMPLES * extra_data.channels],
            buf: AudioBuffer::new(
                AudioSpec::new(OPUS_DECODE_SAMPLE_RATE, channels),
                MAX_OPUS_OUTPUT_PACKET_SIZE_SAMPLES,
            ),
        })
    }

    // Source: media/filters/opus_audio_decoder.cc:416-460 (DecodeBuffer:
    // opus_multistream_decode_float into the output buffer).
    fn DecodePacket(&mut self, packet: &PacketRef<'_>) -> Result<()> {
        let Ok(frames) = self.decoder.decode_float(packet.data, &mut self.interleaved, false) else {
            return decode_error("opus: failed to decode packet");
        };
        self.buf.render_uninit(Some(frames));
        for channel in 0..self.channels {
            let Some(plane) = self.buf.plane_mut(channel) else {
                return decode_error("opus: missing audio plane");
            };
            for (frame, sample) in plane.iter_mut().enumerate().take(frames) {
                *sample = self.interleaved[frame * self.channels + channel] * self.gain;
            }
        }
        // The container's pre-skip and end trimming (AudioDiscardHelper in
        // Chromium) arrive as the packet's trim values.
        if self.gapless {
            self.buf.trim(packet.trim_start.get() as usize, packet.trim_end.get() as usize);
        }
        Ok(())
    }
}

impl AudioDecoder for OpusAudioDecoder {
    fn reset(&mut self) {
        self.decoder.reset();
    }

    fn codec_info(&self) -> &CodecInfo {
        &OPUS_CODECS[0].info
    }

    fn codec_params(&self) -> &AudioCodecParameters {
        &self.params
    }

    fn decode_ref(&mut self, packet: &PacketRef<'_>) -> Result<GenericAudioBufferRef<'_>> {
        self.buf.clear();
        if let Err(error) = self.DecodePacket(packet) {
            self.buf.clear();
            return Err(error);
        }
        Ok(GenericAudioBufferRef::F32(&self.buf))
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> GenericAudioBufferRef<'_> {
        GenericAudioBufferRef::F32(&self.buf)
    }
}

impl RegisterableAudioDecoder for OpusAudioDecoder {
    fn try_registry_new(params: &AudioCodecParameters, opts: &AudioDecoderOptions) -> Result<Box<dyn AudioDecoder>>
    where
        Self: Sized,
    {
        Ok(Box::new(Self::Create(params, opts)?))
    }

    fn supported_codecs() -> &'static [SupportedAudioCodec] {
        &OPUS_CODECS
    }
}

static OPUS_CODECS: [SupportedAudioCodec; 1] = [SupportedAudioCodec {
    id: CODEC_ID_OPUS,
    info: CodecInfo {
        short_name: "opus",
        long_name: "Opus",
        profiles: &[],
    },
}];
