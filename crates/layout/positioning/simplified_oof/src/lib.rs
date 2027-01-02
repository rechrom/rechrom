//! Build a temporary page area or column for positioned descendants.
//! The positioning pass supplies the children in continuation order. Each
//! call owns its builder, including when a descendant starts a nested flow.
#![allow(non_snake_case)]

mod algorithm;

use algorithm::SimplifiedOofLayoutAlgorithm;
use layout_base::{
    internal::{
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
};

pub type SimplifiedOofAlgorithm =
    dyn for<'a> ILayoutAlgorithmEngine<SimplifiedOofLayoutParams<'a>, BlockMeasureParams<'a>>;

pub struct SimplifiedOofLayoutParams<'a> {
    pub params: BlockLayoutParams<'a>,
    pub fragmentainer: &'a PhysicalBoxFragment,
    pub work: SimplifiedOofWork<'a>,
}

pub enum SimplifiedOofWork<'a> {
    /// Create the next fragmentainer based on the previous one.
    Empty,
    /// Supply the builder's append operation to the positioning pass once.
    /// Results enter the builder as each child finishes layout.
    Append {
        has_subsequent_children: bool,
        layout: &'a mut dyn FnMut(&mut dyn FnMut(&LayoutResult)),
    },
}

pub struct SimplifiedOofEngine;

impl<'a> ILayoutAlgorithmEngine<SimplifiedOofLayoutParams<'a>, BlockMeasureParams<'a>>
    for SimplifiedOofEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // Blink core/layout/simplified_oof_layout_algorithm.h:32-35.
    // The fragmentainer already has a definite size.
    fn Measure(&self, _: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        unreachable!("SimplifiedOofLayoutAlgorithm::ComputeMinMaxSizes is NOTREACHED")
    }

    // Blink core/layout/column_layout_algorithm.cc:499-519 and
    // core/layout/out_of_flow_layout_part.cc:2873-2944.
    fn Layout(&self, input: SimplifiedOofLayoutParams<'a>) -> *const LayoutResult {
        let _trace = browser_tracing::span("layout", "simplified_oof.Layout");
        let mut algorithm = SimplifiedOofLayoutAlgorithm::new(input.params, input.fragmentainer);
        match input.work {
            SimplifiedOofWork::Empty => {
                if input.fragmentainer.IsColumnBox() {
                    algorithm.ResumeColumnLayout(input.params.break_token);
                }
            }
            SimplifiedOofWork::Append {
                has_subsequent_children,
                layout,
            } => {
                if has_subsequent_children {
                    algorithm.SetHasSubsequentChildren();
                }
                layout(&mut |result| algorithm.AppendOutOfFlowResult(result));
            }
        }
        algorithm.Layout()
    }
}
