//! Opt-in MathML blocks. The host selects this engine through LayoutOptions.
#![allow(non_snake_case)]

mod algorithm;
mod child;
mod dictionary;
mod metrics;
mod operator;
mod padded;
mod radical;
mod scripts;
mod stretch;
mod token;
mod under_over;

use algorithm::MathLayoutAlgorithm;
use foundation::{LayoutUnit, MakeGarbageCollected};
use layout_base::internal::{
    algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine, IMathMLLayoutEngine,
    },
    layout_block::LayoutBlock,
    layout_block_flow::LayoutBlockFlow,
    layout_object::{LayoutObject, LayoutObjectClass},
    layout_object_factory_set::{
        IAnonymousLayoutBlockFactory, ILayoutObjectFactory, LayoutObjectCreation,
    },
    mathml_node_metadata::MathScriptType,
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::layout_result::LayoutResult;
use layout_style::style::computed_style::ComputedStyle;
use metrics::MathMetrics;
use style_values::EDisplay;

/// Supports rows, spaces, padded content, fractions, radicals, scripts,
/// text and operators through the document's layout registry.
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
        // Blink core/mathml/mathml_token_element.cc:88-94 and
        // core/layout/mathml/layout_mathml_block_flow.h:15-40.
        if creation.LiveNode().is_some_and(|node| {
            node.IsMathMLElement()
                && matches!(node.LocalName(), "mi" | "mn" | "mo" | "ms" | "mtext")
        }) {
            let flow = LayoutBlockFlow::new(creation.node);
            flow.SetRuntimeClass(LayoutObjectClass::MathMLBlockFlow);
            return MakeGarbageCollected(flow).cast();
        }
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
        if token::UsesBlockLayout(&input.params.node) {
            return token::WithBlock(|block| block.Measure(input));
        }
        MeasureAlgorithm::<MathLayoutAlgorithm>(input.params, input.float_input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        if token::UsesBlockLayout(&params.node) {
            return token::WithBlock(|block| block.Layout(params));
        }
        RunAlgorithm::<MathLayoutAlgorithm>(params)
    }
}

impl IMathMLLayoutEngine for MathMLLayoutEngine {
    // Blink core/mathml/mathml_radical_element.cc:19-26,
    // core/mathml/mathml_padded_element.cc:88-93 and
    // core/layout/mathml/layout_mathml_block_with_anonymous_mrow.cc:15-24.
    // The parent supplies the anonymous block's document and factory.
    fn AddChild(
        &self,
        parent: &mut LayoutBlock,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        if !parent.GetNode().is_some_and(|node| {
            node.IsMathMLElement() && matches!(node.LocalName(), "msqrt" | "mpadded")
        }) {
            parent.AddChildBase(child, before);
            return;
        }
        let mut row = parent.FirstChild();
        if row.is_null() {
            row = LayoutBlock::CreateAnonymousWithParentAndDisplay(
                (parent as *const LayoutBlock).cast(),
                EDisplay::kBlockMath,
            )
            .cast();
            parent.AddChildBase(row, std::ptr::null_mut());
        }
        unsafe { &mut *row }.AddChild(child, before);
    }

    // Blink core/layout/mathml/layout_mathml_block.cc:32-45.
    fn NeedsLayoutOnMathStyleChange(&self, block: &LayoutBlock) -> bool {
        block
            .GetNode()
            .filter(|element| element.IsMathMLElement())
            .and_then(|element| MathScriptType::FromTag(element.LocalName()))
            .is_some_and(MathScriptType::IsUnderOver)
    }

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
