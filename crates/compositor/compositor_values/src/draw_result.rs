//! Source: cc/scheduler/draw_result.h:12-21. The scheduler's draw result,
//! returned by its client's draw actions; compositor_draw re-exports it so the
//! scheduler does not depend on the draw package.

// Note that these values are reported in UMA. So entries should never be
// renumbered, and numeric values should never be reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum DrawResult {
    kInvalidResult = 0,
    kSuccess = 1,
    kAbortedCheckerboardAnimations = 2,
    kAbortedMissingHighResContent = 3,
    kAbortedCantDraw = 4,
    kAbortedDrainingPipeline = 5,
}

impl DrawResult {
    // Magic constant used by the histogram macros.
    pub const kMaxValue: Self = Self::kAbortedDrainingPipeline;
}
