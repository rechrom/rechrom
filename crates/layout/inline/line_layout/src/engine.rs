// core/layout/inline/line_breaker.h:39-62. The InlineLayoutAlgorithm
// supplies the breaker's cursor and its reusable LineInfo output.
use crate::{line_breaker::LineBreaker, line_info::LineInfo};
use foundation::LayoutUnit;
use layout_base::internal::{
    layout_algorithm_set::{ILayoutAlgorithmEngine, InlineMeasureParams},
    min_max_sizes::MinMaxSizesResult,
};

/// One horizontal pass. The cursor and output belong to the caller and
/// remain live only for the duration of this call, including a retry.
pub struct LineLayoutParams<'a> {
    breaker: &'a mut LineBreaker,
    output: &'a mut LineInfo,
}

impl<'a> LineLayoutParams<'a> {
    pub fn new(breaker: &'a mut LineBreaker, output: &'a mut LineInfo) -> Self {
        Self { breaker, output }
    }

    pub fn IsContinuation(&self) -> bool {
        self.breaker.IsContinuation()
    }

    pub fn OverrideAvailableWidth(&mut self, width: LayoutUnit) {
        self.breaker.OverrideAvailableWidth(width);
    }
}

/// Intrinsic measurement visits the item stream. Content layout fills
/// the current LineInfo in place. Inline builds the fragment afterwards.
pub trait ILineLayoutEngine:
    for<'a> ILayoutAlgorithmEngine<LineLayoutParams<'a>, InlineMeasureParams<'a>, ()>
{
}

#[derive(Default)]
pub struct LineLayoutEngine;

impl ILineLayoutEngine for LineLayoutEngine {}

impl<'a> ILayoutAlgorithmEngine<LineLayoutParams<'a>, InlineMeasureParams<'a>, ()>
    for LineLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Layout(&self, params: LineLayoutParams<'a>) {
        let _trace = browser_tracing::span("layout", "line_layout.Layout");
        params.breaker.NextLine(params.output);
    }

    fn Measure(&self, params: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        let _trace = browser_tracing::span("layout", "line_layout.Measure");
        crate::measure::InlineNodeComputeMinMaxSizes(
            params.node,
            params.writing_mode,
            params.space,
            params.float_input,
        )
    }
}
