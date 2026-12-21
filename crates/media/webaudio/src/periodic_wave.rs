//! Blink modules/webaudio/periodic_wave.cc (PeriodicWaveImpl): the
//! band-limited wave tables an OscillatorNode reads. A wave is stored as
//! `NumberOfRanges()` tables (kNumberOfOctaveBands = 3 per octave), each with
//! the partials that would alias above Nyquist culled for its pitch range;
//! the oscillator interpolates between the two tables around its
//! fundamental (WaveDataForFundamentalFrequency).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::fft::Fft;

const NUMBER_OF_OCTAVE_BANDS: f32 = 3.0;
const MAX_PERIODIC_WAVE_SIZE: usize = 16384;
const CENTS_PER_RANGE: f32 = 1200.0 / NUMBER_OF_OCTAVE_BANDS;

/// OscillatorHandler's basic shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OscillatorType {
    Sine,
    Square,
    Sawtooth,
    Triangle,
    Custom,
}

impl OscillatorType {
    pub fn Parse(text: &str) -> Option<Self> {
        Some(match text {
            "sine" => Self::Sine,
            "square" => Self::Square,
            "sawtooth" => Self::Sawtooth,
            "triangle" => Self::Triangle,
            "custom" => Self::Custom,
            _ => return None,
        })
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Sine => "sine",
            Self::Square => "square",
            Self::Sawtooth => "sawtooth",
            Self::Triangle => "triangle",
            Self::Custom => "custom",
        }
    }
}

/// PeriodicWaveImpl: the band-limited tables of one wave at one sample rate.
pub struct PeriodicWave {
    sample_rate: f32,
    size: usize,
    number_of_ranges: usize,
    lowest_fundamental_frequency: f32,
    rate_scale: f32,
    tables: Vec<Vec<f32>>,
}

impl PeriodicWave {
    fn Empty(sample_rate: f32) -> Self {
        // PeriodicWaveImpl::PeriodicWaveSize.
        let size = if sample_rate <= 24000.0 {
            2048
        } else if sample_rate <= 88200.0 {
            4096
        } else {
            MAX_PERIODIC_WAVE_SIZE
        };
        let nyquist = 0.5 * sample_rate;
        let max_partials = size / 2;
        Self {
            sample_rate,
            size,
            number_of_ranges: (0.5 + NUMBER_OF_OCTAVE_BANDS * (size as f32).log2()) as usize,
            lowest_fundamental_frequency: nyquist / max_partials as f32,
            rate_scale: size as f32 / sample_rate,
            tables: Vec::new(),
        }
    }

    /// PeriodicWave::Create over the given Fourier coefficients.
    pub fn FromCoefficients(sample_rate: f32, real: &[f32], imag: &[f32], disable_normalization: bool) -> Self {
        let mut wave = Self::Empty(sample_rate);
        wave.CreateBandLimitedTables(real, imag, disable_normalization);
        wave
    }

    /// The cached basic waveform of `kind` at `sample_rate`
    /// (BaseAudioContext::GetPeriodicWave keeps one per context; the tables
    /// depend only on the rate, so this cache is process-wide).
    pub fn Basic(kind: OscillatorType, sample_rate: f32) -> Arc<PeriodicWave> {
        static CACHE: OnceLock<Mutex<HashMap<(OscillatorType, u32), Arc<PeriodicWave>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(Default::default);
        let key = (kind, sample_rate.to_bits());
        if let Some(wave) = cache.lock().ok().and_then(|cache| cache.get(&key).cloned()) {
            return wave;
        }
        let mut wave = Self::Empty(sample_rate);
        wave.GenerateBasicWaveform(kind);
        let wave = Arc::new(wave);
        if let Ok(mut cache) = cache.lock() {
            cache.insert(key, wave.clone());
        }
        wave
    }

    pub fn Size(&self) -> usize {
        self.size
    }
    pub fn RateScale(&self) -> f32 {
        self.rate_scale
    }
    pub fn SampleRate(&self) -> f32 {
        self.sample_rate
    }

    fn MaxNumberOfPartials(&self) -> usize {
        self.size / 2
    }

    // PeriodicWaveImpl::NumberOfPartialsForRange.
    fn NumberOfPartialsForRange(&self, range_index: usize) -> usize {
        let cents_to_cull = range_index as f32 * CENTS_PER_RANGE;
        let culling_scale = 2f32.powf(-cents_to_cull / 1200.0);
        (culling_scale * self.MaxNumberOfPartials() as f32) as usize
    }

    // PeriodicWaveImpl::CreateBandLimitedTables. Each table is the real
    // series sum(real[n] cos(2 pi n k / N) + imag[n] sin(2 pi n k / N)) over
    // the kept partials (an inverse FFT of real[n] - i imag[n]); the first
    // range's peak sets the normalization unless it is disabled (then the
    // series is used as is).
    fn CreateBandLimitedTables(&mut self, real_data: &[f32], imag_data: &[f32], disable_normalization: bool) {
        let fft_size = self.size;
        let half_size = fft_size / 2;
        let number_of_components = real_data.len().min(imag_data.len()).min(half_size);
        let fft = Fft::new(fft_size);
        let mut normalization_scale = 1.0f32;
        self.tables.clear();
        for range_index in 0..self.number_of_ranges {
            let mut real = vec![0.0f32; fft_size];
            let mut imag = vec![0.0f32; fft_size];
            let number_of_partials = self.NumberOfPartialsForRange(range_index);
            let kept = number_of_components.min(number_of_partials + 1);
            for n in 1..kept {
                real[n] = real_data[n];
                imag[n] = -imag_data[n];
            }
            fft.Inverse(&mut real, &mut imag);
            if !disable_normalization && range_index == 0 {
                let max_value = real.iter().fold(0.0f32, |max, value| max.max(value.abs()));
                if max_value > 0.0 {
                    normalization_scale = 1.0 / max_value;
                }
            }
            for value in &mut real {
                *value *= normalization_scale;
            }
            self.tables.push(real);
        }
    }

    // PeriodicWaveImpl::GenerateBasicWaveform: the Fourier series of each
    // shape, normalized.
    fn GenerateBasicWaveform(&mut self, shape: OscillatorType) {
        let half_size = self.size / 2;
        let mut real = vec![0.0f32; half_size];
        let mut imag = vec![0.0f32; half_size];
        for n in 1..half_size {
            let pi_factor = 2.0 / (n as f32 * std::f32::consts::PI);
            let b = match shape {
                OscillatorType::Sine => {
                    if n == 1 {
                        1.0
                    } else {
                        0.0
                    }
                }
                OscillatorType::Square => {
                    if n & 1 == 1 {
                        2.0 * pi_factor
                    } else {
                        0.0
                    }
                }
                OscillatorType::Sawtooth => pi_factor * if n & 1 == 1 { 1.0 } else { -1.0 },
                OscillatorType::Triangle => {
                    if n & 1 == 1 {
                        2.0 * (pi_factor * pi_factor) * if ((n - 1) >> 1) & 1 == 1 { -1.0 } else { 1.0 }
                    } else {
                        0.0
                    }
                }
                OscillatorType::Custom => 0.0,
            };
            real[n] = 0.0;
            imag[n] = b;
        }
        self.CreateBandLimitedTables(&real, &imag, false);
    }

    /// PeriodicWaveImpl::WaveDataForFundamentalFrequency: the indices of the
    /// table with fewer partials ("lower") and more partials ("higher") and
    /// the interpolation factor between them.
    pub fn WaveDataForFundamentalFrequency(&self, fundamental_frequency: f32) -> (usize, usize, f32) {
        let frequency = fundamental_frequency.abs();
        let ratio = if frequency > 0.0 {
            frequency / self.lowest_fundamental_frequency
        } else {
            0.5
        };
        let cents_above_lowest_frequency = ratio.log2() * 1200.0;
        let mut pitch_range = 1.0 + cents_above_lowest_frequency / CENTS_PER_RANGE;
        pitch_range = pitch_range.max(0.0).min((self.number_of_ranges - 1) as f32);
        let range_index1 = pitch_range as usize;
        let range_index2 = if range_index1 < self.number_of_ranges - 1 {
            range_index1 + 1
        } else {
            range_index1
        };
        (range_index2, range_index1, pitch_range - range_index1 as f32)
    }

    pub fn Table(&self, index: usize) -> &[f32] {
        &self.tables[index]
    }
}
