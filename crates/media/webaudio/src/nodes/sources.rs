//! Scheduled sources: AudioScheduledSourceHandler (UpdateSchedulingInfo,
//! Start, Stop, Finish), OscillatorHandler, AudioBufferSourceHandler and
//! ConstantSourceHandler.

use std::sync::Arc;

use super::{AudioBufferData, PeriodicWaveData, RenderArgs, ScheduleCall};
use crate::audio_bus::{AudioBus, TimeToSampleFrameRoundUp, RENDER_QUANTUM_FRAMES};
use crate::periodic_wave::{OscillatorType, PeriodicWave};

/// AudioScheduledSourceHandler::PlaybackState.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlaybackState {
    Unscheduled,
    Scheduled,
    Playing,
    Finished,
}

pub(crate) struct Scheduling {
    pub state: PlaybackState,
    pub start_time: f64,
    pub end_time: Option<f64>,
}

impl Default for Scheduling {
    fn default() -> Self {
        Self {
            state: PlaybackState::Unscheduled,
            start_time: 0.0,
            end_time: None,
        }
    }
}

/// UpdateSchedulingInfo's answer: where the quantum's sound starts, how
/// many frames are not silent, and the sub-frame start offset.
pub(crate) struct ScheduleWindow {
    pub quantum_frame_offset: usize,
    pub frames: usize,
    pub start_frame_offset: f64,
}

impl Scheduling {
    pub fn Apply(&mut self, call: ScheduleCall) {
        match call {
            ScheduleCall::Start { when, .. } => {
                if self.state == PlaybackState::Unscheduled {
                    self.start_time = when;
                    self.state = PlaybackState::Scheduled;
                }
            }
            ScheduleCall::Stop { when } => {
                if self.state != PlaybackState::Unscheduled {
                    self.end_time = Some(when.max(0.0));
                }
            }
        }
    }

    pub fn IsActive(&self) -> bool {
        matches!(self.state, PlaybackState::Scheduled | PlaybackState::Playing)
    }

    /// AudioScheduledSourceHandler::Finish: true the first time.
    pub fn Finish(&mut self) -> bool {
        if self.state == PlaybackState::Finished {
            return false;
        }
        let was_started = self.state != PlaybackState::Unscheduled;
        self.state = PlaybackState::Finished;
        was_started
    }

    /// AudioScheduledSourceHandler::UpdateSchedulingInfo
    /// (audio_scheduled_source_handler.cc): zeroes the silent parts of
    /// `output` and finishes the source when it stops in this quantum.
    pub fn Update(&mut self, args: &mut RenderArgs<'_>, output: &mut AudioBus) -> ScheduleWindow {
        let quantum_frame_size = RENDER_QUANTUM_FRAMES;
        let sample_rate = args.sample_rate as f64;
        let quantum_start_frame = args.frame;
        let quantum_end_frame = quantum_start_frame + quantum_frame_size as u64;
        let start_frame = TimeToSampleFrameRoundUp(self.start_time, sample_rate);
        let end_frame = self.end_time.map(|end| TimeToSampleFrameRoundUp(end, sample_rate));
        let silent = ScheduleWindow {
            quantum_frame_offset: 0,
            frames: 0,
            start_frame_offset: 0.0,
        };
        if let Some(end_frame) = end_frame {
            if end_frame <= quantum_start_frame && self.Finish() {
                args.finished = true;
            }
        }
        if matches!(self.state, PlaybackState::Unscheduled | PlaybackState::Finished) || start_frame >= quantum_end_frame {
            output.Zero();
            return silent;
        }
        let start_frame_offset = if self.state == PlaybackState::Scheduled {
            self.state = PlaybackState::Playing;
            self.start_time * sample_rate - start_frame as f64
        } else {
            0.0
        };
        let quantum_frame_offset = if start_frame > quantum_start_frame {
            ((start_frame - quantum_start_frame) as usize).min(quantum_frame_size)
        } else {
            0
        };
        let mut frames = quantum_frame_size - quantum_frame_offset;
        if frames == 0 {
            output.Zero();
            return silent;
        }
        if quantum_frame_offset > 0 {
            for channel in output.ChannelsMut() {
                channel[..quantum_frame_offset].iter_mut().for_each(|sample| *sample = 0.0);
            }
        }
        if let Some(end_frame) = end_frame {
            if end_frame >= quantum_start_frame && end_frame <= quantum_end_frame {
                if end_frame < quantum_end_frame {
                    let zero_start = (end_frame - quantum_start_frame) as usize;
                    let frames_to_zero = quantum_frame_size - zero_start;
                    frames = frames.saturating_sub(frames_to_zero);
                    for channel in output.ChannelsMut() {
                        channel[zero_start..].iter_mut().for_each(|sample| *sample = 0.0);
                    }
                }
                if self.Finish() {
                    args.finished = true;
                }
            }
        }
        ScheduleWindow {
            quantum_frame_offset,
            frames,
            start_frame_offset,
        }
    }

    /// HandleStoppableSourceNode: a started source nothing pulls finishes
    /// once its stop time (or, for a buffer, its play duration) passed.
    pub fn HandleStoppable(&mut self, frame: u64, sample_rate: f32, play_duration: Option<f64>) -> bool {
        if !self.IsActive() {
            return false;
        }
        let now = frame as f64 / sample_rate as f64;
        let mut end = self.end_time;
        if let Some(duration) = play_duration {
            let natural_end = self.start_time + duration;
            end = Some(end.map_or(natural_end, |stop| stop.min(natural_end)));
        }
        match end {
            Some(end) if end <= now => self.Finish(),
            _ => false,
        }
    }
}

fn DetuneToFrequencyMultiplier(detune: f32) -> f32 {
    (detune / 1200.0).exp2()
}

/// OscillatorHandler.
pub(crate) struct OscillatorKernel {
    pub scheduling: Scheduling,
    wave: Arc<PeriodicWave>,
    virtual_read_index: f64,
    phase_increments: Vec<f32>,
}

impl OscillatorKernel {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            scheduling: Scheduling::default(),
            wave: PeriodicWave::Basic(OscillatorType::Sine, sample_rate),
            virtual_read_index: 0.0,
            phase_increments: vec![0.0; RENDER_QUANTUM_FRAMES],
        }
    }

    pub fn SetType(&mut self, kind: OscillatorType, sample_rate: f32) {
        if kind != OscillatorType::Custom {
            self.wave = PeriodicWave::Basic(kind, sample_rate);
        }
    }

    pub fn SetPeriodicWave(&mut self, wave: &PeriodicWaveData, sample_rate: f32) {
        self.wave = Arc::new(PeriodicWave::FromCoefficients(
            sample_rate,
            &wave.real,
            &wave.imag,
            wave.disable_normalization,
        ));
    }

    // OscillatorHandler's DoInterpolation (linear branch) between the two
    // tables around the fundamental.
    fn Sample(&self, read_index: f64, frequency: f32) -> f32 {
        let wave = &*self.wave;
        let (lower, higher, factor) = wave.WaveDataForFundamentalFrequency(frequency);
        let mask = wave.Size() - 1;
        let index0 = read_index as usize;
        let fraction = (read_index - index0 as f64) as f32;
        let i0 = index0 & mask;
        let i1 = (index0 + 1) & mask;
        let lower = wave.Table(lower);
        let higher = wave.Table(higher);
        let sample_lower = (1.0 - fraction) * lower[i0] + fraction * lower[i1];
        let sample_higher = (1.0 - fraction) * higher[i0] + fraction * higher[i1];
        (1.0 - factor) * sample_higher + factor * sample_lower
    }

    /// OscillatorHandler::Process.
    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let output = &mut outputs[0];
        output.SetNumberOfChannels(1);
        let window = self.scheduling.Update(args, output);
        if window.frames == 0 {
            output.Zero();
            return;
        }
        let nyquist = args.sample_rate / 2.0;
        let clamp = |frequency: f32| {
            if frequency.is_nan() {
                nyquist
            } else {
                frequency.clamp(-nyquist, nyquist)
            }
        };
        let frequency_param = &args.params[0];
        let detune_param = &args.params[1];
        let rate_scale = self.wave.RateScale();
        let size = self.wave.Size() as f64;
        let sample_accurate = frequency_param.sample_accurate || detune_param.sample_accurate;
        // CalculateSampleAccuratePhaseIncrements / the k-rate final value.
        let k_frequency = clamp(frequency_param.Final() * DetuneToFrequencyMultiplier(detune_param.Final()));
        for i in 0..RENDER_QUANTUM_FRAMES {
            self.phase_increments[i] = if sample_accurate {
                clamp(frequency_param.values[i] * DetuneToFrequencyMultiplier(detune_param.values[i])) * rate_scale
            } else {
                k_frequency * rate_scale
            };
        }
        let mut destination_index = window.quantum_frame_offset;
        let mut n = window.frames;
        let mut virtual_read_index = self.virtual_read_index;
        // Blink's `frequency` is only set on the k-rate path (0 otherwise).
        let start_increment = if sample_accurate { 0.0 } else { (k_frequency * rate_scale) as f64 };
        if window.start_frame_offset > 0.0 {
            destination_index += 1;
            n = n.saturating_sub(1);
            virtual_read_index += (1.0 - window.start_frame_offset) * start_increment;
        } else if window.start_frame_offset < 0.0 {
            virtual_read_index = -window.start_frame_offset * start_increment;
        }
        let channel = output.ChannelMut(0);
        for m in destination_index..destination_index + n {
            let increment = self.phase_increments[m];
            let frequency = increment / rate_scale;
            channel[m] = self.Sample(virtual_read_index, frequency);
            virtual_read_index += increment as f64;
            virtual_read_index -= (virtual_read_index / size).floor() * size;
        }
        self.virtual_read_index = virtual_read_index;
    }
}

/// ConstantSourceHandler.
#[derive(Default)]
pub(crate) struct ConstantSourceKernel {
    pub scheduling: Scheduling,
}

impl ConstantSourceKernel {
    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let output = &mut outputs[0];
        output.SetNumberOfChannels(1);
        let window = self.scheduling.Update(args, output);
        if window.frames == 0 {
            output.Zero();
            return;
        }
        let offset = &args.params[0];
        let start = window.quantum_frame_offset;
        let channel = output.ChannelMut(0);
        for i in start..start + window.frames {
            channel[i] = if offset.sample_accurate { offset.values[i] } else { offset.Final() };
        }
    }
}

/// AudioBufferSourceHandler::kMaxRate.
const MAX_RATE: f64 = 1024.0;

/// AudioBufferSourceHandler.
pub(crate) struct BufferSourceKernel {
    pub scheduling: Scheduling,
    buffer: Option<Arc<AudioBufferData>>,
    is_looping: bool,
    loop_start: f64,
    loop_end: f64,
    effective_loop_start: f64,
    effective_loop_end: f64,
    virtual_read_index: f64,
    is_grain: bool,
    grain_offset: f64,
    grain_duration: f64,
    is_duration_given: bool,
    buffer_played_frames: f64,
    min_playback_rate: f64,
}

impl Default for BufferSourceKernel {
    fn default() -> Self {
        Self {
            scheduling: Scheduling::default(),
            buffer: None,
            is_looping: false,
            loop_start: 0.0,
            loop_end: 0.0,
            effective_loop_start: 0.0,
            effective_loop_end: 0.0,
            virtual_read_index: 0.0,
            is_grain: false,
            grain_offset: 0.0,
            grain_duration: f64::INFINITY,
            is_duration_given: false,
            buffer_played_frames: 0.0,
            min_playback_rate: 1.0,
        }
    }
}

impl BufferSourceKernel {
    pub fn SetBuffer(&mut self, buffer: Option<Arc<AudioBufferData>>) {
        self.buffer = buffer;
        self.UpdateEffectiveLoopPoints();
        if self.is_grain && self.buffer.is_some() {
            self.ClampGrainParameters(1.0, 0.0);
        }
    }
    pub fn SetLoop(&mut self, looping: bool) {
        self.is_looping = looping;
        self.UpdateEffectiveLoopPoints();
    }
    pub fn SetLoopStart(&mut self, start: f64) {
        self.loop_start = start;
        self.UpdateEffectiveLoopPoints();
    }
    pub fn SetLoopEnd(&mut self, end: f64) {
        self.loop_end = end;
        self.UpdateEffectiveLoopPoints();
    }

    /// AudioBufferSourceHandler::StartSource.
    pub fn Schedule(&mut self, call: ScheduleCall) {
        if let ScheduleCall::Start {
            offset,
            duration,
            has_offset,
            ..
        } = call
        {
            if self.scheduling.state == PlaybackState::Unscheduled {
                self.is_grain = has_offset || duration.is_some();
                self.is_duration_given = duration.is_some();
                self.grain_offset = offset;
                self.grain_duration = duration.unwrap_or(f64::INFINITY);
                if self.buffer.is_some() {
                    self.ClampGrainParameters(1.0, 0.0);
                }
            }
        }
        self.scheduling.Apply(call);
    }

    /// The time the source plays for when nothing stops it (for
    /// HandleStoppableSourceNode), None when it never ends by itself.
    pub fn PlayDuration(&self) -> Option<f64> {
        let buffer = self.buffer.as_ref()?;
        if self.is_looping {
            return None;
        }
        let rate = self.min_playback_rate.abs().max(1e-6);
        let mut duration = (buffer.Duration() - self.grain_offset).max(0.0) / rate;
        if self.is_duration_given {
            duration = duration.min(self.grain_duration / rate);
        }
        Some(duration)
    }

    // ClampGrainParameters.
    fn ClampGrainParameters(&mut self, playback_rate: f64, detune: f64) {
        let Some(buffer) = self.buffer.as_ref() else {
            return;
        };
        let duration = buffer.Duration();
        self.grain_offset = self.grain_offset.clamp(0.0, duration);
        self.grain_duration = if self.is_duration_given { self.grain_duration.max(0.0) } else { f64::INFINITY };
        let sample_rate = buffer.sample_rate as f64;
        self.virtual_read_index = if playback_rate == 1.0 && detune == 0.0 {
            (self.grain_offset * sample_rate).round()
        } else {
            self.grain_offset * sample_rate
        };
    }

    // UpdateEffectiveLoopPoints.
    fn UpdateEffectiveLoopPoints(&mut self) {
        let Some(buffer) = self.buffer.as_ref() else {
            self.effective_loop_start = 0.0;
            self.effective_loop_end = 0.0;
            return;
        };
        let duration = buffer.Duration();
        if !self.is_looping {
            self.effective_loop_start = 0.0;
            self.effective_loop_end = duration;
            return;
        }
        let start = self.loop_start.clamp(0.0, duration);
        let end = if self.loop_end == 0.0 { duration } else { self.loop_end.clamp(0.0, duration) };
        if start < end {
            self.effective_loop_start = start;
            self.effective_loop_end = end;
        } else {
            self.effective_loop_start = 0.0;
            self.effective_loop_end = duration;
        }
    }

    // ComputePlaybackRate.
    fn ComputePlaybackRate(&mut self, sample_rate: f32, playback_rate: f32, detune: f32) -> f64 {
        let factor = self
            .buffer
            .as_ref()
            .map_or(1.0, |buffer| buffer.sample_rate as f64 / sample_rate as f64);
        let mut rate = factor * playback_rate as f64;
        rate *= 2f64.powf(detune as f64 / 1200.0);
        if !rate.is_finite() {
            rate = 0.0;
        }
        rate = rate.clamp(-MAX_RATE, MAX_RATE);
        if rate < self.min_playback_rate {
            self.min_playback_rate = rate;
        }
        rate
    }

    /// AudioBufferSourceHandler::Process.
    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let output = &mut outputs[0];
        let Some(buffer) = self.buffer.clone() else {
            output.SetNumberOfChannels(1);
            output.Zero();
            if self.scheduling.state != PlaybackState::Unscheduled && self.scheduling.Finish() {
                args.finished = true;
            }
            return;
        };
        let channels = buffer.channels.len().max(1);
        output.SetNumberOfChannels(channels);
        let window = self.scheduling.Update(args, output);
        if window.frames == 0 {
            output.Zero();
            return;
        }
        let playback_rate = args.params[0].Final();
        let detune = args.params[1].Final();
        if !self.RenderFromBuffer(args, &buffer, output, window.quantum_frame_offset, window.frames, window.start_frame_offset, playback_rate, detune) {
            output.Zero();
        }
    }

    fn Finish(&mut self, args: &mut RenderArgs<'_>) {
        if self.scheduling.Finish() {
            args.finished = true;
        }
    }

    // RenderFromBuffer (audio_buffer_source_handler.cc).
    #[allow(clippy::too_many_arguments)]
    fn RenderFromBuffer(
        &mut self,
        args: &mut RenderArgs<'_>,
        buffer: &AudioBufferData,
        bus: &mut AudioBus,
        destination_frame_offset: usize,
        number_of_frames: usize,
        start_time_offset: f64,
        playback_rate: f32,
        detune: f32,
    ) -> bool {
        let number_of_channels = bus.NumberOfChannels();
        for channel in bus.ChannelsMut() {
            channel[..destination_frame_offset].iter_mut().for_each(|sample| *sample = 0.0);
        }
        let mut write_index = destination_frame_offset;
        let buffer_length = buffer.length;
        let buffer_sample_rate = buffer.sample_rate as f64;
        let virtual_start_frame = self.effective_loop_start * buffer_sample_rate;
        let virtual_end_frame = self.effective_loop_end * buffer_sample_rate;
        let virtual_delta_frames = virtual_end_frame - virtual_start_frame;
        let rate = self.ComputePlaybackRate(args.sample_rate, playback_rate, detune);
        if rate.abs() > virtual_delta_frames || buffer_length == 0 {
            return false;
        }
        let mut virtual_read_index = self.virtual_read_index;
        let mut frames_to_process = number_of_frames as i64;
        if rate >= 0.0 {
            if self.is_looping && virtual_read_index >= virtual_end_frame {
                virtual_read_index = virtual_start_frame.min((buffer_length - 1) as f64);
                self.virtual_read_index = virtual_read_index;
            }
            if start_time_offset < 0.0 && rate != 0.0 {
                let skipped = (start_time_offset * rate).abs();
                virtual_read_index += skipped;
                self.buffer_played_frames += skipped;
            }
        } else {
            if self.is_looping && virtual_read_index < virtual_start_frame {
                virtual_read_index = virtual_start_frame;
                self.virtual_read_index = virtual_read_index;
            }
            if start_time_offset < 0.0 {
                let skipped = (start_time_offset * rate).abs();
                virtual_read_index -= skipped;
                self.buffer_played_frames += skipped;
            }
            while frames_to_process > 0 && virtual_read_index >= buffer_length as f64 {
                for channel in bus.ChannelsMut() {
                    channel[write_index] = 0.0;
                }
                write_index += 1;
                virtual_read_index += rate;
                frames_to_process -= 1;
            }
        }
        let mut stopping = false;
        if self.is_duration_given {
            let max_source_frames = self.grain_duration * buffer_sample_rate;
            let left = max_source_frames - self.buffer_played_frames;
            if left <= 0.0 {
                frames_to_process = 0;
                stopping = true;
            } else if rate != 0.0 {
                let until_limit = (left / rate.abs()).ceil();
                if until_limit < frames_to_process as f64 {
                    frames_to_process = until_limit as i64;
                    stopping = true;
                }
            }
        }
        if !self.is_looping
            && ((rate >= 0.0 && virtual_read_index >= buffer_length as f64) || (rate < 0.0 && virtual_read_index < 0.0))
        {
            virtual_read_index = virtual_read_index.clamp(0.0, buffer_length as f64);
            frames_to_process = 0;
            stopping = true;
        }
        let max_index = buffer_length - 1;
        let mut processed = 0i64;
        while processed < frames_to_process {
            let frames_remaining = (frames_to_process - processed - 1) as usize;
            let mut read_index = virtual_read_index.max(0.0) as usize;
            let factor = virtual_read_index - read_index as f64;
            let mut read_index2 = read_index + 1;
            if self.is_looping && (read_index as f64) < virtual_end_frame && read_index2 as f64 >= virtual_end_frame {
                let wrapped = if virtual_delta_frames >= 1.0 {
                    virtual_read_index + 1.0 - virtual_delta_frames
                } else if virtual_delta_frames > 0.0 {
                    virtual_start_frame + (virtual_read_index + 1.0 - virtual_start_frame) % virtual_delta_frames
                } else {
                    virtual_start_frame
                };
                read_index2 = if wrapped >= 0.0 { wrapped as usize } else { 0 };
            } else if read_index2 >= buffer_length {
                read_index2 = read_index;
            }
            read_index = read_index.min(max_index);
            read_index2 = read_index2.min(max_index);
            for channel in 0..number_of_channels {
                let source = buffer.channels.get(channel).map(Vec::as_slice).unwrap_or(&[]);
                let sample = if source.is_empty() {
                    0.0
                } else if read_index == read_index2 && read_index >= 1 {
                    let sample1 = source[read_index - 1] as f64;
                    let sample2 = source[read_index] as f64;
                    sample2 + (sample2 - sample1) * factor
                } else {
                    (1.0 - factor) * source[read_index] as f64 + factor * source[read_index2] as f64
                };
                bus.ChannelMut(channel)[write_index] = sample as f32;
            }
            write_index += 1;
            processed += 1;
            virtual_read_index += rate;
            if virtual_delta_frames <= 0.0 {
                self.Finish(args);
                break;
            }
            if rate >= 0.0 && virtual_read_index >= virtual_end_frame {
                if !self.is_looping {
                    for channel in bus.ChannelsMut() {
                        channel[write_index..write_index + frames_remaining].iter_mut().for_each(|sample| *sample = 0.0);
                    }
                    self.Finish(args);
                    virtual_read_index = virtual_read_index.min(buffer_length as f64);
                    break;
                }
                let overflow = virtual_read_index - virtual_end_frame;
                virtual_read_index = virtual_end_frame - virtual_delta_frames + overflow % virtual_delta_frames;
            } else if rate < 0.0 && virtual_read_index < virtual_start_frame {
                if !self.is_looping {
                    for channel in bus.ChannelsMut() {
                        channel[write_index..write_index + frames_remaining].iter_mut().for_each(|sample| *sample = 0.0);
                    }
                    self.Finish(args);
                    virtual_read_index = virtual_read_index.max(0.0);
                    break;
                }
                let overflow = virtual_start_frame - virtual_read_index;
                virtual_read_index = virtual_start_frame + virtual_delta_frames - overflow % virtual_delta_frames;
            }
        }
        if rate != 0.0 {
            self.buffer_played_frames += (write_index - destination_frame_offset) as f64 * rate.abs();
        }
        if stopping {
            let end = (destination_frame_offset + number_of_frames).min(RENDER_QUANTUM_FRAMES);
            if write_index < end {
                for channel in bus.ChannelsMut() {
                    channel[write_index..end].iter_mut().for_each(|sample| *sample = 0.0);
                }
            }
            self.Finish(args);
        }
        self.virtual_read_index = virtual_read_index;
        true
    }
}

/// MediaElementAudioSourceHandler::Process (modules/webaudio/
/// media_element_audio_source_handler.cc): the element's audio for this
/// quantum through its AudioSourceProvider, silence while the element has
/// no media (or no provider). The provider renders at the context's rate
/// (MediaElementAudioSourceHandler's MultiChannelResampler runs inside the
/// media engine's sink converter here).
pub(crate) fn ProcessMediaElementSource(
    provider: Option<&dyn crate::platform::MediaElementAudioSourceProvider>,
    args: &mut RenderArgs<'_>,
    outputs: &mut [AudioBus],
) {
    let Some(output) = outputs.first_mut() else {
        return;
    };
    let Some(provider) = provider else {
        output.Zero();
        return;
    };
    let channels = provider.NumberOfChannels();
    if channels == 0 {
        // SetFormat has not run: the output keeps its silent stereo bus.
        output.Zero();
        return;
    }
    output.SetNumberOfChannels(channels);
    provider.ProvideInput(output.ChannelsMut(), RENDER_QUANTUM_FRAMES, args.sample_rate);
}
