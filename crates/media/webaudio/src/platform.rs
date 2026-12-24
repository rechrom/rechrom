//! The embedder's audio output boundary (Blink platform/audio's
//! AudioDestination over Platform::CreateAudioDevice / WebAudioDevice).
//!
//! The engine never opens an OS device: the embedding supplies an
//! [`AudioDeviceFactory`] (WASAPI on Windows in `apps/rechrom_desktop`), whose
//! devices call the context's [`AudioDeviceCallback`] from their own audio
//! thread for each hardware buffer. Without one, [`NullAudioDeviceFactory`]
//! renders on a timer thread at the hardware rate and discards the samples
//! (as headless Chrome's fake audio output stream does), so currentTime
//! still advances in real time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What an AudioContext asks of its device (WebAudioLatencyHint and the
/// optional context sample rate; AudioDestination::Create).
#[derive(Clone, Debug)]
pub struct AudioDeviceParams {
    /// The AudioContextOptions sampleRate, None for the hardware rate. A
    /// device whose rate differs resamples (AudioDestination's
    /// MediaMultiChannelResampler).
    pub sample_rate: Option<f32>,
    /// The latency the page asked for, in seconds (interactive: 0).
    pub latency_hint: f64,
}

/// The opened device: its rate, channel count and callback buffer size
/// (AudioDestination::SampleRate, MaxChannelCount, FramesPerBuffer).
#[derive(Clone, Copy, Debug)]
pub struct AudioDeviceInfo {
    pub sample_rate: f32,
    pub channels: u32,
    pub frames_per_buffer: u32,
}

// Kept: WebAudioDevice::RenderCallback (AudioDestination::Render), impl in
// webaudio's realtime renderer; devices in rechrom_app call it.
/// The render callback a device calls from its audio thread: fill
/// `destination` (interleaved, `channels` per frame) with `frames` frames.
pub trait AudioDeviceCallback: Send {
    fn Render(&mut self, destination: &mut [f32], channels: usize, frames: usize);
}

// Kept: WebAudioDevice (platform/audio/audio_destination.h), impl in
// rechrom_app (WASAPI) and here (NullAudioDevice).
/// One opened output stream.
pub trait AudioDevice: Send {
    fn Info(&self) -> AudioDeviceInfo;
    /// WebAudioDevice::Start: the device starts calling the callback.
    fn Start(&mut self);
    /// WebAudioDevice::Stop (Pause): no callback runs after it returns.
    fn Stop(&mut self);
}

// Kept: Platform::CreateAudioDevice, the embedder service (impl in
// rechrom_app and NullAudioDeviceFactory).
/// Opens output streams for AudioContexts.
pub trait AudioDeviceFactory: Send + Sync {
    fn CreateAudioDevice(
        &self,
        params: &AudioDeviceParams,
        callback: Box<dyn AudioDeviceCallback>,
    ) -> Box<dyn AudioDevice>;
}

// Kept: blink::WebAudioSourceProvider (public/platform/
// web_audio_source_provider.h) with its AudioSourceProvider::ProvideInput,
// impl in media (WebAudioSourceProviderImpl).
/// A media element's decoded audio, pulled by its MediaElementAudioSourceNode
/// on the render thread (MediaElementAudioSourceHandler::Process ->
/// HTMLMediaElement::AudioSourceProviderImpl::ProvideInput ->
/// WebAudioSourceProviderImpl::ProvideInput).
pub trait MediaElementAudioSourceProvider: Send + Sync {
    /// WebAudioSourceProviderImpl::SetClient: `true` once a
    /// MediaElementAudioSourceNode took the element's audio; from then on it
    /// plays through the graph instead of the element's output device.
    fn SetClient(&self, attached: bool);
    /// Whether a MediaElementAudioSourceNode already took this element's
    /// audio (MediaElementAudioSourceNode::Create's "already connected").
    fn HasClient(&self) -> bool;
    /// AudioSourceProviderClient::SetFormat's channel count: the decoded
    /// stream's channels, 0 before the stream's metadata is known.
    fn NumberOfChannels(&self) -> usize;
    /// AudioSourceProvider::ProvideInput: fill the first `frames` frames of
    /// every channel of `destination` (planar) at `sample_rate`; silence
    /// while the element does not play.
    fn ProvideInput(&self, destination: &mut [Vec<f32>], frames: usize, sample_rate: f32);
}

/// The output used when the embedding has none: headless runs, and macOS /
/// Linux until their AudioUnit / PulseAudio devices are translated.
#[derive(Default)]
pub struct NullAudioDeviceFactory;

/// The null device's hardware rate (the fake output's default rate).
pub const NULL_DEVICE_SAMPLE_RATE: f32 = 48000.0;

impl AudioDeviceFactory for NullAudioDeviceFactory {
    fn CreateAudioDevice(
        &self,
        params: &AudioDeviceParams,
        callback: Box<dyn AudioDeviceCallback>,
    ) -> Box<dyn AudioDevice> {
        Box::new(NullAudioDevice::new(params.sample_rate.unwrap_or(NULL_DEVICE_SAMPLE_RATE), callback))
    }
}

/// media::FakeAudioOutputStream: renders 10 ms buffers on a timer thread
/// against absolute deadlines, discarding the output.
pub struct NullAudioDevice {
    info: AudioDeviceInfo,
    callback: Option<Box<dyn AudioDeviceCallback>>,
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<Box<dyn AudioDeviceCallback>>>,
}

impl NullAudioDevice {
    pub fn new(sample_rate: f32, callback: Box<dyn AudioDeviceCallback>) -> Self {
        Self {
            info: AudioDeviceInfo {
                sample_rate,
                channels: 2,
                frames_per_buffer: ((sample_rate / 100.0).round() as u32).max(128),
            },
            callback: Some(callback),
            running: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }
}

impl AudioDevice for NullAudioDevice {
    fn Info(&self) -> AudioDeviceInfo {
        self.info
    }

    fn Start(&mut self) {
        if self.thread.is_some() {
            return;
        }
        let Some(mut callback) = self.callback.take() else {
            return;
        };
        self.running.store(true, Ordering::SeqCst);
        let running = self.running.clone();
        let info = self.info;
        let spawned = std::thread::Builder::new()
            .name("webaudio-null-output".into())
            .spawn(move || {
                let channels = info.channels as usize;
                let frames = info.frames_per_buffer as usize;
                let mut buffer = vec![0.0f32; channels * frames];
                let period = Duration::from_secs_f64(frames as f64 / info.sample_rate as f64);
                let mut deadline = Instant::now();
                while running.load(Ordering::SeqCst) {
                    callback.Render(&mut buffer, channels, frames);
                    deadline += period;
                    let now = Instant::now();
                    if deadline > now {
                        std::thread::sleep(deadline - now);
                    } else if now - deadline > period * 10 {
                        // Far behind (a suspended process): resynchronize
                        // instead of rendering a burst.
                        deadline = now;
                    }
                }
                callback
            });
        match spawned {
            Ok(handle) => self.thread = Some(handle),
            Err(_) => self.running.store(false, Ordering::SeqCst),
        }
    }

    fn Stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            if let Ok(callback) = thread.join() {
                self.callback = Some(callback);
            }
        }
    }
}

impl Drop for NullAudioDevice {
    fn drop(&mut self) {
        self.Stop();
    }
}
