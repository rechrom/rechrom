//! BaseAudioContext::decodeAudioData's decoder (AsyncAudioDecoder on its
//! own thread over platform/audio's AudioBus::CreateBusFromInMemoryAudioFile,
//! which Chromium backs with FFmpeg): the decoded file resampled to the
//! context's sample rate.
//!
//! Only RIFF/WAVE is decoded (integer PCM of 8, 16, 24 or 32 bits and
//! 32/64-bit float, plain or WAVE_FORMAT_EXTENSIBLE). MP3, AAC, Opus,
//! Vorbis and FLAC reject with EncodingError: the workspace has no
//! pure-Rust decoder for them in Cargo.lock.

use std::sync::Arc;

use crate::nodes::AudioBufferData;
use crate::renderer::{Notification, NotificationQueue};

/// Start decoding `bytes` on a decoder thread; the result is posted as
/// `Notification::DecodeComplete { request }`.
pub fn DecodeAudioData(bytes: Vec<u8>, sample_rate: f32, request: u64, notifications: Arc<NotificationQueue>) {
    let spawned = std::thread::Builder::new()
        .name("webaudio-decoder".into())
        .spawn({
            let notifications = notifications.clone();
            move || {
                let result = DecodeAudioFile(&bytes, sample_rate);
                notifications.Post(Notification::DecodeComplete { request, result });
            }
        });
    if spawned.is_err() {
        notifications.Post(Notification::DecodeComplete {
            request,
            result: Err("Unable to decode audio data".into()),
        });
    }
}

/// Decode and resample synchronously.
pub fn DecodeAudioFile(bytes: &[u8], sample_rate: f32) -> Result<AudioBufferData, String> {
    let decoded = DecodeWave(bytes).ok_or_else(|| "Unable to decode audio data".to_owned())?;
    if decoded.channels.is_empty() || decoded.length == 0 {
        return Err("Unable to decode audio data".into());
    }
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

fn U16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}
fn U32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

fn DecodeWave(bytes: &[u8]) -> Option<AudioBufferData> {
    if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut position = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    while position + 8 <= bytes.len() {
        let id = &bytes[position..position + 4];
        let size = U32(bytes, position + 4)? as usize;
        let body_start = position + 8;
        let body_end = (body_start + size).min(bytes.len());
        let body = &bytes[body_start..body_end];
        match id {
            b"fmt " => {
                let mut tag = U16(body, 0)?;
                let channels = U16(body, 2)?;
                let rate = U32(body, 4)?;
                let bits = U16(body, 14)?;
                if tag == WAVE_FORMAT_EXTENSIBLE {
                    // The SubFormat GUID's first two bytes are the format tag.
                    tag = U16(body, 24)?;
                }
                format = Some((tag, channels, rate, bits));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        position = body_start + size + (size & 1);
    }
    let (tag, channel_count, rate, bits) = format?;
    let data = data?;
    if channel_count == 0 || rate == 0 {
        return None;
    }
    let channel_count = channel_count as usize;
    let bytes_per_sample = (bits as usize).div_ceil(8);
    if bytes_per_sample == 0 {
        return None;
    }
    let frames = data.len() / (bytes_per_sample * channel_count);
    let mut channels = vec![Vec::with_capacity(frames); channel_count];
    for frame in 0..frames {
        for (channel, output) in channels.iter_mut().enumerate() {
            let at = (frame * channel_count + channel) * bytes_per_sample;
            let sample = &data[at..at + bytes_per_sample];
            let value = match (tag, bytes_per_sample) {
                (WAVE_FORMAT_PCM, 1) => (sample[0] as f32 - 128.0) / 128.0,
                (WAVE_FORMAT_PCM, 2) => i16::from_le_bytes([sample[0], sample[1]]) as f32 / 32768.0,
                (WAVE_FORMAT_PCM, 3) => {
                    let value = i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8;
                    value as f32 / 8_388_608.0
                }
                (WAVE_FORMAT_PCM, 4) => {
                    i32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]) as f32 / 2_147_483_648.0
                }
                (WAVE_FORMAT_IEEE_FLOAT, 4) => f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]),
                (WAVE_FORMAT_IEEE_FLOAT, 8) => f64::from_le_bytes(sample.try_into().ok()?) as f32,
                _ => return None,
            };
            output.push(value);
        }
    }
    Some(AudioBufferData {
        sample_rate: rate as f32,
        length: frames,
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
