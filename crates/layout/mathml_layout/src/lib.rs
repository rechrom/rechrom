//! Opt-in MathML blocks. The host selects this engine through LayoutOptions.
#![allow(non_snake_case)]

mod algorithm;
mod metrics;

use algorithm::MathLayoutAlgorithm;
use foundation::{LayoutUnit, MakeGarbageCollected};
use layout_base::internal::{
    algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine, IMathMLLayoutEngine,
    },
    layout_block::LayoutBlock,
    layout_object::{LayoutObject, LayoutObjectClass},
    layout_object_factory_set::{
        IAnonymousLayoutBlockFactory, ILayoutObjectFactory, LayoutObjectCreation,
    },
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::layout_result::LayoutResult;
use layout_style::style::computed_style::ComputedStyle;
use metrics::MathMetrics;

/// Supports MathML rows, spaces and fractions. Specialized content that
/// needs another algorithm reports UnsupportedLayout when selected.
#[derive(Default)]
pub struct MathMLLayoutEngine;

// Blink core/layout/layout_object.cc:448-450, layout_block.cc:581-612,
// mathml/layout_mathml_block.cc:14-30. LayoutBlock supplies the prefix
// and the shared tree uses the class to check children and identify roots.
fn CreateBlock(block: LayoutBlock) -> *mut LayoutBlock {
    block.SetRuntimeClass(LayoutObjectClass::MathMLBlock);
    MakeGarbageCollected(block)
}

impl ILayoutObjectFactory for MathMLLayoutEngine {
    fn Create(&self, creation: &LayoutObjectCreation<'_>, _: &ComputedStyle) -> *mut LayoutObject {
        CreateBlock(LayoutBlock::new(creation.node)).cast()
    }
}

impl IAnonymousLayoutBlockFactory for MathMLLayoutEngine {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        CreateBlock(LayoutBlock::new(None))
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for MathMLLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<MathLayoutAlgorithm>(input.params, input.float_input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<MathLayoutAlgorithm>(params)
    }
}

impl IMathMLLayoutEngine for MathMLLayoutEngine {
    fn AxisHeight(&self, style: &ComputedStyle) -> LayoutUnit {
        MathMetrics::new(style).AxisHeight()
    }

    fn FractionRuleThickness(&self, style: &ComputedStyle) -> LayoutUnit {
        MathMetrics::new(style).FractionLineThickness()
    }

    fn RadicalMetrics(&self, style: &ComputedStyle, _has_index: bool) -> (LayoutUnit, LayoutUnit) {
        // The index only affects degree placement, outside this Paint query.
        MathMetrics::new(style).RadicalVerticalGapAndRuleThickness()
    }

    // Blink core/layout/mathml/math_layout_utils.cc:294-299.
    fn TableBaseline(&self, style: &ComputedStyle, offset: LayoutUnit) -> LayoutUnit {
        offset / 2 + self.AxisHeight(style)
    }
}
