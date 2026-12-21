//! The AudioHandler of each AudioNode (Blink modules/webaudio/*_handler.cc)
//! as one render-thread kernel per node: its inputs and outputs, its
//! AudioParams and the DSP its Process runs for each render quantum.

pub(crate) mod analyser;
pub(crate) mod convolver;
pub(crate) mod dynamics;
pub(crate) mod filters;
pub(crate) mod routing;
pub(crate) mod sources;
pub(crate) mod spatial;

use std::sync::Arc;

use crate::audio_bus::{AudioBus, ChannelCountMode, ChannelInterpretation};
use crate::graph::RenderParam;
use crate::param::{AutomationRate, ParamDescriptor, MOST_POSITIVE_FLOAT};
use crate::periodic_wave::OscillatorType;

pub use analyser::AnalyserShared;
pub use filters::{BiquadFilterType, OverSampleType};
pub use spatial::{DistanceModel, PanningModel};

/// The AudioNode classes (one AudioHandler subclass each).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Destination,
    /// AudioListener's AudioParams (AudioListenerHandler), pulled before the
    /// PannerNodes that read them.
    Listener,
    Gain,
    Delay,
    BiquadFilter,
    IIRFilter,
    Oscillator,
    AudioBufferSource,
    ConstantSource,
    StereoPanner,
    Panner,
    ChannelSplitter,
    ChannelMerger,
    DynamicsCompressor,
    WaveShaper,
    Convolver,
    Analyser,
    ScriptProcessor,
    MediaStreamDestination,
    /// MediaElementAudioSourceNode (MediaElementAudioSourceHandler).
    MediaElementSource,
}

impl NodeKind {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "gain" => Self::Gain,
            "delay" => Self::Delay,
            "biquad" => Self::BiquadFilter,
            "iir" => Self::IIRFilter,
            "oscillator" => Self::Oscillator,
            "buffer-source" => Self::AudioBufferSource,
            "constant-source" => Self::ConstantSource,
            "stereo-panner" => Self::StereoPanner,
            "panner" => Self::Panner,
            "splitter" => Self::ChannelSplitter,
            "merger" => Self::ChannelMerger,
            "compressor" => Self::DynamicsCompressor,
            "wave-shaper" => Self::WaveShaper,
            "convolver" => Self::Convolver,
            "analyser" => Self::Analyser,
            "script-processor" => Self::ScriptProcessor,
            "media-stream-destination" => Self::MediaStreamDestination,
            "media-element-source" => Self::MediaElementSource,
            _ => return None,
        })
    }

    /// AudioScheduledSourceNode subclasses (start / stop / onended).
    pub fn IsScheduledSource(self) -> bool {
        matches!(self, Self::Oscillator | Self::AudioBufferSource | Self::ConstantSource)
    }

    /// Nodes the context pulls even when nothing pulls them
    /// (DeferredTaskHandler's automatic pull nodes: AnalyserNode and
    /// ScriptProcessorNode with unconnected outputs).
    pub fn IsAutomaticPull(self) -> bool {
        matches!(self, Self::Analyser | Self::ScriptProcessor | Self::MediaStreamDestination)
    }

    /// The node's AudioParams, in the order the bindings expose them.
    pub fn Params(self, sample_rate: f32) -> Vec<ParamDescriptor> {
        let nyquist = sample_rate / 2.0;
        use AutomationRate::{ARate, KRate};
        let max = MOST_POSITIVE_FLOAT;
        match self {
            Self::Gain => vec![ParamDescriptor::new("gain", 1.0, -max, max, ARate)],
            // DelayNode's maxValue is its maxDelayTime (set at creation).
            Self::Delay => vec![ParamDescriptor::new("delayTime", 0.0, 0.0, 1.0, ARate)],
            Self::BiquadFilter => {
                let gain_max = 40.0 * max.log10();
                vec![
                    ParamDescriptor::new("frequency", 350.0, 0.0, nyquist, ARate),
                    ParamDescriptor::new("detune", 0.0, -1200.0 * max.log2(), 1200.0 * max.log2(), ARate),
                    ParamDescriptor::new("Q", 1.0, -max, max, ARate),
                    ParamDescriptor::new("gain", 0.0, -max, gain_max, ARate),
                ]
            }
            Self::Oscillator => vec![
                ParamDescriptor::new("frequency", 440.0, -nyquist, nyquist, ARate),
                ParamDescriptor::new("detune", 0.0, -1200.0 * max.log2(), 1200.0 * max.log2(), ARate),
            ],
            Self::AudioBufferSource => vec![
                ParamDescriptor::new("playbackRate", 1.0, -max, max, KRate).Fixed(),
                ParamDescriptor::new("detune", 0.0, -max, max, KRate).Fixed(),
            ],
            Self::ConstantSource => vec![ParamDescriptor::new("offset", 1.0, -max, max, ARate)],
            Self::StereoPanner => vec![ParamDescriptor::new("pan", 0.0, -1.0, 1.0, ARate)],
            Self::Panner => vec![
                ParamDescriptor::new("positionX", 0.0, -max, max, ARate),
                ParamDescriptor::new("positionY", 0.0, -max, max, ARate),
                ParamDescriptor::new("positionZ", 0.0, -max, max, ARate),
                ParamDescriptor::new("orientationX", 1.0, -max, max, ARate),
                ParamDescriptor::new("orientationY", 0.0, -max, max, ARate),
                ParamDescriptor::new("orientationZ", 0.0, -max, max, ARate),
            ],
            Self::Listener => vec![
                ParamDescriptor::new("positionX", 0.0, -max, max, ARate),
                ParamDescriptor::new("positionY", 0.0, -max, max, ARate),
                ParamDescriptor::new("positionZ", 0.0, -max, max, ARate),
                ParamDescriptor::new("forwardX", 0.0, -max, max, ARate),
                ParamDescriptor::new("forwardY", 0.0, -max, max, ARate),
                ParamDescriptor::new("forwardZ", -1.0, -max, max, ARate),
                ParamDescriptor::new("upX", 0.0, -max, max, ARate),
                ParamDescriptor::new("upY", 1.0, -max, max, ARate),
                ParamDescriptor::new("upZ", 0.0, -max, max, ARate),
            ],
            Self::DynamicsCompressor => vec![
                ParamDescriptor::new("threshold", -24.0, -100.0, 0.0, KRate).Fixed(),
                ParamDescriptor::new("knee", 30.0, 0.0, 40.0, KRate).Fixed(),
                ParamDescriptor::new("ratio", 12.0, 1.0, 20.0, KRate).Fixed(),
                ParamDescriptor::new("attack", 0.003, 0.0, 1.0, KRate).Fixed(),
                ParamDescriptor::new("release", 0.25, 0.0, 1.0, KRate).Fixed(),
            ],
            _ => Vec::new(),
        }
    }
}

/// Construction values of a node (the *Options dictionaries after the
/// bindings validated them).
#[derive(Clone, Debug)]
pub struct NodeOptions {
    pub kind: NodeKind,
    pub channel_count: Option<u32>,
    pub channel_count_mode: Option<ChannelCountMode>,
    pub channel_interpretation: Option<ChannelInterpretation>,
    /// DelayOptions.maxDelayTime.
    pub max_delay_time: f64,
    /// ChannelSplitterOptions.numberOfOutputs / ChannelMergerOptions
    /// .numberOfInputs.
    pub number_of_ports: u32,
    /// IIRFilterOptions.
    pub feedforward: Vec<f64>,
    pub feedback: Vec<f64>,
    /// createScriptProcessor's bufferSize and channel counts.
    pub buffer_size: u32,
    pub script_inputs: u32,
    pub script_outputs: u32,
    /// MediaElementAudioSourceOptions.mediaElement's audio source provider
    /// (HTMLMediaElement::GetAudioSourceProvider).
    pub media_element: Option<MediaElementSource>,
}

/// A media element's audio source provider as a node option.
#[derive(Clone)]
pub struct MediaElementSource(pub Arc<dyn crate::platform::MediaElementAudioSourceProvider>);

impl std::fmt::Debug for MediaElementSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MediaElementSource")
    }
}

impl NodeOptions {
    pub fn new(kind: NodeKind) -> Self {
        Self {
            kind,
            channel_count: None,
            channel_count_mode: None,
            channel_interpretation: None,
            max_delay_time: 1.0,
            number_of_ports: 6,
            feedforward: Vec::new(),
            feedback: Vec::new(),
            buffer_size: 0,
            script_inputs: 2,
            script_outputs: 2,
            media_element: None,
        }
    }
}

/// The decoded contents of an AudioBuffer as a source or convolver
/// acquires them ("acquire the content").
#[derive(Debug)]
pub struct AudioBufferData {
    pub sample_rate: f32,
    pub length: usize,
    pub channels: Vec<Vec<f32>>,
}

impl AudioBufferData {
    pub fn Duration(&self) -> f64 {
        self.length as f64 / self.sample_rate as f64
    }
}

/// A PeriodicWave's coefficients (createPeriodicWave).
#[derive(Debug)]
pub struct PeriodicWaveData {
    pub real: Vec<f32>,
    pub imag: Vec<f32>,
    pub disable_normalization: bool,
}

/// A node attribute or setter the bindings changed (each applied by the
/// handler's own setter on the render side).
#[derive(Clone, Debug)]
pub enum NodeProperty {
    OscillatorType(OscillatorType),
    PeriodicWave(Arc<PeriodicWaveData>),
    Buffer(Option<Arc<AudioBufferData>>),
    Loop(bool),
    LoopStart(f64),
    LoopEnd(f64),
    BiquadType(BiquadFilterType),
    Curve(Option<Arc<[f32]>>),
    Oversample(OverSampleType),
    ConvolverBuffer(Option<Arc<AudioBufferData>>),
    Normalize(bool),
    PanningModel(PanningModel),
    DistanceModel(DistanceModel),
    RefDistance(f64),
    MaxDistance(f64),
    RolloffFactor(f64),
    ConeInnerAngle(f64),
    ConeOuterAngle(f64),
    ConeOuterGain(f64),
}

/// State a node shares between its control-thread object and its kernel
/// (AnalyserNode's RealtimeAnalyser buffers, DynamicsCompressorNode's
/// `reduction`).
#[derive(Clone, Default)]
pub struct NodeSharedState {
    pub analyser: Option<Arc<AnalyserShared>>,
    pub reduction: Option<Arc<std::sync::atomic::AtomicU32>>,
}

/// A source's AudioScheduledSourceNode::start / stop on the render side.
#[derive(Clone, Copy, Debug)]
pub enum ScheduleCall {
    Start { when: f64, offset: f64, duration: Option<f64>, has_offset: bool },
    Stop { when: f64 },
}

/// What a kernel reads while processing one quantum.
pub(crate) struct RenderArgs<'a> {
    pub sample_rate: f32,
    /// The first frame of this quantum (BaseAudioContext::CurrentSampleFrame).
    pub frame: u64,
    pub inputs: &'a [AudioBus],
    pub params: &'a [RenderParam],
    /// The AudioListener's params, for PannerNode.
    pub listener: Option<&'a [RenderParam]>,
    /// Set by a scheduled source when it finished this quantum
    /// (AudioScheduledSourceHandler::Finish posts NotifyEnded).
    pub finished: bool,
}

/// The kernel of every node class.
pub(crate) enum Kernel {
    Destination,
    Listener,
    Gain,
    Delay(filters::DelayKernel),
    Biquad(filters::BiquadKernel),
    IIR(filters::IIRKernel),
    WaveShaper(filters::WaveShaperKernel),
    Oscillator(sources::OscillatorKernel),
    BufferSource(sources::BufferSourceKernel),
    ConstantSource(sources::ConstantSourceKernel),
    StereoPanner,
    Panner(spatial::PannerKernel),
    Splitter,
    Merger,
    Compressor(dynamics::DynamicsCompressorKernel),
    Convolver(convolver::ConvolverKernel),
    Analyser(Arc<AnalyserShared>),
    ScriptProcessor(u32),
    MediaStreamDestination,
    MediaElementSource(Option<Arc<dyn crate::platform::MediaElementAudioSourceProvider>>),
}

impl Kernel {
    pub(crate) fn Create(options: &NodeOptions, sample_rate: f32, shared: &NodeSharedState) -> Self {
        match options.kind {
            NodeKind::Destination => Self::Destination,
            NodeKind::Listener => Self::Listener,
            NodeKind::Gain => Self::Gain,
            NodeKind::Delay => Self::Delay(filters::DelayKernel::new(options.max_delay_time, sample_rate)),
            NodeKind::BiquadFilter => Self::Biquad(filters::BiquadKernel::default()),
            NodeKind::IIRFilter => Self::IIR(filters::IIRKernel::new(&options.feedforward, &options.feedback)),
            NodeKind::WaveShaper => Self::WaveShaper(filters::WaveShaperKernel::default()),
            NodeKind::Oscillator => Self::Oscillator(sources::OscillatorKernel::new(sample_rate)),
            NodeKind::AudioBufferSource => Self::BufferSource(sources::BufferSourceKernel::default()),
            NodeKind::ConstantSource => Self::ConstantSource(sources::ConstantSourceKernel::default()),
            NodeKind::StereoPanner => Self::StereoPanner,
            NodeKind::Panner => Self::Panner(spatial::PannerKernel::default()),
            NodeKind::ChannelSplitter => Self::Splitter,
            NodeKind::ChannelMerger => Self::Merger,
            NodeKind::DynamicsCompressor => {
                let mut kernel = dynamics::DynamicsCompressorKernel::new(sample_rate);
                if let Some(reduction) = &shared.reduction {
                    kernel.reduction = reduction.clone();
                }
                Self::Compressor(kernel)
            }
            NodeKind::Convolver => Self::Convolver(convolver::ConvolverKernel::default()),
            NodeKind::Analyser => Self::Analyser(shared.analyser.clone().unwrap_or_default()),
            NodeKind::ScriptProcessor => Self::ScriptProcessor(options.script_outputs.max(1)),
            NodeKind::MediaStreamDestination => Self::MediaStreamDestination,
            NodeKind::MediaElementSource => {
                Self::MediaElementSource(options.media_element.as_ref().map(|source| source.0.clone()))
            }
        }
    }

    pub(crate) fn SetProperty(&mut self, property: NodeProperty, sample_rate: f32) {
        match (self, property) {
            (Self::Oscillator(kernel), NodeProperty::OscillatorType(kind)) => kernel.SetType(kind, sample_rate),
            (Self::Oscillator(kernel), NodeProperty::PeriodicWave(wave)) => kernel.SetPeriodicWave(&wave, sample_rate),
            (Self::BufferSource(kernel), NodeProperty::Buffer(buffer)) => kernel.SetBuffer(buffer),
            (Self::BufferSource(kernel), NodeProperty::Loop(looping)) => kernel.SetLoop(looping),
            (Self::BufferSource(kernel), NodeProperty::LoopStart(start)) => kernel.SetLoopStart(start),
            (Self::BufferSource(kernel), NodeProperty::LoopEnd(end)) => kernel.SetLoopEnd(end),
            (Self::Biquad(kernel), NodeProperty::BiquadType(kind)) => kernel.kind = kind,
            (Self::WaveShaper(kernel), NodeProperty::Curve(curve)) => kernel.curve = curve,
            (Self::WaveShaper(kernel), NodeProperty::Oversample(oversample)) => kernel.SetOversample(oversample),
            (Self::Convolver(kernel), NodeProperty::ConvolverBuffer(buffer)) => kernel.SetBuffer(buffer),
            (Self::Convolver(kernel), NodeProperty::Normalize(normalize)) => kernel.normalize = normalize,
            (Self::Panner(kernel), property) => kernel.SetProperty(property),
            _ => {}
        }
    }

    pub(crate) fn Schedule(&mut self, call: ScheduleCall, sample_rate: f32) {
        let _ = sample_rate;
        match self {
            Self::Oscillator(kernel) => kernel.scheduling.Apply(call),
            Self::ConstantSource(kernel) => kernel.scheduling.Apply(call),
            Self::BufferSource(kernel) => kernel.Schedule(call),
            _ => {}
        }
    }

    /// Whether a scheduled source has started and not finished (the
    /// context keeps it alive: NotifySourceNodeStartedProcessing).
    pub(crate) fn IsActiveSource(&self) -> bool {
        match self {
            Self::Oscillator(kernel) => kernel.scheduling.IsActive(),
            Self::ConstantSource(kernel) => kernel.scheduling.IsActive(),
            Self::BufferSource(kernel) => kernel.scheduling.IsActive(),
            _ => false,
        }
    }

    /// BaseAudioContext::HandleStoppableSourceNodes for a source no output
    /// pulled this quantum: finish it once its end has passed. Returns
    /// whether it finished.
    pub(crate) fn HandleStoppableSourceNode(&mut self, frame: u64, sample_rate: f32) -> bool {
        match self {
            Self::Oscillator(kernel) => kernel.scheduling.HandleStoppable(frame, sample_rate, None),
            Self::ConstantSource(kernel) => kernel.scheduling.HandleStoppable(frame, sample_rate, None),
            Self::BufferSource(kernel) => {
                let duration = kernel.PlayDuration();
                kernel.scheduling.HandleStoppable(frame, sample_rate, duration)
            }
            _ => false,
        }
    }

    /// The channel count of the destination's output for the device.
    pub(crate) fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        match self {
            Self::Destination | Self::Listener | Self::MediaStreamDestination => {}
            Self::Gain => filters::ProcessGain(args, outputs),
            Self::Delay(kernel) => kernel.Process(args, outputs),
            Self::Biquad(kernel) => kernel.Process(args, outputs),
            Self::IIR(kernel) => kernel.Process(args, outputs),
            Self::WaveShaper(kernel) => kernel.Process(args, outputs),
            Self::Oscillator(kernel) => kernel.Process(args, outputs),
            Self::BufferSource(kernel) => kernel.Process(args, outputs),
            Self::ConstantSource(kernel) => kernel.Process(args, outputs),
            Self::StereoPanner => spatial::ProcessStereoPanner(args, outputs),
            Self::Panner(kernel) => kernel.Process(args, outputs),
            Self::Splitter => routing::ProcessSplitter(args, outputs),
            Self::Merger => routing::ProcessMerger(args, outputs),
            Self::Compressor(kernel) => kernel.Process(args, outputs),
            Self::Convolver(kernel) => kernel.Process(args, outputs),
            Self::Analyser(shared) => analyser::Process(shared, args, outputs),
            Self::MediaElementSource(provider) => sources::ProcessMediaElementSource(provider.as_deref(), args, outputs),
            Self::ScriptProcessor(channels) => {
                // ScriptProcessorNode's audioprocess event is not dispatched:
                // the node outputs silence (see lib.rs, "Not implemented").
                for output in outputs.iter_mut() {
                    output.SetNumberOfChannels(*channels as usize);
                    output.Zero();
                }
            }
        }
    }
}

/// The ports and channel configuration a node starts with
/// (AudioHandler::AddInput / AddOutput and the per-class defaults).
#[derive(Clone, Copy, Debug)]
pub struct NodeShape {
    pub inputs: u32,
    pub outputs: u32,
    pub channel_count: u32,
    pub mode: ChannelCountMode,
    pub interpretation: ChannelInterpretation,
}

impl NodeShape {
    pub fn For(options: &NodeOptions, destination_channels: u32) -> Self {
        use ChannelCountMode::*;
        let shape = |inputs, outputs, channel_count, mode| NodeShape {
            inputs,
            outputs,
            channel_count,
            mode,
            interpretation: ChannelInterpretation::Speakers,
        };
        match options.kind {
            NodeKind::Destination => shape(1, 0, destination_channels, Explicit),
            NodeKind::Listener => shape(0, 0, 1, Max),
            NodeKind::Oscillator | NodeKind::AudioBufferSource | NodeKind::ConstantSource => shape(0, 1, 2, Max),
            NodeKind::StereoPanner | NodeKind::Panner | NodeKind::DynamicsCompressor => shape(1, 1, 2, ClampedMax),
            NodeKind::Convolver => shape(1, 1, 2, ClampedMax),
            NodeKind::ChannelSplitter => NodeShape {
                inputs: 1,
                outputs: options.number_of_ports,
                channel_count: options.number_of_ports,
                mode: Explicit,
                interpretation: ChannelInterpretation::Discrete,
            },
            NodeKind::ChannelMerger => shape(options.number_of_ports, 1, 1, Explicit),
            NodeKind::ScriptProcessor => shape(1, 1, options.script_inputs.max(1), Explicit),
            NodeKind::MediaStreamDestination => shape(1, 0, 2, Explicit),
            // MediaElementAudioSourceHandler: no input, one stereo output
            // until SetFormat reports the stream's channels.
            NodeKind::MediaElementSource => shape(0, 1, 2, Max),
            NodeKind::Analyser => shape(1, 1, 2, Max),
            _ => shape(1, 1, 2, Max),
        }
    }
}
