//! Blink platform/audio/fft_frame.cc's transform: an in-place radix-2
//! complex FFT (Blink runs rustfft / pffft behind FFTFrame; this is the
//! plain Cooley-Tukey form). `Forward` computes X[k] = sum x[n] e^{-2 pi i
//! nk/N}, `Inverse` the unnormalized sum with e^{+2 pi i nk/N}.

pub struct Fft {
    size: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
    reverse: Vec<u32>,
}

impl Fft {
    /// `size` must be a power of two (>= 2).
    pub fn new(size: usize) -> Self {
        assert!(size.is_power_of_two() && size >= 2);
        let bits = size.trailing_zeros();
        let reverse = (0..size as u32)
            .map(|index| index.reverse_bits() >> (32 - bits))
            .collect();
        let half = size / 2;
        let cos = (0..half)
            .map(|k| (2.0 * std::f64::consts::PI * k as f64 / size as f64).cos())
            .collect();
        let sin = (0..half)
            .map(|k| (2.0 * std::f64::consts::PI * k as f64 / size as f64).sin())
            .collect();
        Self {
            size,
            cos,
            sin,
            reverse,
        }
    }

    pub fn Size(&self) -> usize {
        self.size
    }

    pub fn Forward(&self, real: &mut [f32], imag: &mut [f32]) {
        self.Transform(real, imag, false);
    }

    pub fn Inverse(&self, real: &mut [f32], imag: &mut [f32]) {
        self.Transform(real, imag, true);
    }

    fn Transform(&self, real: &mut [f32], imag: &mut [f32], inverse: bool) {
        let n = self.size;
        debug_assert!(real.len() >= n && imag.len() >= n);
        for i in 0..n {
            let j = self.reverse[i] as usize;
            if j > i {
                real.swap(i, j);
                imag.swap(i, j);
            }
        }
        let sign = if inverse { 1.0 } else { -1.0 };
        let mut length = 2;
        while length <= n {
            let half = length / 2;
            let step = n / length;
            let mut start = 0;
            while start < n {
                for k in 0..half {
                    let w_re = self.cos[k * step];
                    let w_im = sign * self.sin[k * step];
                    let a = start + k;
                    let b = a + half;
                    let (br, bi) = (real[b] as f64, imag[b] as f64);
                    let t_re = br * w_re - bi * w_im;
                    let t_im = br * w_im + bi * w_re;
                    let (ar, ai) = (real[a] as f64, imag[a] as f64);
                    real[b] = (ar - t_re) as f32;
                    imag[b] = (ai - t_im) as f32;
                    real[a] = (ar + t_re) as f32;
                    imag[a] = (ai + t_im) as f32;
                }
                start += length;
            }
            length *= 2;
        }
    }
}
