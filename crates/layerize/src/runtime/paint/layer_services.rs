//! The PictureLayer micro-benchmark hook (cc/layers/picture_layer.h
//! RunMicroBenchmark).

/// Actual external micro-benchmark implementation; current resident receivers
/// are lent on each source virtual call, never retained as owner references.
// Kept: cc::MicroBenchmark virtual (RunOnLayer(PictureLayer*)).
pub trait CpuPictureMicroBenchmark {
    fn RunOnPictureLayer(&mut self, layer: &crate::cc::layers::picture_layer::PictureLayer);
}
pub struct MicroBenchmark(pub Box<dyn CpuPictureMicroBenchmark>);
