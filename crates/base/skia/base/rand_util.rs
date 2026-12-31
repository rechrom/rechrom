// Share Chromium's metric sampling state and testing overrides with cc.
pub use browser_tracing::metrics::{
    InsecureRandomGenerator, MetricsSubSampler, ReseedSharedMetricsSubsampler,
    ScopedAlwaysSampleForTesting, ScopedNeverSampleForTesting, ShouldRecordSubsampledMetric,
};

// Source: base/rand_util.cc:33-37, actual entropy producer called only on the original lazy-seed edge.
pub unsafe fn RandUint64() -> u64 {
    let mut number = core::mem::MaybeUninit::<u64>::uninit();
    super::rand_util_posix::RandBytes(number.as_mut_ptr().cast(), 8);
    number.assume_init()
}
