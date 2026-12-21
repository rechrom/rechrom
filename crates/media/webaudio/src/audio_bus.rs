//! Blink platform/audio/audio_bus.cc: a multi-channel block of samples and
//! the up/down-mixing rules of AudioBus::SumFrom / CopyFrom
//! (audio_bus.cc SumFromByUpMixing / SumFromByDownMixing, the Web Audio
//! "speakers" layouts mono, stereo, quad and 5.1; any other pair of channel
//! counts, or the "discrete" interpretation, mixes channel by channel).

/// Blink's render quantum (audio_utilities::kRenderQuantumFrames).
pub const RENDER_QUANTUM_FRAMES: usize = 128;

/// AudioNode.channelCountMode (V8ChannelCountMode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelCountMode {
    Max,
    ClampedMax,
    Explicit,
}

impl ChannelCountMode {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "max" => Self::Max,
            "clamped-max" => Self::ClampedMax,
            "explicit" => Self::Explicit,
            _ => return None,
        })
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Max => "max",
            Self::ClampedMax => "clamped-max",
            Self::Explicit => "explicit",
        }
    }
}

/// AudioNode.channelInterpretation (AudioBus::ChannelInterpretation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelInterpretation {
    Speakers,
    Discrete,
}

impl ChannelInterpretation {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "speakers" => Self::Speakers,
            "discrete" => Self::Discrete,
            _ => return None,
        })
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Speakers => "speakers",
            Self::Discrete => "discrete",
        }
    }
}

const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// AudioBus: `channels` blocks of `length` frames.
#[derive(Clone, Debug)]
pub struct AudioBus {
    channels: Vec<Vec<f32>>,
    length: usize,
}

impl AudioBus {
    pub fn new(number_of_channels: usize, length: usize) -> Self {
        Self {
            channels: (0..number_of_channels).map(|_| vec![0.0; length]).collect(),
            length,
        }
    }
    pub fn NumberOfChannels(&self) -> usize {
        self.channels.len()
    }
    pub fn Length(&self) -> usize {
        self.length
    }
    pub fn Channel(&self, index: usize) -> &[f32] {
        &self.channels[index]
    }
    pub fn ChannelMut(&mut self, index: usize) -> &mut [f32] {
        &mut self.channels[index]
    }
    pub fn Channels(&self) -> &[Vec<f32>] {
        &self.channels
    }
    pub fn ChannelsMut(&mut self) -> &mut [Vec<f32>] {
        &mut self.channels
    }
    /// AudioNodeOutput::UpdateNumberOfChannels: the bus is reallocated
    /// (silent) when its channel count changes.
    pub fn SetNumberOfChannels(&mut self, number_of_channels: usize) {
        if self.channels.len() == number_of_channels {
            return;
        }
        let length = self.length;
        self.channels.resize_with(number_of_channels, || vec![0.0; length]);
        for channel in &mut self.channels {
            channel.iter_mut().for_each(|sample| *sample = 0.0);
        }
    }
    pub fn Zero(&mut self) {
        for channel in &mut self.channels {
            channel.iter_mut().for_each(|sample| *sample = 0.0);
        }
    }
    /// True when every sample is zero (AudioBus::IsSilent, computed).
    pub fn IsSilent(&self) -> bool {
        self.channels.iter().all(|channel| channel.iter().all(|sample| *sample == 0.0))
    }
    /// AudioBus::CopyFrom: this bus's channel count is kept; `source` is
    /// mixed into it.
    pub fn CopyFrom(&mut self, source: &AudioBus, interpretation: ChannelInterpretation) {
        self.Zero();
        self.SumFrom(source, interpretation);
    }

    /// AudioBus::SumFrom (audio_bus.cc): equal layouts add channel by
    /// channel; otherwise the speakers rules up- or down-mix, and
    /// "discrete" (or a non-speaker layout) adds the channels both have.
    pub fn SumFrom(&mut self, source: &AudioBus, interpretation: ChannelInterpretation) {
        let destination_channels = self.NumberOfChannels();
        let source_channels = source.NumberOfChannels();
        if destination_channels == source_channels {
            for (destination, source) in self.channels.iter_mut().zip(&source.channels) {
                Add(destination, source);
            }
            return;
        }
        let speakers = |count: usize| matches!(count, 1 | 2 | 4 | 6);
        if interpretation == ChannelInterpretation::Discrete
            || !speakers(destination_channels)
            || !speakers(source_channels)
        {
            self.DiscreteSumFrom(source);
            return;
        }
        if destination_channels > source_channels {
            self.SumFromByUpMixing(source);
        } else {
            self.SumFromByDownMixing(source);
        }
    }

    fn DiscreteSumFrom(&mut self, source: &AudioBus) {
        for (destination, source) in self.channels.iter_mut().zip(&source.channels) {
            Add(destination, source);
        }
    }

    // audio_bus.cc SumFromByUpMixing.
    fn SumFromByUpMixing(&mut self, source: &AudioBus) {
        let source_channels = source.NumberOfChannels();
        let destination_channels = self.NumberOfChannels();
        match (source_channels, destination_channels) {
            // Mono -> stereo / quad: both front channels.
            (1, 2) | (1, 4) => {
                Add(&mut self.channels[0], &source.channels[0]);
                Add(&mut self.channels[1], &source.channels[0]);
            }
            // Mono -> 5.1: the center channel.
            (1, 6) => Add(&mut self.channels[2], &source.channels[0]),
            // Stereo -> quad / 5.1: the front left and right.
            (2, 4) | (2, 6) => {
                Add(&mut self.channels[0], &source.channels[0]);
                Add(&mut self.channels[1], &source.channels[1]);
            }
            // Quad -> 5.1: front and surround pairs.
            (4, 6) => {
                Add(&mut self.channels[0], &source.channels[0]);
                Add(&mut self.channels[1], &source.channels[1]);
                Add(&mut self.channels[4], &source.channels[2]);
                Add(&mut self.channels[5], &source.channels[3]);
            }
            _ => self.DiscreteSumFrom(source),
        }
    }

    // audio_bus.cc SumFromByDownMixing.
    fn SumFromByDownMixing(&mut self, source: &AudioBus) {
        let source_channels = source.NumberOfChannels();
        let destination_channels = self.NumberOfChannels();
        let s = &source.channels;
        let length = self.length.min(source.length);
        match (source_channels, destination_channels) {
            (2, 1) => {
                let out = &mut self.channels[0];
                for i in 0..length {
                    out[i] += 0.5 * (s[0][i] + s[1][i]);
                }
            }
            (4, 1) => {
                let out = &mut self.channels[0];
                for i in 0..length {
                    out[i] += 0.25 * (s[0][i] + s[1][i] + s[2][i] + s[3][i]);
                }
            }
            (6, 1) => {
                let out = &mut self.channels[0];
                for i in 0..length {
                    out[i] += SQRT_HALF * (s[0][i] + s[1][i]) + s[2][i] + 0.5 * (s[4][i] + s[5][i]);
                }
            }
            (4, 2) => {
                for i in 0..length {
                    self.channels[0][i] += 0.5 * (s[0][i] + s[2][i]);
                    self.channels[1][i] += 0.5 * (s[1][i] + s[3][i]);
                }
            }
            (6, 2) => {
                for i in 0..length {
                    self.channels[0][i] += s[0][i] + SQRT_HALF * (s[2][i] + s[4][i]);
                    self.channels[1][i] += s[1][i] + SQRT_HALF * (s[2][i] + s[5][i]);
                }
            }
            (6, 4) => {
                for i in 0..length {
                    self.channels[0][i] += s[0][i] + SQRT_HALF * s[2][i];
                    self.channels[1][i] += s[1][i] + SQRT_HALF * s[2][i];
                    self.channels[2][i] += s[4][i];
                    self.channels[3][i] += s[5][i];
                }
            }
            _ => self.DiscreteSumFrom(source),
        }
    }
}

fn Add(destination: &mut [f32], source: &[f32]) {
    for (out, value) in destination.iter_mut().zip(source) {
        *out += *value;
    }
}

/// audio_utilities::DecibelsToLinear.
pub fn DecibelsToLinear(decibels: f32) -> f32 {
    10f32.powf(0.05 * decibels)
}

/// audio_utilities::LinearToDecibels.
pub fn LinearToDecibels(linear: f32) -> f32 {
    20.0 * linear.log10()
}

/// audio_utilities::DiscreteTimeConstantForSampleRate.
pub fn DiscreteTimeConstantForSampleRate(time_constant: f64, sample_rate: f64) -> f64 {
    1.0 - (-1.0 / (sample_rate * time_constant)).exp()
}

/// audio_utilities::TimeToSampleFrame with kRoundUp: the first frame at or
/// after `time`.
pub fn TimeToSampleFrameRoundUp(time: f64, sample_rate: f64) -> u64 {
    let frame = (time * sample_rate).ceil();
    if !frame.is_finite() || frame >= u64::MAX as f64 {
        return u64::MAX;
    }
    frame.max(0.0) as u64
}

/// audio_utilities::IsValidAudioBufferSampleRate (3 kHz - 768 kHz).
pub fn IsValidAudioBufferSampleRate(sample_rate: f32) -> bool {
    (3000.0..=768000.0).contains(&sample_rate)
}

/// BaseAudioContext::MaxNumberOfChannels.
pub const MAX_NUMBER_OF_CHANNELS: u32 = 32;
