//! `webaudio`: Blink modules/webaudio and platform/audio at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15 as a script-free side engine
//! (AGENTS.md 1.4, like `canvas` and the GPU engines).
//!
//! Threads, as in Blink:
//!
//! - The control thread (the Window's document thread) owns each
//!   [`BaseAudioContext`] ([`context`]): its state and autoplay policy, the
//!   node records it validates connect / disconnect / channel settings and
//!   AudioParam automation against, and the device. Every graph change is
//!   queued as a [`graph::GraphCommand`].
//! - The render thread (the device's audio thread for an AudioContext, a
//!   dedicated thread for an OfflineAudioContext) owns the
//!   [`graph::RenderGraph`]. At the start of each 128-frame render quantum
//!   it takes the queued commands when the lock is free (DeferredTaskHandler
//!   ::HandleDeferredTasks under GraphAutoTryLocker) and pulls the graph from
//!   the destination ([`renderer`]).
//! - Results travel back as [`renderer::Notification`]s on the
//!   ExecutionContext's [`renderer::NotificationQueue`]; the bindings run
//!   each as a task (PostCrossThreadTask onto kMediaElementEvent) through
//!   [`BaseAudioContext::HandleNotification`].
//!
//! Output devices are the embedder's ([`platform::AudioDeviceFactory`],
//! Blink's Platform::CreateAudioDevice): WASAPI on Windows in
//! `apps/rechrom_desktop`; [`platform::NullAudioDeviceFactory`] elsewhere and in
//! headless runs renders on a timer and discards the samples.
//!
//! Nodes: destination, AudioListener, Gain, Delay, BiquadFilter (all types,
//! getFrequencyResponse), IIRFilter, Oscillator (basic and PeriodicWave
//! band-limited tables), AudioBufferSource (playbackRate, detune, loop,
//! grains, sample-accurate start / stop), ConstantSource, StereoPanner,
//! Panner (equal-power; HRTF renders as equal-power), ChannelSplitter,
//! ChannelMerger, DynamicsCompressor, WaveShaper (2x / 4x oversampling),
//! Convolver (partitioned FFT) and Analyser.
//!
//! Not implemented (deviations from Blink):
//! - HRTF panning (no HRTF database); PannerNode positions are read once
//!   per quantum.
//! - ScriptProcessorNode renders silence and never dispatches
//!   `audioprocess`; AudioWorklet and the MediaStream nodes are rejected by
//!   the bindings (NotSupportedError). MediaElementAudioSourceNode pulls the
//!   element's decoded audio through `platform::MediaElementAudioSourceProvider`
//!   (the `media` engine's WebAudioSourceProviderImpl).
//! - A cycle without a DelayNode is not muted; the connection closing it
//!   reads the previous quantum.
//! - The oscillator interpolates its tables linearly at every frequency
//!   (Blink uses 3- and 5-point Lagrange below about 3 Hz).
//! - decodeAudioData decodes through Symphonia and a pure-Rust Opus
//!   decoder instead of FFmpeg; codecs only FFmpeg has (AC-3, E-AC-3, ...)
//!   reject ([`decode`]).
//! - `renderSizeHint` and `setSinkId` are not supported: the render quantum
//!   is always 128 frames on the default device.
#![allow(non_snake_case)]

pub mod audio_bus;
pub mod context;
pub mod decode;
pub mod fft;
pub(crate) mod graph;
pub mod nodes;
pub mod param;
pub mod periodic_wave;
pub mod platform;
pub mod renderer;

pub use audio_bus::{ChannelCountMode, ChannelInterpretation, RENDER_QUANTUM_FRAMES};
pub use context::{AudioBufferContents, BaseAudioContext, ContextEvent, ContextState, NodeInfo, ParamInfo, WebAudioError};
pub use nodes::{
    AudioBufferData, BiquadFilterType, DistanceModel, MediaElementSource, NodeKind, NodeOptions, NodeProperty, OverSampleType, PanningModel,
    PeriodicWaveData,
};
pub use param::{AutomationRate, ParamCall};
pub use periodic_wave::OscillatorType;
pub use renderer::{Notification, NotificationQueue, Wake};
