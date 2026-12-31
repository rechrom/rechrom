//! Chromium base/rand_util.cc:133-229. Metric decisions on the scheduler
//! and tile paths share one sampler per thread. Only its first use after
//! initialization or a reseed needs host entropy.
#![allow(non_snake_case)]

use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};

static ALWAYS_SAMPLE: AtomicBool = AtomicBool::new(false);
static NEVER_SAMPLE: AtomicBool = AtomicBool::new(false);

/// For statistical sampling only. Never use this generator for tokens or IDs.
pub struct InsecureRandomGenerator {
    a: Cell<u64>,
    b: Cell<u64>,
}

impl InsecureRandomGenerator {
    const fn new() -> Self {
        Self {
            a: Cell::new(0),
            b: Cell::new(0),
        }
    }

    pub fn ReseedForTesting(&self, seed: u64) {
        assert_ne!(seed, 0);
        self.a.set(seed);
        self.b.set(seed);
    }

    // base/rand_util.cc:133-155. A zero pair marks the lazy seed edge.
    pub fn RandUint64(&self) -> u64 {
        let (mut t, mut s) = (self.a.get(), self.b.get());
        while t == 0 && s == 0 {
            t = getrandom::u64().expect("metric sampling entropy");
            s = getrandom::u64().expect("metric sampling entropy");
        }
        self.a.set(s);
        t ^= t << 23;
        t ^= t >> 17;
        t ^= s ^ (s >> 26);
        self.b.set(t);
        t.wrapping_add(s)
    }

    pub fn RandUint32(&self) -> u32 {
        (self.RandUint64() >> 32) as u32
    }

    pub fn RandDouble(&self) -> f64 {
        ((self.RandUint64() >> 11) as f64) * (1.0 / (1u64 << 53) as f64)
    }
}

pub struct MetricsSubSampler {
    generator: InsecureRandomGenerator,
}

impl MetricsSubSampler {
    pub const fn new() -> Self {
        Self {
            generator: InsecureRandomGenerator::new(),
        }
    }

    pub fn ShouldSample(&self, probability: f64) -> bool {
        if ALWAYS_SAMPLE.load(Ordering::Relaxed) {
            return true;
        }
        if NEVER_SAMPLE.load(Ordering::Relaxed) {
            return false;
        }
        assert!((0.0..=1.0).contains(&probability));
        self.generator.RandDouble() < probability
    }

    pub fn Reseed(&self) {
        self.generator.a.set(0);
        self.generator.b.set(0);
    }
}

// base/rand_util.cc:191-195,223-230. No allocation or destructor on a
// compositor thread, including a dedicated WebAssembly worker.
thread_local! {
    static SHARED: MetricsSubSampler = const { MetricsSubSampler::new() };
}

pub fn ShouldRecordSubsampledMetric(probability: f64) -> bool {
    SHARED.with(|sampler| sampler.ShouldSample(probability))
}

pub fn ReseedSharedMetricsSubsampler() {
    SHARED.with(MetricsSubSampler::Reseed);
}

pub struct ScopedAlwaysSampleForTesting;
impl ScopedAlwaysSampleForTesting {
    pub fn new() -> Self {
        debug_assert!(!ALWAYS_SAMPLE.load(Ordering::Relaxed));
        debug_assert!(!NEVER_SAMPLE.load(Ordering::Relaxed));
        ALWAYS_SAMPLE.store(true, Ordering::Relaxed);
        Self
    }
}
impl Drop for ScopedAlwaysSampleForTesting {
    fn drop(&mut self) {
        debug_assert!(ALWAYS_SAMPLE.load(Ordering::Relaxed));
        debug_assert!(!NEVER_SAMPLE.load(Ordering::Relaxed));
        ALWAYS_SAMPLE.store(false, Ordering::Relaxed);
    }
}

pub struct ScopedNeverSampleForTesting;
impl ScopedNeverSampleForTesting {
    pub fn new() -> Self {
        debug_assert!(!ALWAYS_SAMPLE.load(Ordering::Relaxed));
        debug_assert!(!NEVER_SAMPLE.load(Ordering::Relaxed));
        NEVER_SAMPLE.store(true, Ordering::Relaxed);
        Self
    }
}
impl Drop for ScopedNeverSampleForTesting {
    fn drop(&mut self) {
        debug_assert!(!ALWAYS_SAMPLE.load(Ordering::Relaxed));
        debug_assert!(NEVER_SAMPLE.load(Ordering::Relaxed));
        NEVER_SAMPLE.store(false, Ordering::Relaxed);
    }
}
