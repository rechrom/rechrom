//! GainHandler, DelayHandler (platform/audio/delay.cc), BiquadFilterHandler
//! (platform/audio/biquad.cc), IIRFilterHandler (platform/audio/
//! iir_filter.cc) and WaveShaperHandler with its UpSampler / DownSampler
//! (platform/audio/up_sampler.cc, down_sampler.cc).

use std::sync::Arc;

use super::RenderArgs;
use crate::audio_bus::{AudioBus, RENDER_QUANTUM_FRAMES};

/// GainHandler::Process: each input channel times the (a-rate) gain.
pub(crate) fn ProcessGain(args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
    let input = &args.inputs[0];
    let output = &mut outputs[0];
    output.SetNumberOfChannels(input.NumberOfChannels());
    let gain = &args.params[0];
    for channel in 0..input.NumberOfChannels() {
        let source = input.Channel(channel);
        let destination = output.ChannelMut(channel);
        if gain.sample_accurate {
            for i in 0..RENDER_QUANTUM_FRAMES {
                destination[i] = source[i] * gain.values[i];
            }
        } else {
            let value = gain.Final();
            for i in 0..RENDER_QUANTUM_FRAMES {
                destination[i] = source[i] * value;
            }
        }
    }
}

/// platform/audio/delay.cc: one ring buffer per channel read with linear
/// interpolation at the (a-rate) delay time.
pub(crate) struct DelayKernel {
    max_delay_time: f64,
    buffers: Vec<Vec<f32>>,
    write_index: usize,
    buffer_length: usize,
}

impl DelayKernel {
    pub fn new(max_delay_time: f64, sample_rate: f32) -> Self {
        // Delay::BufferLengthForDelay: room for the maximum delay plus one
        // quantum.
        let buffer_length = (max_delay_time * sample_rate as f64).ceil() as usize + RENDER_QUANTUM_FRAMES + 1;
        Self {
            max_delay_time,
            buffers: Vec::new(),
            write_index: 0,
            buffer_length,
        }
    }

    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let input = &args.inputs[0];
        let channels = input.NumberOfChannels();
        let output = &mut outputs[0];
        output.SetNumberOfChannels(channels);
        if self.buffers.len() != channels {
            self.buffers = vec![vec![0.0; self.buffer_length]; channels];
        }
        let sample_rate = args.sample_rate as f64;
        let delay = &args.params[0];
        let length = self.buffer_length;
        for channel in 0..channels {
            let buffer = &mut self.buffers[channel];
            let source = input.Channel(channel);
            let destination = output.ChannelMut(channel);
            let mut write_index = self.write_index;
            for i in 0..RENDER_QUANTUM_FRAMES {
                let value = if delay.sample_accurate { delay.values[i] } else { delay.Final() };
                let delay_time = (value as f64).clamp(0.0, self.max_delay_time);
                buffer[write_index] = source[i];
                let delay_frames = delay_time * sample_rate;
                let mut read_position = write_index as f64 - delay_frames;
                if read_position < 0.0 {
                    read_position += length as f64;
                }
                let read_index1 = read_position as usize % length;
                let read_index2 = (read_index1 + 1) % length;
                let fraction = (read_position - read_position.floor()) as f32;
                let sample1 = buffer[read_index1];
                let sample2 = buffer[read_index2];
                destination[i] = sample1 + fraction * (sample2 - sample1);
                write_index = (write_index + 1) % length;
            }
        }
        self.write_index = (self.write_index + RENDER_QUANTUM_FRAMES) % length;
    }
}

/// BiquadFilterType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiquadFilterType {
    Lowpass,
    Highpass,
    Bandpass,
    Lowshelf,
    Highshelf,
    Peaking,
    Notch,
    Allpass,
}

impl BiquadFilterType {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "lowpass" => Self::Lowpass,
            "highpass" => Self::Highpass,
            "bandpass" => Self::Bandpass,
            "lowshelf" => Self::Lowshelf,
            "highshelf" => Self::Highshelf,
            "peaking" => Self::Peaking,
            "notch" => Self::Notch,
            "allpass" => Self::Allpass,
            _ => return None,
        })
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Lowpass => "lowpass",
            Self::Highpass => "highpass",
            Self::Bandpass => "bandpass",
            Self::Lowshelf => "lowshelf",
            Self::Highshelf => "highshelf",
            Self::Peaking => "peaking",
            Self::Notch => "notch",
            Self::Allpass => "allpass",
        }
    }
}

/// Normalized biquad coefficients (b0, b1, b2, a1, a2).
#[derive(Clone, Copy, Debug)]
pub struct BiquadCoefficients {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

fn Normalized(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> BiquadCoefficients {
    let inverse = 1.0 / a0;
    BiquadCoefficients {
        b0: b0 * inverse,
        b1: b1 * inverse,
        b2: b2 * inverse,
        a1: a1 * inverse,
        a2: a2 * inverse,
    }
}

/// BiquadFilterHandler / BiquadDSPKernel::UpdateCoefficients: the filter
/// of `kind` at `frequency` Hz (detuned by `detune` cents), quality `q`
/// and `gain` dB (biquad.cc Set*Params).
pub fn BiquadCoefficientsFor(kind: BiquadFilterType, sample_rate: f32, frequency: f32, detune: f32, q: f32, gain: f32) -> BiquadCoefficients {
    let nyquist = 0.5 * sample_rate as f64;
    let mut normalized = frequency as f64 / nyquist;
    if detune != 0.0 {
        normalized *= 2f64.powf(detune as f64 / 1200.0);
    }
    let q = q as f64;
    let gain = gain as f64;
    let pi = std::f64::consts::PI;
    match kind {
        BiquadFilterType::Lowpass | BiquadFilterType::Highpass => {
            let cutoff = normalized.clamp(0.0, 1.0);
            let lowpass = kind == BiquadFilterType::Lowpass;
            if cutoff == 1.0 {
                if lowpass {
                    Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                } else {
                    Normalized(0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                }
            } else if cutoff > 0.0 {
                let resonance = 10f64.powf(q / 20.0);
                let theta = pi * cutoff;
                let alpha = theta.sin() / (2.0 * resonance);
                let cosw = theta.cos();
                if lowpass {
                    let beta = (1.0 - cosw) / 2.0;
                    Normalized(beta, 2.0 * beta, beta, 1.0 + alpha, -2.0 * cosw, 1.0 - alpha)
                } else {
                    let beta = (1.0 + cosw) / 2.0;
                    Normalized(beta, -2.0 * beta, beta, 1.0 + alpha, -2.0 * cosw, 1.0 - alpha)
                }
            } else if lowpass {
                Normalized(0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            } else {
                Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            }
        }
        BiquadFilterType::Lowshelf | BiquadFilterType::Highshelf => {
            let frequency = normalized.clamp(0.0, 1.0);
            let a = 10f64.powf(gain / 40.0);
            let low = kind == BiquadFilterType::Lowshelf;
            if frequency == 1.0 {
                if low {
                    Normalized(a * a, 0.0, 0.0, 1.0, 0.0, 0.0)
                } else {
                    Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                }
            } else if frequency > 0.0 {
                let w0 = pi * frequency;
                let s = 1.0;
                let alpha = 0.5 * w0.sin() * ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt();
                let k = w0.cos();
                let k2 = 2.0 * a.sqrt() * alpha;
                let (ap, am) = (a + 1.0, a - 1.0);
                if low {
                    Normalized(
                        a * (ap - am * k + k2),
                        2.0 * a * (am - ap * k),
                        a * (ap - am * k - k2),
                        ap + am * k + k2,
                        -2.0 * (am + ap * k),
                        ap + am * k - k2,
                    )
                } else {
                    Normalized(
                        a * (ap + am * k + k2),
                        -2.0 * a * (am + ap * k),
                        a * (ap + am * k - k2),
                        ap - am * k + k2,
                        2.0 * (am - ap * k),
                        ap - am * k - k2,
                    )
                }
            } else if low {
                Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            } else {
                Normalized(a * a, 0.0, 0.0, 1.0, 0.0, 0.0)
            }
        }
        BiquadFilterType::Peaking => {
            let frequency = normalized.clamp(0.0, 1.0);
            let q = q.max(0.0);
            let a = 10f64.powf(gain / 40.0);
            if frequency > 0.0 && frequency < 1.0 {
                if q > 0.0 {
                    let w0 = pi * frequency;
                    let alpha = w0.sin() / (2.0 * q);
                    let k = w0.cos();
                    Normalized(1.0 + alpha * a, -2.0 * k, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * k, 1.0 - alpha / a)
                } else {
                    Normalized(a * a, 0.0, 0.0, 1.0, 0.0, 0.0)
                }
            } else {
                Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            }
        }
        BiquadFilterType::Allpass | BiquadFilterType::Notch => {
            let frequency = normalized.clamp(0.0, 1.0);
            let q = q.max(0.0);
            let allpass = kind == BiquadFilterType::Allpass;
            if frequency > 0.0 && frequency < 1.0 {
                if q > 0.0 {
                    let w0 = pi * frequency;
                    let alpha = w0.sin() / (2.0 * q);
                    let k = w0.cos();
                    if allpass {
                        Normalized(1.0 - alpha, -2.0 * k, 1.0 + alpha, 1.0 + alpha, -2.0 * k, 1.0 - alpha)
                    } else {
                        Normalized(1.0, -2.0 * k, 1.0, 1.0 + alpha, -2.0 * k, 1.0 - alpha)
                    }
                } else if allpass {
                    Normalized(-1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                } else {
                    Normalized(0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                }
            } else {
                Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            }
        }
        BiquadFilterType::Bandpass => {
            let frequency = normalized.max(0.0);
            let q = q.max(0.0);
            if frequency > 0.0 && frequency < 1.0 {
                let w0 = pi * frequency;
                if q > 0.0 {
                    let alpha = w0.sin() / (2.0 * q);
                    let k = w0.cos();
                    Normalized(alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * k, 1.0 - alpha)
                } else {
                    Normalized(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
                }
            } else {
                Normalized(0.0, 0.0, 0.0, 1.0, 0.0, 0.0)
            }
        }
    }
}

/// Biquad::GetFrequencyResponse: magnitude and phase at each frequency
/// (Hz); NaN outside [0, nyquist].
pub fn BiquadFrequencyResponse(coefficients: &BiquadCoefficients, sample_rate: f32, frequencies: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let nyquist = sample_rate as f64 / 2.0;
    let mut magnitude = Vec::with_capacity(frequencies.len());
    let mut phase = Vec::with_capacity(frequencies.len());
    let c = coefficients;
    for &frequency in frequencies {
        let normalized = frequency as f64 / nyquist;
        if !(0.0..=1.0).contains(&normalized) {
            magnitude.push(f32::NAN);
            phase.push(f32::NAN);
            continue;
        }
        let omega = -std::f64::consts::PI * normalized;
        let z = (omega.cos(), omega.sin());
        // numerator = b0 + (b1 + b2 z) z, denominator = 1 + (a1 + a2 z) z.
        let numerator = ComplexAdd((c.b0, 0.0), ComplexMul(ComplexAdd((c.b1, 0.0), ComplexScale(z, c.b2)), z));
        let denominator = ComplexAdd((1.0, 0.0), ComplexMul(ComplexAdd((c.a1, 0.0), ComplexScale(z, c.a2)), z));
        let response = ComplexDiv(numerator, denominator);
        magnitude.push(response.0.hypot(response.1) as f32);
        phase.push(response.1.atan2(response.0) as f32);
    }
    (magnitude, phase)
}

type Complex = (f64, f64);
fn ComplexAdd(a: Complex, b: Complex) -> Complex {
    (a.0 + b.0, a.1 + b.1)
}
fn ComplexMul(a: Complex, b: Complex) -> Complex {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn ComplexScale(a: Complex, scale: f64) -> Complex {
    (a.0 * scale, a.1 * scale)
}
fn ComplexDiv(a: Complex, b: Complex) -> Complex {
    let denominator = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / denominator, (a.1 * b.0 - a.0 * b.1) / denominator)
}

/// BiquadFilterHandler's kernels: one Biquad state per channel.
pub(crate) struct BiquadKernel {
    pub kind: BiquadFilterType,
    state: Vec<[f64; 4]>,
}

impl Default for BiquadKernel {
    fn default() -> Self {
        Self {
            kind: BiquadFilterType::Lowpass,
            state: Vec::new(),
        }
    }
}

impl BiquadKernel {
    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let input = &args.inputs[0];
        let channels = input.NumberOfChannels();
        let output = &mut outputs[0];
        output.SetNumberOfChannels(channels);
        self.state.resize(channels, [0.0; 4]);
        let [frequency, detune, q, gain] = [&args.params[0], &args.params[1], &args.params[2], &args.params[3]];
        let sample_accurate = frequency.sample_accurate || detune.sample_accurate || q.sample_accurate || gain.sample_accurate;
        let fixed = BiquadCoefficientsFor(self.kind, args.sample_rate, frequency.Final(), detune.Final(), q.Final(), gain.Final());
        let mut per_sample = Vec::new();
        if sample_accurate {
            per_sample = (0..RENDER_QUANTUM_FRAMES)
                .map(|i| {
                    BiquadCoefficientsFor(self.kind, args.sample_rate, frequency.values[i], detune.values[i], q.values[i], gain.values[i])
                })
                .collect();
        }
        for channel in 0..channels {
            let source = input.Channel(channel);
            let destination = output.ChannelMut(channel);
            let [mut x1, mut x2, mut y1, mut y2] = self.state[channel];
            for i in 0..RENDER_QUANTUM_FRAMES {
                let c = if sample_accurate { &per_sample[i] } else { &fixed };
                let x = source[i] as f64;
                let y = c.b0 * x + c.b1 * x1 + c.b2 * x2 - c.a1 * y1 - c.a2 * y2;
                destination[i] = y as f32;
                x2 = x1;
                x1 = x;
                y2 = y1;
                y1 = FlushDenormal(y);
            }
            self.state[channel] = [x1, x2, y1, y2];
        }
    }
}

fn FlushDenormal(value: f64) -> f64 {
    if value.abs() < 1e-30 {
        0.0
    } else {
        value
    }
}

/// platform/audio/iir_filter.cc: direct-form I with the feedback
/// normalized by feedback[0].
pub(crate) struct IIRKernel {
    feedforward: Vec<f64>,
    feedback: Vec<f64>,
    state: Vec<(Vec<f64>, Vec<f64>, usize)>,
}

/// IIRFilter::kBufferLength.
const IIR_BUFFER_LENGTH: usize = 32;

impl IIRKernel {
    pub fn new(feedforward: &[f64], feedback: &[f64]) -> Self {
        let a0 = feedback.first().copied().unwrap_or(1.0);
        Self {
            feedforward: feedforward.iter().map(|b| b / a0).collect(),
            feedback: feedback.iter().map(|a| a / a0).collect(),
            state: Vec::new(),
        }
    }

    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let input = &args.inputs[0];
        let channels = input.NumberOfChannels();
        let output = &mut outputs[0];
        output.SetNumberOfChannels(channels);
        self.state
            .resize_with(channels, || (vec![0.0; IIR_BUFFER_LENGTH], vec![0.0; IIR_BUFFER_LENGTH], 0));
        let mask = IIR_BUFFER_LENGTH - 1;
        for channel in 0..channels {
            let source = input.Channel(channel);
            let destination = output.ChannelMut(channel);
            let (x_buffer, y_buffer, index) = &mut self.state[channel];
            for i in 0..RENDER_QUANTUM_FRAMES {
                let x = source[i] as f64;
                let mut y = self.feedforward.first().copied().unwrap_or(0.0) * x;
                for k in 1..self.feedforward.len() {
                    y += self.feedforward[k] * x_buffer[(*index + IIR_BUFFER_LENGTH - k) & mask];
                }
                for k in 1..self.feedback.len() {
                    y -= self.feedback[k] * y_buffer[(*index + IIR_BUFFER_LENGTH - k) & mask];
                }
                x_buffer[*index] = x;
                y_buffer[*index] = y;
                *index = (*index + 1) & mask;
                destination[i] = y as f32;
            }
        }
    }
}

/// IIRFilter::GetFrequencyResponse over (normalized) coefficients.
pub fn IIRFrequencyResponse(feedforward: &[f64], feedback: &[f64], sample_rate: f32, frequencies: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let nyquist = sample_rate as f64 / 2.0;
    let mut magnitude = Vec::with_capacity(frequencies.len());
    let mut phase = Vec::with_capacity(frequencies.len());
    let evaluate = |coefficients: &[f64], z: Complex| -> Complex {
        // sum c[k] z^k (Horner, z = e^{-i omega}).
        let mut result = (0.0, 0.0);
        for c in coefficients.iter().rev() {
            result = ComplexAdd(ComplexMul(result, z), (*c, 0.0));
        }
        result
    };
    for &frequency in frequencies {
        let normalized = frequency as f64 / nyquist;
        if !(0.0..=1.0).contains(&normalized) {
            magnitude.push(f32::NAN);
            phase.push(f32::NAN);
            continue;
        }
        let omega = -std::f64::consts::PI * normalized;
        let z = (omega.cos(), omega.sin());
        let response = ComplexDiv(evaluate(feedforward, z), evaluate(feedback, z));
        magnitude.push(response.0.hypot(response.1) as f32);
        phase.push(response.1.atan2(response.0) as f32);
    }
    (magnitude, phase)
}

/// WaveShaperNode.oversample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverSampleType {
    None,
    X2,
    X4,
}

impl OverSampleType {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "none" => Self::None,
            "2x" => Self::X2,
            "4x" => Self::X4,
            _ => return None,
        })
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::X2 => "2x",
            Self::X4 => "4x",
        }
    }
}

// The windowed-sinc kernels of up_sampler.cc MakeKernel (128 taps, half a
// sample offset) and down_sampler.cc MakeReducedKernel (the odd taps of a
// 256-tap half-band filter).
fn UpSamplerKernel() -> Vec<f32> {
    let n = 128;
    let (alpha, half_size, subsample_offset) = (0.16f64, 64i32, -0.5f64);
    let (a0, a1, a2) = (0.5 * (1.0 - alpha), 0.5, 0.5 * alpha);
    let pi = std::f64::consts::PI;
    (0..n)
        .map(|i| {
            let s = pi * (i as f64 - half_size as f64 - subsample_offset);
            let sinc = if s == 0.0 { 1.0 } else { s.sin() / s };
            let x = (i as f64 - subsample_offset) / n as f64;
            let window = a0 - a1 * (2.0 * pi * x).cos() + a2 * (4.0 * pi * x).cos();
            (sinc * window) as f32
        })
        .collect()
}

fn DownSamplerKernel() -> Vec<f32> {
    let n = 256i32;
    let (alpha, half_size, scale) = (0.16f64, n / 2, 0.5f64);
    let (a0, a1, a2) = (0.5 * (1.0 - alpha), 0.5, 0.5 * alpha);
    let pi = std::f64::consts::PI;
    let mut kernel = vec![0.0f32; (n / 2) as usize];
    let mut i = 1;
    while i < n {
        let s = scale * pi * (i - half_size) as f64;
        let mut sinc = if s == 0.0 { 1.0 } else { s.sin() / s };
        sinc *= scale;
        let x = i as f64 / n as f64;
        let window = a0 - a1 * (2.0 * pi * x).cos() + a2 * (4.0 * pi * x).cos();
        kernel[((i - 1) / 2) as usize] = (sinc * window) as f32;
        i += 2;
    }
    kernel
}

/// DirectConvolver: y[n] = sum_k kernel[k] x[n - k] with the history kept
/// across blocks.
struct DirectConvolver {
    kernel: Vec<f32>,
    history: Vec<f32>,
}

impl DirectConvolver {
    fn new(kernel: Vec<f32>) -> Self {
        let history = vec![0.0; kernel.len()];
        Self { kernel, history }
    }
    fn Process(&mut self, source: &[f32], destination: &mut [f32]) {
        let k = self.kernel.len();
        let mut buffer = Vec::with_capacity(k + source.len());
        buffer.extend_from_slice(&self.history);
        buffer.extend_from_slice(source);
        for (i, out) in destination.iter_mut().enumerate().take(source.len()) {
            let mut sum = 0.0f32;
            let newest = k + i;
            for (j, tap) in self.kernel.iter().enumerate() {
                sum += tap * buffer[newest - j];
            }
            *out = sum;
        }
        let total = buffer.len();
        self.history.copy_from_slice(&buffer[total - k..]);
    }
}

/// UpSampler: 2x, the even samples the delayed input, the odd samples the
/// half-sample interpolation.
struct UpSampler {
    convolver: DirectConvolver,
    input_buffer: Vec<f32>,
}

impl UpSampler {
    fn new(block: usize) -> Self {
        Self {
            convolver: DirectConvolver::new(UpSamplerKernel()),
            input_buffer: vec![0.0; 64 + block],
        }
    }
    fn Process(&mut self, source: &[f32], destination: &mut [f32]) {
        let n = source.len();
        let half_kernel = 64;
        self.input_buffer[half_kernel..half_kernel + n].copy_from_slice(source);
        for i in 0..n {
            destination[i * 2] = self.input_buffer[i];
        }
        let mut odd = vec![0.0; n];
        self.convolver.Process(source, &mut odd);
        for i in 0..n {
            destination[i * 2 + 1] = odd[i];
        }
        self.input_buffer.copy_within(n..n + half_kernel, 0);
    }
}

/// DownSampler: half-band low-pass and decimation by 2.
struct DownSampler {
    convolver: DirectConvolver,
    input_buffer: Vec<f32>,
}

impl DownSampler {
    fn new(block: usize) -> Self {
        Self {
            convolver: DirectConvolver::new(DownSamplerKernel()),
            input_buffer: vec![0.0; 128 + block],
        }
    }
    fn Process(&mut self, source: &[f32], destination: &mut [f32]) {
        let n = source.len();
        let half = n / 2;
        let half_kernel = 128;
        self.input_buffer[half_kernel..half_kernel + n].copy_from_slice(source);
        let mut odd = vec![0.0; half];
        for i in 0..half {
            odd[i] = self.input_buffer[half_kernel - 1 + i * 2];
        }
        self.convolver.Process(&odd, &mut destination[..half]);
        for i in 0..half {
            destination[i] += 0.5 * self.input_buffer[i * 2];
        }
        self.input_buffer.copy_within(n..n + half_kernel, 0);
    }
}

/// One channel's oversampling chain (WaveShaperDSPKernel).
struct ShaperChannel {
    up1: UpSampler,
    down1: DownSampler,
    up2: UpSampler,
    down2: DownSampler,
}

impl ShaperChannel {
    fn new() -> Self {
        Self {
            up1: UpSampler::new(RENDER_QUANTUM_FRAMES),
            down1: DownSampler::new(RENDER_QUANTUM_FRAMES * 2),
            up2: UpSampler::new(RENDER_QUANTUM_FRAMES * 2),
            down2: DownSampler::new(RENDER_QUANTUM_FRAMES * 4),
        }
    }
}

/// WaveShaperHandler.
pub(crate) struct WaveShaperKernel {
    pub curve: Option<Arc<[f32]>>,
    oversample: OverSampleType,
    channels: Vec<ShaperChannel>,
}

impl Default for WaveShaperKernel {
    fn default() -> Self {
        Self {
            curve: None,
            oversample: OverSampleType::None,
            channels: Vec::new(),
        }
    }
}

/// WaveShaperDSPKernel::WaveShaperCurveValue: the curve read with linear
/// interpolation over [-1, 1].
fn ShapeSample(curve: &[f32], input: f32) -> f32 {
    let length = curve.len();
    if length == 0 {
        return input;
    }
    let virtual_index = 0.5 * (input as f64 + 1.0) * (length - 1) as f64;
    if !(virtual_index > 0.0) {
        return curve[0];
    }
    if virtual_index >= (length - 1) as f64 {
        return curve[length - 1];
    }
    let index = virtual_index.floor() as usize;
    let fraction = (virtual_index - index as f64) as f32;
    let next = (index + 1).min(length - 1);
    (1.0 - fraction) * curve[index] + fraction * curve[next]
}

impl WaveShaperKernel {
    pub fn SetOversample(&mut self, oversample: OverSampleType) {
        if oversample != self.oversample {
            self.oversample = oversample;
            self.channels.clear();
        }
    }

    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let input = &args.inputs[0];
        let channels = input.NumberOfChannels();
        let output = &mut outputs[0];
        output.SetNumberOfChannels(channels);
        let Some(curve) = self.curve.clone() else {
            // No curve: the input passes through.
            for channel in 0..channels {
                output.ChannelMut(channel).copy_from_slice(input.Channel(channel));
            }
            return;
        };
        while self.channels.len() < channels {
            self.channels.push(ShaperChannel::new());
        }
        let n = RENDER_QUANTUM_FRAMES;
        for channel in 0..channels {
            let source = input.Channel(channel);
            let destination = output.ChannelMut(channel);
            match self.oversample {
                OverSampleType::None => {
                    for i in 0..n {
                        destination[i] = ShapeSample(&curve, source[i]);
                    }
                }
                OverSampleType::X2 => {
                    let chain = &mut self.channels[channel];
                    let mut up = vec![0.0; n * 2];
                    chain.up1.Process(source, &mut up);
                    for sample in &mut up {
                        *sample = ShapeSample(&curve, *sample);
                    }
                    chain.down1.Process(&up, destination);
                }
                OverSampleType::X4 => {
                    let chain = &mut self.channels[channel];
                    let mut up2 = vec![0.0; n * 2];
                    chain.up1.Process(source, &mut up2);
                    let mut up4 = vec![0.0; n * 4];
                    chain.up2.Process(&up2, &mut up4);
                    for sample in &mut up4 {
                        *sample = ShapeSample(&curve, *sample);
                    }
                    let mut down2 = vec![0.0; n * 2];
                    chain.down2.Process(&up4, &mut down2);
                    chain.down1.Process(&down2, destination);
                }
            }
        }
    }
}
