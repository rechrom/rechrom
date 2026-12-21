//! DynamicsCompressorHandler over platform/audio/dynamics_compressor.cc
//! (DynamicsCompressor::Process: the static knee curve, the 32-frame
//! envelope divisions, the 6 ms pre-delay and the metering gain read back
//! as `reduction`).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use super::RenderArgs;
use crate::audio_bus::{AudioBus, DecibelsToLinear, DiscreteTimeConstantForSampleRate, LinearToDecibels, RENDER_QUANTUM_FRAMES};

const METERING_RELEASE_TIME_CONSTANT: f64 = 0.325;
const PRE_DELAY: f32 = 0.006;
const RELEASE_ZONE1: f32 = 0.09;
const RELEASE_ZONE2: f32 = 0.16;
const RELEASE_ZONE3: f32 = 0.42;
const RELEASE_ZONE4: f32 = 0.98;
const SAT_RELEASE_TIME: f32 = 0.0025;
const MAX_PRE_DELAY_FRAMES: usize = 1024;
const MAX_PRE_DELAY_FRAMES_MASK: usize = MAX_PRE_DELAY_FRAMES - 1;
const DEFAULT_PRE_DELAY_FRAMES: usize = 256;
const NUMBER_OF_DIVISION_FRAMES: usize = 32;

fn EnsureFinite(x: f32, default_value: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        default_value
    }
}

/// DynamicsCompressor (two channels, as DynamicsCompressorHandler creates
/// it).
pub(crate) struct DynamicsCompressorKernel {
    sample_rate: f32,
    /// The `reduction` attribute's value (f32 bits), read by the control
    /// thread.
    pub reduction: Arc<AtomicU32>,
    pre_delay_buffers: [Vec<f32>; 2],
    pre_delay_read_index: usize,
    pre_delay_write_index: usize,
    last_pre_delay_frames: usize,
    detector_average: f32,
    compressor_gain: f32,
    metering_gain: f32,
    metering_release_k: f32,
    db_max_attack_compression_diff: f32,
    ratio: f32,
    slope: f32,
    linear_threshold: f32,
    db_threshold: f32,
    db_knee: f32,
    knee_threshold: f32,
    db_knee_threshold: f32,
    db_yknee_threshold: f32,
    knee: f32,
}

impl DynamicsCompressorKernel {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            reduction: Arc::new(AtomicU32::new(0f32.to_bits())),
            pre_delay_buffers: [vec![0.0; MAX_PRE_DELAY_FRAMES], vec![0.0; MAX_PRE_DELAY_FRAMES]],
            pre_delay_read_index: 0,
            pre_delay_write_index: DEFAULT_PRE_DELAY_FRAMES,
            last_pre_delay_frames: DEFAULT_PRE_DELAY_FRAMES,
            detector_average: 0.0,
            compressor_gain: 1.0,
            metering_gain: 1.0,
            metering_release_k: DiscreteTimeConstantForSampleRate(METERING_RELEASE_TIME_CONSTANT, sample_rate as f64) as f32,
            db_max_attack_compression_diff: -1.0,
            ratio: -1.0,
            slope: -1.0,
            linear_threshold: -1.0,
            db_threshold: -1.0,
            db_knee: -1.0,
            knee_threshold: -1.0,
            db_knee_threshold: -1.0,
            db_yknee_threshold: -1.0,
            knee: -1.0,
        }
    }

    fn KneeCurve(&self, x: f32, k: f32) -> f32 {
        if x < self.linear_threshold {
            return x;
        }
        self.linear_threshold + (1.0 - (-(k as f64) * (x - self.linear_threshold) as f64).exp() as f32) / k
    }

    fn Saturate(&self, x: f32, k: f32) -> f32 {
        if x < self.knee_threshold {
            return self.KneeCurve(x, k);
        }
        let db_x = LinearToDecibels(x);
        let db_y = self.db_yknee_threshold + self.slope * (db_x - self.db_knee_threshold);
        DecibelsToLinear(db_y)
    }

    fn KAtSlope(&self, desired_slope: f32) -> f32 {
        let db_x = self.db_threshold + self.db_knee;
        let x = DecibelsToLinear(db_x);
        let mut x2 = 1.0f32;
        let mut db_x2 = 0.0f32;
        if !(x < self.linear_threshold) {
            x2 = x * 1.001;
            db_x2 = LinearToDecibels(x2);
        }
        let (mut min_k, mut max_k, mut k) = (0.1f32, 10000.0f32, 5.0f32);
        let mut slope = 1.0f32;
        for _ in 0..15 {
            if !(x < self.linear_threshold) {
                let db_y = LinearToDecibels(self.KneeCurve(x, k));
                let db_y2 = LinearToDecibels(self.KneeCurve(x2, k));
                slope = (db_y2 - db_y) / (db_x2 - db_x);
            }
            if slope < desired_slope {
                max_k = k;
            } else {
                min_k = k;
            }
            k = (min_k * max_k).sqrt();
        }
        k
    }

    fn UpdateStaticCurveParameters(&mut self, db_threshold: f32, db_knee: f32, ratio: f32) -> f32 {
        if db_threshold != self.db_threshold || db_knee != self.db_knee || ratio != self.ratio {
            self.db_threshold = db_threshold;
            self.linear_threshold = DecibelsToLinear(db_threshold);
            self.db_knee = db_knee;
            self.ratio = ratio;
            self.slope = 1.0 / ratio;
            let k = self.KAtSlope(1.0 / ratio);
            self.db_knee_threshold = db_threshold + db_knee;
            self.knee_threshold = DecibelsToLinear(self.db_knee_threshold);
            self.db_yknee_threshold = LinearToDecibels(self.KneeCurve(self.knee_threshold, k));
            self.knee = k;
        }
        self.knee
    }

    fn SetPreDelayTime(&mut self, pre_delay_time: f32) {
        let frames = ((pre_delay_time * self.sample_rate) as usize).min(MAX_PRE_DELAY_FRAMES - 1);
        if self.last_pre_delay_frames != frames {
            self.last_pre_delay_frames = frames;
            for buffer in &mut self.pre_delay_buffers {
                buffer.iter_mut().for_each(|sample| *sample = 0.0);
            }
            self.pre_delay_read_index = 0;
            self.pre_delay_write_index = frames;
        }
    }

    pub fn Process(&mut self, args: &mut RenderArgs<'_>, outputs: &mut [AudioBus]) {
        let source = &args.inputs[0];
        let destination = &mut outputs[0];
        destination.SetNumberOfChannels(2);
        let number_of_source_channels = source.NumberOfChannels();
        let db_threshold = args.params[0].Final();
        let db_knee = args.params[1].Final();
        let ratio = args.params[2].Final();
        let attack_time = args.params[3].Final();
        let release_time = args.params[4].Final();
        let sample_rate = self.sample_rate;
        let k = self.UpdateStaticCurveParameters(db_threshold, db_knee, ratio);
        let linear_post_gain = (1.0 / self.Saturate(1.0, k)).powf(0.6);
        let attack_frames = attack_time.max(0.001) * sample_rate;
        let release_frames = sample_rate * release_time;
        let sat_release_frames = SAT_RELEASE_TIME * sample_rate;
        let a_base = 0.9999999999999998f32 * RELEASE_ZONE1 + 1.8432219684323923e-16 * RELEASE_ZONE2
            - 1.9373394351676423e-16 * RELEASE_ZONE3
            + 8.824516011816245e-18 * RELEASE_ZONE4;
        let b_base = -1.5788320352845888f32 * RELEASE_ZONE1 + 2.3305837032074286 * RELEASE_ZONE2
            - 0.9141194204840429 * RELEASE_ZONE3
            + 0.1623677525612032 * RELEASE_ZONE4;
        let c_base = 0.5334142869106424f32 * RELEASE_ZONE1 - 1.272736789213631 * RELEASE_ZONE2
            + 0.9258856042207512 * RELEASE_ZONE3
            - 0.18656310191776226 * RELEASE_ZONE4;
        let d_base = 0.08783463138207234f32 * RELEASE_ZONE1 - 0.1694162967925622 * RELEASE_ZONE2
            + 0.08588057951595272 * RELEASE_ZONE3
            - 0.00429891410546283 * RELEASE_ZONE4;
        let e_base = -0.042416883008123074f32 * RELEASE_ZONE1 + 0.1115693827987602 * RELEASE_ZONE2
            - 0.09764676325265872 * RELEASE_ZONE3
            + 0.028494263462021576 * RELEASE_ZONE4;
        let (a, b, c, d, e) = (
            release_frames * a_base,
            release_frames * b_base,
            release_frames * c_base,
            release_frames * d_base,
            release_frames * e_base,
        );
        self.SetPreDelayTime(PRE_DELAY);
        let frames_to_process = RENDER_QUANTUM_FRAMES;
        let mut frame_index = 0;
        while frame_index < frames_to_process {
            self.detector_average = EnsureFinite(self.detector_average, 1.0);
            let desired_gain = self.detector_average;
            let scaled_desired_gain = desired_gain.asin() / std::f32::consts::FRAC_PI_2;
            let is_releasing = scaled_desired_gain > self.compressor_gain;
            let mut db_compression_diff = if scaled_desired_gain == 0.0 {
                if is_releasing {
                    -1.0
                } else {
                    1.0
                }
            } else {
                LinearToDecibels(self.compressor_gain / scaled_desired_gain)
            };
            let envelope_rate = if is_releasing {
                self.db_max_attack_compression_diff = -1.0;
                db_compression_diff = EnsureFinite(db_compression_diff, -1.0);
                let mut x = db_compression_diff.clamp(-12.0, 0.0);
                x = 0.25 * (x + 12.0);
                let x2 = x * x;
                let x3 = x2 * x;
                let x4 = x2 * x2;
                let calc_release_frames = a + b * x + c * x2 + d * x3 + e * x4;
                let db_per_frame = 5.0 / calc_release_frames;
                DecibelsToLinear(db_per_frame)
            } else {
                db_compression_diff = EnsureFinite(db_compression_diff, 1.0);
                if self.db_max_attack_compression_diff == -1.0 || self.db_max_attack_compression_diff < db_compression_diff {
                    self.db_max_attack_compression_diff = db_compression_diff;
                }
                let db_eff_atten_diff = self.db_max_attack_compression_diff.max(0.5);
                let x = 0.25 / db_eff_atten_diff;
                1.0 - x.powf(1.0 / attack_frames)
            };
            let mut pre_delay_read_index = self.pre_delay_read_index;
            let mut pre_delay_write_index = self.pre_delay_write_index;
            let mut detector_average = self.detector_average;
            let mut compressor_gain = self.compressor_gain;
            let loop_frames = NUMBER_OF_DIVISION_FRAMES.min(frames_to_process - frame_index);
            for _ in 0..loop_frames {
                let mut compressor_input = 0.0f32;
                for j in 0..2 {
                    let channel = if number_of_source_channels > j { j } else { 0 };
                    let undelayed = source.Channel(channel)[frame_index];
                    self.pre_delay_buffers[j][pre_delay_write_index] = undelayed;
                    let abs_undelayed = undelayed.abs();
                    if compressor_input < abs_undelayed {
                        compressor_input = abs_undelayed;
                    }
                }
                let abs_input = compressor_input.abs();
                let shaped_input = self.Saturate(abs_input, k);
                let attenuation = if abs_input <= 0.0001 { 1.0 } else { shaped_input / abs_input };
                let db_attenuation = (-LinearToDecibels(attenuation)).max(2.0);
                let db_per_frame = db_attenuation / sat_release_frames;
                let sat_release_rate = DecibelsToLinear(db_per_frame) - 1.0;
                let is_release = attenuation > detector_average;
                let rate = if is_release { sat_release_rate } else { 1.0 };
                detector_average += (attenuation - detector_average) * rate;
                detector_average = EnsureFinite(detector_average.min(1.0), 1.0);
                if envelope_rate < 1.0 {
                    compressor_gain += (scaled_desired_gain - compressor_gain) * envelope_rate;
                } else {
                    compressor_gain = (compressor_gain * envelope_rate).min(1.0);
                }
                let post_warp_compressor_gain = ((std::f32::consts::FRAC_PI_2 * compressor_gain) as f64).sin() as f32;
                let total_gain = linear_post_gain * post_warp_compressor_gain;
                let db_real_gain = LinearToDecibels(post_warp_compressor_gain);
                if db_real_gain < self.metering_gain {
                    self.metering_gain = db_real_gain;
                } else {
                    self.metering_gain += (db_real_gain - self.metering_gain) * self.metering_release_k;
                }
                for j in 0..2 {
                    destination.ChannelMut(j)[frame_index] = self.pre_delay_buffers[j][pre_delay_read_index] * total_gain;
                }
                frame_index += 1;
                pre_delay_read_index = (pre_delay_read_index + 1) & MAX_PRE_DELAY_FRAMES_MASK;
                pre_delay_write_index = (pre_delay_write_index + 1) & MAX_PRE_DELAY_FRAMES_MASK;
            }
            self.pre_delay_read_index = pre_delay_read_index;
            self.pre_delay_write_index = pre_delay_write_index;
            self.detector_average = FlushDenormal(detector_average);
            self.compressor_gain = FlushDenormal(compressor_gain);
        }
        self.reduction.store(self.metering_gain.to_bits(), Ordering::Relaxed);
    }
}

fn FlushDenormal(value: f32) -> f32 {
    if value.is_subnormal() {
        0.0
    } else {
        value
    }
}
