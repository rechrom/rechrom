//! media::AudioRendererAlgorithm (media/filters/audio_renderer_algorithm.cc
//! at 6c1d401f) with media/filters/wsola_internals.cc: the decoded-audio
//! queue AudioRendererImpl reads, played at the element's playbackRate.
//!
//! - preservesPitch true: rates near 1 pass through
//!   (FillBufferMode::kPassthrough); others run Waveform Similarity
//!   Overlap-and-Add (kWSOLA, translated below with its decimated + full
//!   similarity search).
//! - preservesPitch false: the queue is resampled by the rate
//!   (kResampler). Deviation: linear interpolation instead of
//!   MultiChannelResampler's SincResampler.
//!
//! The dot products are scalar (Chromium picks SSE / AVX2 / NEON).

use crate::audio_buffer_queue::{AudioBuffer, AudioBufferQueue};

// audio_renderer_algorithm.cc:54-65.
const OLA_WINDOW_SIZE_SECONDS: f64 = 0.020;
const WSOLA_SEARCH_INTERVAL_SECONDS: f64 = 0.030;
const MAX_CAPACITY_SECONDS: f64 = 3.0;
const STARTING_CAPACITY_SECONDS: f64 = 0.200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FillBufferMode {
    Passthrough,
    Resampler,
    Wsola,
}

type Interval = (i64, i64);

fn Bus(channels: usize, frames: usize) -> Vec<Vec<f32>> {
    vec![vec![0.0; frames]; channels]
}

fn TimeToFrames(seconds: f64, rate: u32) -> usize {
    (seconds * rate as f64).round() as usize
}

pub struct AudioRendererAlgorithm {
    channels: usize,
    samples_per_second: u32,
    audio_buffer: AudioBufferQueue,
    reached_end_of_stream: bool,
    preserves_pitch: bool,
    last_mode: Option<FillBufferMode>,

    capacity: usize,
    playback_threshold: usize,
    initial_capacity: usize,
    max_capacity: usize,
    min_playback_threshold: usize,

    // WSOLA state (audio_renderer_algorithm.h).
    output_time: f64,
    search_block_center_offset: i64,
    search_block_index: i64,
    num_candidate_blocks: usize,
    target_block_index: i64,
    ola_window_size: usize,
    ola_hop_size: usize,
    num_complete_frames: usize,
    ola_window: Vec<f32>,
    transition_window: Vec<f32>,
    wsola_output: Vec<Vec<f32>>,
    optimal_block: Vec<Vec<f32>>,
    search_block: Vec<Vec<f32>>,
    target_block: Vec<Vec<f32>>,

    // kResampler state: the fractional read position into the front frame.
    resample_position: f64,
}

impl AudioRendererAlgorithm {
    /// AudioRendererAlgorithm::Initialize (audio_renderer_algorithm.cc:
    /// 102-156) for `channels` at `sample_rate` with a hardware buffer of
    /// `frames_per_buffer`.
    pub fn new(channels: usize, sample_rate: u32, frames_per_buffer: usize) -> Self {
        let min_playback_threshold = frames_per_buffer * 2;
        let initial_capacity = min_playback_threshold.max(TimeToFrames(STARTING_CAPACITY_SECONDS, sample_rate));
        let max_capacity = initial_capacity.max(TimeToFrames(MAX_CAPACITY_SECONDS, sample_rate));
        let num_candidate_blocks = TimeToFrames(WSOLA_SEARCH_INTERVAL_SECONDS, sample_rate);
        let mut ola_window_size = TimeToFrames(OLA_WINDOW_SIZE_SECONDS, sample_rate);
        // Make sure window size is an even number.
        ola_window_size += ola_window_size & 1;
        let ola_hop_size = ola_window_size / 2;
        let search_block_center_offset = (num_candidate_blocks / 2 + (ola_window_size / 2 - 1)) as i64;
        Self {
            channels,
            samples_per_second: sample_rate,
            audio_buffer: AudioBufferQueue::default(),
            reached_end_of_stream: false,
            preserves_pitch: true,
            last_mode: None,
            capacity: initial_capacity,
            playback_threshold: initial_capacity,
            initial_capacity,
            max_capacity,
            min_playback_threshold,
            output_time: 0.0,
            search_block_center_offset,
            search_block_index: 0,
            num_candidate_blocks,
            target_block_index: 0,
            ola_window_size,
            ola_hop_size,
            num_complete_frames: 0,
            ola_window: Vec::new(),
            transition_window: Vec::new(),
            wsola_output: Vec::new(),
            optimal_block: Vec::new(),
            search_block: Vec::new(),
            target_block: Vec::new(),
            resample_position: 0.0,
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }
    pub fn samples_per_second(&self) -> u32 {
        self.samples_per_second
    }

    pub fn SetPreservesPitch(&mut self, preserves_pitch: bool) {
        self.preserves_pitch = preserves_pitch;
    }

    pub fn MarkEndOfStream(&mut self) {
        self.reached_end_of_stream = true;
    }
    pub fn ReachedEndOfStream(&self) -> bool {
        self.reached_end_of_stream
    }

    pub fn EnqueueBuffer(&mut self, buffer: AudioBuffer) {
        self.audio_buffer.Append(buffer);
    }

    /// AudioRendererAlgorithm::IsQueueAdequateForPlayback.
    pub fn IsQueueAdequateForPlayback(&self) -> bool {
        self.audio_buffer.frames() >= self.playback_threshold
    }
    /// AudioRendererAlgorithm::IsQueueFull.
    pub fn IsQueueFull(&self) -> bool {
        self.audio_buffer.frames() >= self.capacity
    }
    /// AudioRendererAlgorithm::IncreasePlaybackThreshold (after an
    /// underflow).
    pub fn IncreasePlaybackThreshold(&mut self) {
        self.capacity = (2 * self.capacity).min(self.max_capacity);
        self.playback_threshold = self.capacity;
    }
    /// AudioRendererAlgorithm::BufferedFrames.
    pub fn BufferedFrames(&self) -> usize {
        self.audio_buffer.frames()
    }
    pub fn FrontTimestamp(&self) -> Option<f64> {
        self.audio_buffer.FrontTimestamp()
    }

    /// AudioRendererAlgorithm::FlushBuffers (audio_renderer_algorithm.cc:
    /// 387-406).
    pub fn FlushBuffers(&mut self) {
        self.audio_buffer.Clear();
        self.output_time = 0.0;
        self.search_block_index = 0;
        self.target_block_index = 0;
        for channel in &mut self.wsola_output {
            channel.iter_mut().for_each(|sample| *sample = 0.0);
        }
        self.num_complete_frames = 0;
        self.resample_position = 0.0;
        self.reached_end_of_stream = false;
        self.capacity = self.initial_capacity;
        self.playback_threshold = self.initial_capacity;
        let _ = self.min_playback_threshold;
    }

    /// AudioRendererAlgorithm::FillBuffer (audio_renderer_algorithm.cc:
    /// 299-339): up to `requested_frames` frames into `dest` (planar,
    /// `channels` channels) at `dest_offset`; returns the frames written.
    pub fn FillBuffer(&mut self, dest: &mut [Vec<f32>], dest_offset: usize, requested_frames: usize, playback_rate: f64) -> usize {
        if playback_rate <= 0.0 {
            return 0;
        }
        let mode = self.ChooseBufferMode(playback_rate);
        self.SetFillBufferMode(mode);
        match mode {
            FillBufferMode::Passthrough => {
                let frames_to_copy = self.audio_buffer.frames().min(requested_frames);
                self.audio_buffer.ReadFrames(frames_to_copy, dest_offset, dest)
            }
            FillBufferMode::Resampler => self.ResampleAndFill(dest, dest_offset, requested_frames, playback_rate),
            FillBufferMode::Wsola => self.RunWsolaAndFill(dest, dest_offset, requested_frames, playback_rate),
        }
    }

    // audio_renderer_algorithm.cc:341-365.
    fn ChooseBufferMode(&self, playback_rate: f64) -> FillBufferMode {
        if !self.preserves_pitch {
            return FillBufferMode::Resampler;
        }
        let slower_step = (self.ola_window_size as f64 * playback_rate).ceil() as usize;
        let faster_step = (self.ola_window_size as f64 / playback_rate).ceil() as usize;
        if self.ola_window_size <= faster_step && slower_step >= self.ola_window_size {
            return FillBufferMode::Passthrough;
        }
        FillBufferMode::Wsola
    }

    // audio_renderer_algorithm.cc:367-385.
    fn SetFillBufferMode(&mut self, mode: FillBufferMode) {
        if self.last_mode == Some(mode) {
            return;
        }
        if self.last_mode == Some(FillBufferMode::Wsola) {
            self.output_time = 0.0;
            self.search_block_index = 0;
            self.target_block_index = 0;
            for channel in &mut self.wsola_output {
                channel.iter_mut().for_each(|sample| *sample = 0.0);
            }
            self.num_complete_frames = 0;
        }
        self.resample_position = 0.0;
        self.last_mode = Some(mode);
    }

    /// ResampleAndFill (audio_renderer_algorithm.cc:185-237) with linear
    /// interpolation: output frame n reads the queue at the fractional
    /// position advanced by `playback_rate` per frame.
    fn ResampleAndFill(&mut self, dest: &mut [Vec<f32>], dest_offset: usize, requested_frames: usize, playback_rate: f64) -> usize {
        let channels = self.channels;
        let mut produced = 0usize;
        let mut pair = Bus(channels, 2);
        while produced < requested_frames {
            let available = self.audio_buffer.frames();
            let needed = self.resample_position.floor() as usize + 2;
            if available < needed {
                if !(self.reached_end_of_stream && available > self.resample_position.floor() as usize) {
                    break;
                }
            }
            let index = self.resample_position.floor() as usize;
            let fraction = (self.resample_position - index as f64) as f32;
            let peeked = self.audio_buffer.PeekFrames(2, index, 0, &mut pair);
            for (channel, frames) in pair.iter().enumerate().take(channels) {
                let first = frames[0];
                let second = if peeked > 1 { frames[1] } else { first };
                if let Some(out) = dest.get_mut(channel) {
                    if dest_offset + produced < out.len() {
                        out[dest_offset + produced] = first + (second - first) * fraction;
                    }
                }
            }
            produced += 1;
            self.resample_position += playback_rate;
            let consumed = self.resample_position.floor() as usize;
            if consumed > 0 {
                let consumed = consumed.min(self.audio_buffer.frames());
                self.audio_buffer.SeekFrames(consumed);
                self.resample_position -= consumed as f64;
            }
        }
        produced
    }

    // audio_renderer_algorithm.cc:239-297.
    fn RunWsolaAndFill(&mut self, dest: &mut [Vec<f32>], dest_offset: usize, requested_frames: usize, playback_rate: f64) -> usize {
        if self.ola_window.is_empty() {
            self.ola_window = PeriodicHanningWindow(self.ola_window_size);
            self.transition_window = PeriodicHanningWindow(self.ola_window_size * 2);
            self.wsola_output = Bus(self.channels, self.ola_window_size + self.ola_hop_size);
            self.optimal_block = Bus(self.channels, self.ola_window_size);
            self.search_block = Bus(self.channels, self.num_candidate_blocks + (self.ola_window_size - 1));
            self.target_block = Bus(self.channels, self.ola_window_size);
        }
        let mut rendered_frames = 0;
        loop {
            rendered_frames += self.WriteCompletedFramesTo(requested_frames - rendered_frames, dest_offset + rendered_frames, dest);
            if !(rendered_frames < requested_frames && self.RunOneWsolaIteration(playback_rate)) {
                break;
            }
        }
        rendered_frames
    }

    // audio_renderer_algorithm.cc:507-512.
    fn CanPerformWsola(&self) -> bool {
        let search_block_size = (self.num_candidate_blocks + (self.ola_window_size - 1)) as i64;
        let frames = self.audio_buffer.frames() as i64;
        self.target_block_index + self.ola_window_size as i64 <= frames
            && self.search_block_index + search_block_size <= frames
    }

    // audio_renderer_algorithm.cc:514-544.
    fn RunOneWsolaIteration(&mut self, playback_rate: f64) -> bool {
        if !self.CanPerformWsola() {
            return false;
        }
        self.GetOptimalBlock();
        let hop = self.ola_hop_size;
        let complete = self.num_complete_frames;
        for k in 0..self.channels {
            let optimal = &self.optimal_block[k];
            let output = &mut self.wsola_output[k];
            for n in 0..hop {
                output[complete + n] =
                    output[complete + n] * self.ola_window[hop + n] + optimal[n] * self.ola_window[n];
            }
            // Copy the second half to the output.
            output[complete + hop..complete + 2 * hop].copy_from_slice(&optimal[hop..2 * hop]);
        }
        self.num_complete_frames += hop;
        self.UpdateOutputTime(playback_rate, hop as f64);
        self.RemoveOldInputFrames(playback_rate);
        true
    }

    // audio_renderer_algorithm.cc:546-553.
    fn UpdateOutputTime(&mut self, playback_rate: f64, time_change: f64) {
        self.output_time += time_change;
        let search_block_center_index = (self.output_time * playback_rate + 0.5) as i64;
        self.search_block_index = search_block_center_index - self.search_block_center_offset;
    }

    // audio_renderer_algorithm.cc:555-570.
    fn RemoveOldInputFrames(&mut self, playback_rate: f64) {
        let earliest_used_index = self.target_block_index.min(self.search_block_index);
        if earliest_used_index <= 0 {
            return;
        }
        self.audio_buffer.SeekFrames(earliest_used_index as usize);
        self.target_block_index -= earliest_used_index;
        let output_time_change = earliest_used_index as f64 / playback_rate;
        self.UpdateOutputTime(playback_rate, -output_time_change);
    }

    // audio_renderer_algorithm.cc:572-592.
    fn WriteCompletedFramesTo(&mut self, requested_frames: usize, dest_offset: usize, dest: &mut [Vec<f32>]) -> usize {
        let rendered_frames = self.num_complete_frames.min(requested_frames);
        if rendered_frames == 0 {
            return 0;
        }
        for (channel, output) in self.wsola_output.iter_mut().enumerate() {
            if let Some(out) = dest.get_mut(channel) {
                let end = (dest_offset + rendered_frames).min(out.len());
                if dest_offset < end {
                    out[dest_offset..end].copy_from_slice(&output[..end - dest_offset]);
                }
            }
            // Remove the frames which are read.
            output.copy_within(rendered_frames.., 0);
            let len = output.len();
            output[len - rendered_frames..].iter_mut().for_each(|sample| *sample = 0.0);
        }
        self.num_complete_frames -= rendered_frames;
        rendered_frames
    }

    // audio_renderer_algorithm.cc:594-600.
    fn TargetIsWithinSearchRegion(&self) -> bool {
        let search_block_size = (self.num_candidate_blocks + (self.ola_window_size - 1)) as i64;
        self.target_block_index >= self.search_block_index
            && self.target_block_index + self.ola_window_size as i64 <= self.search_block_index + search_block_size
    }

    // audio_renderer_algorithm.cc:602-654.
    fn GetOptimalBlock(&mut self) {
        // An interval around last optimal block which is excluded from the
        // search (reduces the buzzy sound).
        const EXCLUDE_INTERVAL_LENGTH_FRAMES: i64 = 160;
        let optimal_index;
        if self.TargetIsWithinSearchRegion() {
            optimal_index = self.target_block_index;
            let mut block = std::mem::take(&mut self.optimal_block);
            self.PeekAudioWithZeroPrepend(optimal_index, &mut block);
            self.optimal_block = block;
        } else {
            let mut target = std::mem::take(&mut self.target_block);
            self.PeekAudioWithZeroPrepend(self.target_block_index, &mut target);
            self.target_block = target;
            let mut search = std::mem::take(&mut self.search_block);
            self.PeekAudioWithZeroPrepend(self.search_block_index, &mut search);
            self.search_block = search;
            let last_optimal = self.target_block_index - self.ola_hop_size as i64 - self.search_block_index;
            let exclude_interval = (
                last_optimal - EXCLUDE_INTERVAL_LENGTH_FRAMES / 2,
                last_optimal + EXCLUDE_INTERVAL_LENGTH_FRAMES / 2,
            );
            let relative = OptimalIndex(&self.search_block, &self.target_block, exclude_interval);
            optimal_index = relative as i64 + self.search_block_index;
            let mut block = std::mem::take(&mut self.optimal_block);
            self.PeekAudioWithZeroPrepend(optimal_index, &mut block);
            self.optimal_block = block;
            // Transition from the target block (best continuation) to the
            // optimal block.
            let window = self.ola_window_size;
            for k in 0..self.channels {
                let optimal = &mut self.optimal_block[k];
                let target = &self.target_block[k];
                for n in 0..window {
                    optimal[n] = optimal[n] * self.transition_window[n] + target[n] * self.transition_window[window + n];
                }
            }
        }
        // Next target is one hop ahead of the current optimal.
        self.target_block_index = optimal_index + self.ola_hop_size as i64;
    }

    // audio_renderer_algorithm.cc:656-672.
    fn PeekAudioWithZeroPrepend(&mut self, read_offset_frames: i64, dest: &mut [Vec<f32>]) {
        let frames = dest.first().map_or(0, Vec::len);
        let mut read_offset = read_offset_frames;
        let mut write_offset = 0usize;
        let mut num_frames_to_read = frames;
        if read_offset < 0 {
            let zeros = ((-read_offset) as usize).min(num_frames_to_read);
            read_offset = 0;
            num_frames_to_read -= zeros;
            write_offset = zeros;
            for channel in dest.iter_mut() {
                channel[..zeros].iter_mut().for_each(|sample| *sample = 0.0);
            }
        }
        self.audio_buffer.PeekFrames(num_frames_to_read, read_offset as usize, write_offset, dest);
    }
}

// wsola_internals.cc:36-38. Interval's ints compare as size_t in Chromium:
// a negative bound wraps.
fn InInterval(n: usize, q: Interval) -> bool {
    n as u64 >= q.0 as u64 && n as u64 <= q.1 as u64
}

// wsola_internals.cc:40-52.
fn MultiChannelSimilarityMeasure(dot_prod_a_b: &[f32], energy_a: &[f32], energy_b: &[f32]) -> f32 {
    const EPSILON: f32 = 1e-12;
    let mut similarity_measure = 0.0f32;
    for n in 0..dot_prod_a_b.len() {
        similarity_measure += dot_prod_a_b[n] / (energy_a[n] * energy_b[n] + EPSILON).sqrt();
    }
    similarity_measure
}

// wsola_internals.cc:194-210 (MultiChannelDotProduct_C).
fn MultiChannelDotProduct(
    a: &[Vec<f32>],
    frame_offset_a: usize,
    b: &[Vec<f32>],
    frame_offset_b: usize,
    num_frames: usize,
    dot_product: &mut [f32],
) {
    for (k, product) in dot_product.iter_mut().enumerate() {
        let ch_a = &a[k][frame_offset_a..frame_offset_a + num_frames];
        let ch_b = &b[k][frame_offset_b..frame_offset_b + num_frames];
        *product = ch_a.iter().zip(ch_b).map(|(x, y)| x * y).sum();
    }
}

// wsola_internals.cc:244-269.
fn MultiChannelMovingBlockEnergies(input: &[Vec<f32>], frames_per_block: usize, energy: &mut [f32]) {
    let frames = input.first().map_or(0, Vec::len);
    let num_blocks = frames - (frames_per_block - 1);
    let channels = input.len();
    for (k, channel) in input.iter().enumerate() {
        energy[k] = channel[..frames_per_block].iter().map(|x| x * x).sum();
        for n in 1..num_blocks {
            let slide_out = channel[n - 1];
            let slide_in = channel[n - 1 + frames_per_block];
            energy[k + n * channels] = energy[k + (n - 1) * channels] - slide_out * slide_out + slide_in * slide_in;
        }
    }
}

// wsola_internals.cc:276-292.
fn QuadraticInterpolation(y: &[f32; 3]) -> (f32, f32) {
    let a = 0.5 * (y[2] + y[0]) - y[1];
    let b = 0.5 * (y[2] - y[0]);
    let c = y[1];
    if a == 0.0 {
        (0.0, y[1])
    } else {
        let ext = -b / (2.0 * a);
        (ext, a * ext * ext + b * ext + c)
    }
}

// wsola_internals.cc:294-373.
fn DecimatedSearch(
    decimation: usize,
    exclude_interval: Interval,
    target_block: &[Vec<f32>],
    search_segment: &[Vec<f32>],
    energy_target_block: &[f32],
    energy_candidate_blocks: &[f32],
) -> usize {
    let channels = search_segment.len();
    let block_size = target_block.first().map_or(0, Vec::len);
    let num_candidate_blocks = search_segment.first().map_or(0, Vec::len) - (block_size - 1);
    let mut dot_prod = vec![0.0f32; channels];
    let mut similarity = [0.0f32; 3];
    let measure = |dot: &[f32], n: usize| {
        MultiChannelSimilarityMeasure(dot, energy_target_block, &energy_candidate_blocks[n * channels..n * channels + channels])
    };

    let mut n = 0usize;
    MultiChannelDotProduct(target_block, 0, search_segment, n, block_size, &mut dot_prod);
    similarity[0] = measure(&dot_prod, n);
    let mut best_similarity = similarity[0];
    let mut optimal_index = 0usize;

    n += decimation;
    if n >= num_candidate_blocks {
        return 0;
    }
    MultiChannelDotProduct(target_block, 0, search_segment, n, block_size, &mut dot_prod);
    similarity[1] = measure(&dot_prod, n);

    n += decimation;
    if n >= num_candidate_blocks {
        return if similarity[1] > similarity[0] { decimation } else { 0 };
    }

    while n < num_candidate_blocks {
        MultiChannelDotProduct(target_block, 0, search_segment, n, block_size, &mut dot_prod);
        similarity[2] = measure(&dot_prod, n);
        if (similarity[1] > similarity[0] && similarity[1] >= similarity[2])
            || (similarity[1] >= similarity[0] && similarity[1] > similarity[2])
        {
            let (normalized_candidate_index, candidate_similarity) = QuadraticInterpolation(&similarity);
            let candidate_index =
                n as i64 - decimation as i64 + (normalized_candidate_index * decimation as f32 + 0.5) as i64;
            if candidate_similarity > best_similarity && !InInterval(candidate_index as usize, exclude_interval) {
                optimal_index = candidate_index as usize;
                best_similarity = candidate_similarity;
            }
        } else if n + decimation >= num_candidate_blocks
            && similarity[2] > best_similarity
            && !InInterval(n, exclude_interval)
        {
            optimal_index = n;
            best_similarity = similarity[2];
        }
        similarity[0] = similarity[1];
        similarity[1] = similarity[2];
        n += decimation;
    }
    optimal_index
}

// wsola_internals.cc:375-407.
fn FullSearch(
    low_limit: usize,
    high_limit: usize,
    exclude_interval: Interval,
    target_block: &[Vec<f32>],
    search_block: &[Vec<f32>],
    energy_target_block: &[f32],
    energy_candidate_blocks: &[f32],
) -> usize {
    let channels = search_block.len();
    let block_size = target_block.first().map_or(0, Vec::len);
    let mut dot_prod = vec![0.0f32; channels];
    let mut best_similarity = f32::MIN_POSITIVE;
    let mut optimal_index = 0usize;
    for n in low_limit..=high_limit {
        if InInterval(n, exclude_interval) {
            continue;
        }
        MultiChannelDotProduct(target_block, 0, search_block, n, block_size, &mut dot_prod);
        let similarity = MultiChannelSimilarityMeasure(
            &dot_prod,
            energy_target_block,
            &energy_candidate_blocks[n * channels..n * channels + channels],
        );
        if similarity > best_similarity {
            best_similarity = similarity;
            optimal_index = n;
        }
    }
    optimal_index
}

// wsola_internals.cc:409-450.
fn OptimalIndex(search_block: &[Vec<f32>], target_block: &[Vec<f32>], exclude_interval: Interval) -> usize {
    const SEARCH_DECIMATION: usize = 5;
    let channels = search_block.len();
    let target_size = target_block.first().map_or(0, Vec::len);
    let num_candidate_blocks = search_block.first().map_or(0, Vec::len) - (target_size - 1);
    let mut energy_target_block = vec![0.0f32; channels];
    let mut energy_candidate_blocks = vec![0.0f32; channels * num_candidate_blocks];
    MultiChannelMovingBlockEnergies(search_block, target_size, &mut energy_candidate_blocks);
    MultiChannelDotProduct(target_block, 0, target_block, 0, target_size, &mut energy_target_block);
    let optimal_index = DecimatedSearch(
        SEARCH_DECIMATION,
        exclude_interval,
        target_block,
        search_block,
        &energy_target_block,
        &energy_candidate_blocks,
    );
    let lim_low = optimal_index.saturating_sub(SEARCH_DECIMATION);
    let lim_high = (num_candidate_blocks - 1).min(optimal_index + SEARCH_DECIMATION);
    FullSearch(
        lim_low,
        lim_high,
        exclude_interval,
        target_block,
        search_block,
        &energy_target_block,
        &energy_candidate_blocks,
    )
}

// wsola_internals.cc:452-457.
fn PeriodicHanningWindow(size: usize) -> Vec<f32> {
    let scale = 2.0 * std::f32::consts::PI / size as f32;
    (0..size).map(|n| 0.5 * (1.0 - (n as f32 * scale).cos())).collect()
}
