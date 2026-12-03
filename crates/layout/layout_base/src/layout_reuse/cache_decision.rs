/// The step of CalculateSizeBasedLayoutCacheStatus that decided a size-based
/// cache lookup (layout_utils.cc:502-541); recorded in the reuse trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutCacheDecisionReason {
    IncompatibleSpace,
    IntrinsicSizeChanged,
    EqualSizes,
    StableSize,
    GeometryCheck,
}
