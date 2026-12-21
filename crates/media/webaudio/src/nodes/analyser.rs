//! AnalyserHandler over modules/webaudio/realtime_analyser.cc: the render
//! thread writes the down-mixed input into the analyser's ring buffer
//! (RealtimeAnalyser::WriteInput); the control thread reads the time-domain
//! data and runs the Blackman-windowed FFT with smoothing over it
//! (GetFloatFrequencyData / DoFFTAnalysis), at most once per render
//! quantum.

use std::sync::Mutex;

use super::RenderArgs;
use crate::audio_bus::{AudioBus, ChannelInterpretation, LinearToDecibels, RENDER_QUANTUM_FRAMES};
use crate::fft::Fft;

/// RealtimeAnalyser::kInputBufferSize.
pub const INPUT_BUFFER_SIZE: usize = 32768;

/// The analyser state both threads reach (RealtimeAnalyser).
pub struct AnalyserShared {
    state: Mutex<AnalyserState>,
}

struct AnalyserState {
    input_buffer: Vec<f32>,
    write_index: usize,
    fft_size: usize,
    min_decibels: f64,
    max_decibels: f64,
    smoothing_time_constant: f64,
    magnitude: Vec<f32>,
    /// The render frame the last analysis ran at (DoFFTAnalysisIfNecessary).
    last_analysis_frame: Option<u64>,
    frame: u64,
    fft: Option<(usize, Fft)>,
}

impl Default for AnalyserShared {
    fn default() -> Self {
        Self {
            state: Mutex::new(AnalyserState {
                input_buffer: vec![0.0; INPUT_BUFFER_SIZE],
                write_index: 0,
                fft_size: 2048,
                min_decibels: -100.0,
                max_decibels: -30.0,
                smoothing_time_constant: 0.8,
                magnitude: vec![0.0; 1024],
                last_analysis_frame: None,
                frame: 0,
                fft: None,
            }),
        }
    }
}

impl AnalyserShared {
    pub fn SetFftSize(&self, size: usize) {
        if let Ok(mut state) = self.state.lock() {
            if state.fft_size != size {
                state.fft_size = size;
                state.magnitude = vec![0.0; size / 2];
                state.last_analysis_frame = None;
            }
        }
    }
    pub fn SetMinDecibels(&self, value: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.min_decibels = value;
        }
    }
    pub fn SetMaxDecibels(&self, value: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.max_decibels = value;
        }
    }
    pub fn SetSmoothingTimeConstant(&self, value: f64) {
        if let Ok(mut state) = self.state.lock() {
            state.smoothing_time_constant = value;
        }
    }

    // RealtimeAnalyser::WriteInput.
    fn WriteInput(&self, input: &[f32], frame: u64) {
        // The render thread never waits on the control thread's analysis.
        let Ok(mut state) = self.state.try_lock() else {
            return;
        };
        let mut index = state.write_index;
        for sample in input {
            state.input_buffer[index] = *sample;
            index = (index + 1) % INPUT_BUFFER_SIZE;
        }
        state.write_index = index;
        state.frame = frame;
    }

    /// GetFloatTimeDomainData: the latest `length` samples (up to fftSize).
    pub fn FloatTimeDomainData(&self, length: usize) -> Vec<f32> {
        let Ok(state) = self.state.lock() else {
            return Vec::new();
        };
        let count = length.min(state.fft_size);
        let start = (state.write_index + INPUT_BUFFER_SIZE - state.fft_size) % INPUT_BUFFER_SIZE;
        (0..count)
            .map(|i| state.input_buffer[(start + i) % INPUT_BUFFER_SIZE])
            .collect()
    }

    /// GetByteTimeDomainData: 128 (1 + x), clamped to a byte.
    pub fn ByteTimeDomainData(&self, length: usize) -> Vec<u8> {
        self.FloatTimeDomainData(length)
            .into_iter()
            .map(|value| (128.0 * (value + 1.0)).clamp(0.0, 255.0) as u8)
            .collect()
    }

    // RealtimeAnalyser::DoFFTAnalysis: the Blackman-windowed latest fftSize
    // samples, magnitudes scaled by 1 / fftSize and smoothed over time.
    fn Analyse(state: &mut AnalyserState) {
        if state.last_analysis_frame == Some(state.frame) {
            return;
        }
        state.last_analysis_frame = Some(state.frame);
        let size = state.fft_size;
        if state.fft.as_ref().map(|(fft_size, _)| *fft_size) != Some(size) {
            state.fft = Some((size, Fft::new(size)));
        }
        let start = (state.write_index + INPUT_BUFFER_SIZE - size) % INPUT_BUFFER_SIZE;
        let mut real: Vec<f32> = (0..size)
            .map(|i| state.input_buffer[(start + i) % INPUT_BUFFER_SIZE])
            .collect();
        // ApplyWindow: Blackman, alpha 0.16.
        let alpha = 0.16f64;
        let (a0, a1, a2) = (0.5 * (1.0 - alpha), 0.5, 0.5 * alpha);
        for (i, sample) in real.iter_mut().enumerate() {
            let x = i as f64 / size as f64;
            let window = a0 - a1 * (2.0 * std::f64::consts::PI * x).cos() + a2 * (4.0 * std::f64::consts::PI * x).cos();
            *sample *= window as f32;
        }
        let mut imag = vec![0.0f32; size];
        if let Some((_, fft)) = state.fft.as_ref() {
            fft.Forward(&mut real, &mut imag);
        }
        let magnitude_scale = 1.0 / size as f64;
        let k = state.smoothing_time_constant.clamp(0.0, 1.0);
        let bins = size / 2;
        for i in 0..bins {
            // The packed Nyquist component is dropped (imag[0] = 0).
            let im = if i == 0 { 0.0 } else { imag[i] as f64 };
            let scalar = (real[i] as f64).hypot(im) * magnitude_scale;
            let previous = state.magnitude[i] as f64;
            let mut value = k * previous + (1.0 - k) * scalar;
            if !value.is_finite() {
                value = 0.0;
            }
            state.magnitude[i] = value as f32;
        }
    }

    /// GetFloatFrequencyData: the smoothed magnitudes in dB.
    pub fn FloatFrequencyData(&self, length: usize) -> Vec<f32> {
        let Ok(mut state) = self.state.lock() else {
            return Vec::new();
        };
        Self::Analyse(&mut state);
        let count = length.min(state.fft_size / 2);
        state.magnitude[..count].iter().map(|magnitude| LinearToDecibels(*magnitude)).collect()
    }

    /// GetByteFrequencyData: dB scaled over [minDecibels, maxDecibels].
    pub fn ByteFrequencyData(&self, length: usize) -> Vec<u8> {
        let Ok(mut state) = self.state.lock() else {
            return Vec::new();
        };
        Self::Analyse(&mut state);
        let count = length.min(state.fft_size / 2);
        let range = state.max_decibels - state.min_decibels;
        let scale = if range != 0.0 { 255.0 / range } else { 0.0 };
        state.magnitude[..count]
            .iter()
            .map(|magnitude| {
                let db = LinearToDecibels(*magnitude) as f64;
                let scaled = scale * (db - state.min_decibels);
                if scaled.is_nan() {
                    0
                } else {
                    scaled.clamp(0.0, 255.0) as u8
                }
            })
            .collect()
    }
}

/// AnalyserHandler::Process: the input passes through; its mono mix feeds
/// the analyser.
pub(crate) fn Process(shared: &AnalyserShared, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
    let input = &args.inputs[0];
    let output = &mut outputs[0];
    output.SetNumberOfChannels(input.NumberOfChannels());
    for channel in 0..input.NumberOfChannels() {
        output.ChannelMut(channel).copy_from_slice(input.Channel(channel));
    }
    let mut mono = AudioBus::new(1, RENDER_QUANTUM_FRAMES);
    mono.SumFrom(input, ChannelInterpretation::Speakers);
    shared.WriteInput(mono.Channel(0), args.frame + RENDER_QUANTUM_FRAMES as u64);
}
