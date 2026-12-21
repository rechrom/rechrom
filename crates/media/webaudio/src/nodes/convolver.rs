//! ConvolverHandler over platform/audio/reverb.cc (Reverb: the impulse
//! response normalization of CalculateNormalizationScale and the input ->
//! output channel matrix of Reverb::Process) and reverb_convolver.cc's
//! partitioned FFT convolution: a 128-frame head stage with no latency and,
//! for responses longer than 2048 frames, a 2048-frame tail stage computed
//! once per tail block (ReverbConvolver's background stages run inline).

use std::collections::VecDeque;
use std::sync::Arc;

use super::{AudioBufferData, RenderArgs};
use crate::audio_bus::{AudioBus, RENDER_QUANTUM_FRAMES};
use crate::fft::Fft;

const HEAD_BLOCK: usize = RENDER_QUANTUM_FRAMES;
const TAIL_BLOCK: usize = 2048;
const RING_LENGTH: usize = 8192;
const GAIN_CALIBRATION: f32 = -58.0;
const GAIN_CALIBRATION_SAMPLE_RATE: f32 = 44100.0;
const MIN_POWER: f32 = 0.000125;

// Reverb's CalculateNormalizationScale.
fn NormalizationScale(response: &AudioBufferData) -> f32 {
    let channels = response.channels.len().max(1);
    let length = response.length.max(1);
    let power: f32 = response
        .channels
        .iter()
        .map(|channel| channel.iter().map(|sample| sample * sample).sum::<f32>())
        .sum();
    let mut power = (power / (channels * length) as f32).sqrt();
    if !power.is_finite() || power < MIN_POWER {
        power = MIN_POWER;
    }
    let mut scale = 1.0 / power;
    scale *= 10f32.powf(GAIN_CALIBRATION * 0.05);
    if response.sample_rate > 0.0 {
        scale *= GAIN_CALIBRATION_SAMPLE_RATE / response.sample_rate;
    }
    if response.channels.len() == 4 {
        scale *= 0.5;
    }
    scale
}

struct Stage {
    block: usize,
    offset: usize,
    fft: Arc<Fft>,
    partitions: Arc<Vec<(Vec<f32>, Vec<f32>)>>,
    history: VecDeque<(Vec<f32>, Vec<f32>)>,
    input: Vec<f32>,
    fill: usize,
}

/// One input channel convolved with one response channel.
struct PairConvolver {
    stages: Vec<Stage>,
    ring: Vec<f32>,
    position: u64,
}

impl PairConvolver {
    fn Process(&mut self, source: &[f32], destination: &mut [f32]) {
        let n = self.position;
        for stage in &mut self.stages {
            let block = stage.block;
            stage.input[block + stage.fill..block + stage.fill + source.len()].copy_from_slice(source);
            stage.fill += source.len();
            if stage.fill < block {
                continue;
            }
            stage.fill = 0;
            let size = 2 * block;
            let mut real = stage.input.clone();
            let mut imag = vec![0.0f32; size];
            stage.fft.Forward(&mut real, &mut imag);
            stage.history.push_front((real, imag));
            stage.history.truncate(stage.partitions.len());
            let mut sum_real = vec![0.0f32; size];
            let mut sum_imag = vec![0.0f32; size];
            for ((x_re, x_im), (h_re, h_im)) in stage.history.iter().zip(stage.partitions.iter()) {
                for k in 0..size {
                    sum_real[k] += x_re[k] * h_re[k] - x_im[k] * h_im[k];
                    sum_imag[k] += x_re[k] * h_im[k] + x_im[k] * h_re[k];
                }
            }
            stage.fft.Inverse(&mut sum_real, &mut sum_imag);
            let scale = 1.0 / size as f32;
            let block_start = n + source.len() as u64 - block as u64;
            let start = block_start + stage.offset as u64;
            for i in 0..block {
                let index = ((start + i as u64) % RING_LENGTH as u64) as usize;
                self.ring[index] += sum_real[block + i] * scale;
            }
            stage.input.copy_within(block..size, 0);
        }
        for (i, out) in destination.iter_mut().enumerate().take(source.len()) {
            let index = ((n + i as u64) % RING_LENGTH as u64) as usize;
            *out += self.ring[index];
            self.ring[index] = 0.0;
        }
        self.position += source.len() as u64;
    }
}

/// One response channel, partitioned for each stage.
struct PartitionedResponse {
    stages: Vec<(usize, usize, Arc<Fft>, Arc<Vec<(Vec<f32>, Vec<f32>)>>)>,
}

impl PartitionedResponse {
    fn new(response: &[f32], scale: f32) -> Self {
        let mut stages = Vec::new();
        let head_end = response.len().min(TAIL_BLOCK);
        let mut add_stage = |block: usize, begin: usize, end: usize| {
            if begin >= end {
                return;
            }
            let fft = Arc::new(Fft::new(2 * block));
            let mut partitions = Vec::new();
            let mut start = begin;
            while start < end {
                let stop = (start + block).min(end);
                let mut real = vec![0.0f32; 2 * block];
                let mut imag = vec![0.0f32; 2 * block];
                for (i, sample) in response[start..stop].iter().enumerate() {
                    real[i] = sample * scale;
                }
                fft.Forward(&mut real, &mut imag);
                partitions.push((real, imag));
                start = stop;
            }
            stages.push((block, begin, fft, Arc::new(partitions)));
        };
        add_stage(HEAD_BLOCK, 0, head_end);
        add_stage(TAIL_BLOCK, head_end, response.len());
        Self { stages }
    }

    fn Convolver(&self) -> PairConvolver {
        PairConvolver {
            stages: self
                .stages
                .iter()
                .map(|(block, offset, fft, partitions)| Stage {
                    block: *block,
                    offset: *offset,
                    fft: fft.clone(),
                    partitions: partitions.clone(),
                    history: VecDeque::new(),
                    input: vec![0.0; 2 * block],
                    fill: 0,
                })
                .collect(),
            ring: vec![0.0; RING_LENGTH],
            position: 0,
        }
    }
}

/// ConvolverHandler.
pub(crate) struct ConvolverKernel {
    pub normalize: bool,
    responses: Vec<PartitionedResponse>,
    /// (input channel, response channel, output channel) convolvers.
    pairs: Vec<(usize, usize, usize, PairConvolver)>,
    pairs_for_inputs: usize,
}

impl Default for ConvolverKernel {
    fn default() -> Self {
        Self {
            normalize: true,
            responses: Vec::new(),
            pairs: Vec::new(),
            pairs_for_inputs: 0,
        }
    }
}

impl ConvolverKernel {
    /// ConvolverHandler::SetBuffer (a new Reverb over the response).
    pub fn SetBuffer(&mut self, buffer: Option<Arc<AudioBufferData>>) {
        self.responses.clear();
        self.pairs.clear();
        self.pairs_for_inputs = 0;
        let Some(buffer) = buffer else {
            return;
        };
        let scale = if self.normalize { NormalizationScale(&buffer) } else { 1.0 };
        self.responses = buffer
            .channels
            .iter()
            .map(|channel| PartitionedResponse::new(&channel[..buffer.length.min(channel.len())], scale))
            .collect();
    }

    // Reverb::Process's channel matrix for `inputs` channels.
    fn BuildPairs(&mut self, inputs: usize) {
        let responses = self.responses.len();
        let mut plan: Vec<(usize, usize, usize)> = Vec::new();
        match (responses, inputs) {
            (1, 1) => plan.push((0, 0, 0)),
            (1, _) => {
                plan.push((0, 0, 0));
                plan.push((1, 0, 1));
            }
            (2, 1) => {
                plan.push((0, 0, 0));
                plan.push((0, 1, 1));
            }
            (2, _) => {
                plan.push((0, 0, 0));
                plan.push((1, 1, 1));
            }
            (4, 1) => {
                plan.push((0, 0, 0));
                plan.push((0, 2, 0));
                plan.push((0, 1, 1));
                plan.push((0, 3, 1));
            }
            (4, _) => {
                plan.push((0, 0, 0));
                plan.push((1, 2, 0));
                plan.push((0, 1, 1));
                plan.push((1, 3, 1));
            }
            _ => {}
        }
        self.pairs = plan
            .into_iter()
            .map(|(input, response, output)| (input, response, output, self.responses[response].Convolver()))
            .collect();
        self.pairs_for_inputs = inputs;
    }

    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let input = &args.inputs[0];
        let output = &mut outputs[0];
        if self.responses.is_empty() {
            output.SetNumberOfChannels(1);
            output.Zero();
            return;
        }
        let inputs = input.NumberOfChannels().min(2);
        let channels = if inputs == 1 && self.responses.len() == 1 { 1 } else { 2 };
        output.SetNumberOfChannels(channels);
        output.Zero();
        if self.pairs_for_inputs != inputs {
            self.BuildPairs(inputs);
        }
        for (input_channel, _, output_channel, convolver) in &mut self.pairs {
            let source = input.Channel(*input_channel);
            convolver.Process(source, output.ChannelMut(*output_channel));
        }
    }
}
