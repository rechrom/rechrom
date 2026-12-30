//! Web host media services. The player owns loading, demuxing, seeking,
//! the clock and mixing. Only codec configuration and buffers cross to JS.
#![allow(non_snake_case)]

use media::{
    AudioCodec, AudioDecoderProvider, MediaDecoders, MediaProvider, VideoDecoderSelection,
    VideoDecoderService, WebMediaPlayer, WebMediaPlayerImpl, WebMediaPlayerParams,
};
use std::sync::{Arc, OnceLock};
use symphonia::core::{
    audio::{AudioBuffer, AudioMut, AudioSpec, GenericAudioBufferRef},
    codecs::{
        audio::{well_known::*, AudioCodecParameters, AudioDecoder, AudioDecoderOptions},
        registry::RegisterableAudioDecoder,
    },
    errors::{Error, Result},
    packet::Packet,
};
use symphonia::default::codecs::{AlacDecoder, PcmDecoder};
use webaudio::{
    decode::AudioStreamDecoder,
    nodes::AudioBufferData,
    platform::{
        AudioDevice, AudioDeviceCallback, AudioDeviceFactory, AudioDeviceParams, NullAudioDevice,
        NULL_DEVICE_SAMPLE_RATE,
    },
};

#[link(wasm_import_module = "audio")]
extern "C" {
    fn supports(codec: *const u8, len: usize) -> bool;
    fn configure(
        codec: *const u8,
        len: usize,
        rate: u32,
        channels: usize,
        extra: *const u8,
        size: usize,
    ) -> u32;
    fn decode(
        id: u32,
        data: *const u8,
        len: usize,
        timestamp_us: f64,
        trim_start: u32,
        trim_end: u32,
        info: *mut f64,
    ) -> bool;
    fn drain(id: u32, info: *mut f64) -> bool;
    fn copy_plane(id: u32, plane: usize, samples: *mut f32, len: usize) -> bool;
    fn reset(id: u32) -> bool;
    fn close_decoder(id: u32);
    fn decode_file(data: *const u8, len: usize, rate: f32, info: *mut u32) -> bool;
    fn release_file();
    fn output(samples: *const f32, len: usize, rate: f32);
}

// The platform service is the entire video decoder list on the Web. The
// native DefaultMediaProvider also selects a software AV1 fallback.
pub struct WebMediaProvider {
    pub audio: Option<Arc<dyn AudioDecoderProvider>>,
}

impl MediaProvider for WebMediaProvider {
    fn decoders(&self, platform: Option<Arc<dyn VideoDecoderService>>) -> MediaDecoders {
        MediaDecoders {
            audio: self.audio.clone(),
            video: VideoDecoderSelection::new(platform, None),
        }
    }

    fn create_player(
        &self,
        params: WebMediaPlayerParams,
        decoders: &MediaDecoders,
    ) -> Box<dyn WebMediaPlayer> {
        Box::new(WebMediaPlayerImpl::new(params, decoders))
    }
}

pub struct WebAudioDecoders;

const CODECS: [(AudioCodec, &str); 5] = [
    (AudioCodec::Mp3, "mp3"),
    (AudioCodec::Aac, "mp4a.40.2"),
    (AudioCodec::Opus, "opus"),
    (AudioCodec::Vorbis, "vorbis"),
    (AudioCodec::Flac, "flac"),
];

impl AudioDecoderProvider for WebAudioDecoders {
    fn supports_codec(&self, codec: AudioCodec) -> bool {
        if codec == AudioCodec::Pcm {
            return true;
        }
        static SUPPORT: OnceLock<[bool; CODECS.len()]> = OnceLock::new();
        let Some(index) = CODECS.iter().position(|(kind, _)| *kind == codec) else {
            return false;
        };
        SUPPORT
            .get_or_init(|| CODECS.map(|(_, name)| unsafe { supports(name.as_ptr(), name.len()) }))
            [index]
    }

    // Retain raw sample conversion (including big-endian PCM) and ALAC
    // without registering all of Symphonia's compressed audio codecs.
    fn create_decoder(&self, params: &AudioCodecParameters) -> Option<Box<dyn AudioDecoder>> {
        let opts = AudioDecoderOptions::default();
        if params.codec == CODEC_ID_ALAC {
            AlacDecoder::try_registry_new(params, &opts).ok()
        } else if PcmDecoder::supported_codecs()
            .iter()
            .any(|c| c.id == params.codec)
        {
            PcmDecoder::try_registry_new(params, &opts).ok()
        } else {
            None
        }
    }

    fn create_stream_decoder(
        &self,
        params: &AudioCodecParameters,
    ) -> Option<Box<dyn AudioStreamDecoder>> {
        let kind = match params.codec {
            CODEC_ID_MP3 => AudioCodec::Mp3,
            CODEC_ID_AAC => AudioCodec::Aac,
            CODEC_ID_OPUS => AudioCodec::Opus,
            CODEC_ID_VORBIS => AudioCodec::Vorbis,
            CODEC_ID_FLAC => AudioCodec::Flac,
            _ => return Some(Box::new(self.create_decoder(params)?)),
        };
        let (_, codec) = CODECS.iter().find(|(k, _)| *k == kind)?;
        let rate = params.sample_rate?;
        let layout = params.channels.clone()?;
        let channels = layout.count();
        if !(1..=32).contains(&channels) || !(3000..=768000).contains(&rate) {
            return None;
        }
        let extra = params.extra_data.as_deref().unwrap_or_default();
        let id = unsafe {
            configure(
                codec.as_ptr(),
                codec.len(),
                rate,
                channels,
                extra.as_ptr(),
                extra.len(),
            )
        };
        if id == 0 {
            return None;
        }
        Some(Box::new(WebAudioStream {
            id,
            rate,
            channels,
            ready: true,
            buffer: AudioBuffer::new(AudioSpec::new(rate, layout), 0),
        }))
    }

    // Blink AudioBus::CreateBusFromInMemoryAudioFile (audio_bus.cc:815-832).
    // The host's OfflineAudioContext also resamples to the requested rate.
    fn decode_file(
        &self,
        bytes: &[u8],
        sample_rate: f32,
    ) -> std::result::Result<AudioBufferData, String> {
        let invalid = || "Unable to decode audio data".to_owned();
        let mut info = [0; 2];
        if !unsafe { decode_file(bytes.as_ptr(), bytes.len(), sample_rate, info.as_mut_ptr()) } {
            // Chromium currently rejects ALAC in decodeAudioData.
            return webaudio::decode::DecodeAudioFileWith(self, bytes, sample_rate);
        }
        struct PendingFile;
        impl Drop for PendingFile {
            fn drop(&mut self) {
                unsafe { release_file() }
            }
        }
        let _pending = PendingFile;
        let [length, count] = info.map(|n| n as usize);
        if !(1..=32).contains(&count) || length == 0 || length > (64 * 1024 * 1024) / count {
            return Err(invalid());
        }
        let mut channels = Vec::with_capacity(count);
        for index in 0..count {
            let mut plane = Vec::new();
            plane.try_reserve_exact(length).map_err(|_| invalid())?;
            plane.resize(length, 0.0);
            // ID zero belongs to this worker's pending whole-file decode.
            if !unsafe { copy_plane(0, index, plane.as_mut_ptr(), length) } {
                return Err(invalid());
            }
            channels.push(plane);
        }
        Ok(AudioBufferData {
            sample_rate,
            length,
            channels,
        })
    }
}

struct WebAudioStream {
    id: u32,
    rate: u32,
    channels: usize,
    ready: bool,
    buffer: AudioBuffer<f32>,
}

impl Drop for WebAudioStream {
    fn drop(&mut self) {
        unsafe { close_decoder(self.id) }
    }
}

impl AudioStreamDecoder for WebAudioStream {
    fn reset(&mut self) {
        self.ready = unsafe { reset(self.id) };
    }

    fn decode_packet(
        &mut self,
        input: Option<(&Packet, f64)>,
    ) -> Result<Option<(GenericAudioBufferRef<'_>, f64)>> {
        let failure = || Error::Unsupported("WebCodecs audio decode failed");
        let mut info = [0.0; 4];
        self.buffer.clear();
        if !self.ready {
            return Err(failure());
        }
        let ok = unsafe {
            match input {
                Some((packet, time)) => decode(
                    self.id,
                    packet.data.as_ptr(),
                    packet.data.len(),
                    (time * 1e6).round(),
                    packet.trim_start.get() as u32,
                    packet.trim_end.get() as u32,
                    info.as_mut_ptr(),
                ),
                None => drain(self.id, info.as_mut_ptr()),
            }
        };
        if !ok {
            return Err(failure());
        }
        let [frames, rate, channels, timestamp] = info;
        if frames == 0.0 {
            return Ok(None);
        }
        if !(1.0..=65536.0).contains(&frames)
            || rate != self.rate as f64
            || channels != self.channels as f64
            || !timestamp.is_finite()
        {
            return Err(failure());
        }
        let frames = frames as usize;
        self.buffer.grow_capacity(frames);
        self.buffer.render_uninit(Some(frames));
        for index in 0..self.channels {
            let plane = self.buffer.plane_mut(index).ok_or_else(failure)?;
            if !unsafe { copy_plane(self.id, index, plane.as_mut_ptr(), frames) } {
                return Err(failure());
            }
        }
        Ok(Some((
            GenericAudioBufferRef::F32(&self.buffer),
            timestamp / 1e6,
        )))
    }
}

pub struct WebAudioDeviceFactory;

struct WebOutput {
    callback: Box<dyn AudioDeviceCallback>,
    rate: f32,
}

impl AudioDeviceFactory for WebAudioDeviceFactory {
    fn CreateAudioDevice(
        &self,
        params: &AudioDeviceParams,
        callback: Box<dyn AudioDeviceCallback>,
    ) -> Box<dyn AudioDevice> {
        // Reuse the engine's fixed-rate stereo render thread. Its clock must
        // keep advancing even while the outer page awaits user activation.
        let rate = params.sample_rate.unwrap_or(NULL_DEVICE_SAMPLE_RATE);
        Box::new(NullAudioDevice::new(
            rate,
            Box::new(WebOutput { callback, rate }),
        ))
    }
}

impl AudioDeviceCallback for WebOutput {
    fn Render(&mut self, samples: &mut [f32], channels: usize, frames: usize) {
        self.callback.Render(samples, channels, frames);
        unsafe { output(samples.as_ptr(), samples.len(), self.rate) };
    }
}
