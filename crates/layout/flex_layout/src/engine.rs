#![allow(non_snake_case)]

use foundation::MakeGarbageCollected;
use layout_base::internal::layout_block::LayoutBlock;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::LayoutObjectCreation;
use layout_base::layout_registry::LayoutRegistry;
use layout_base::{
    internal::{
        algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        layout_object_factory_set::{
            IAnonymousLayoutBlockFactory, IFlexLayoutEngine, ILayoutObjectFactory,
        },
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};
use layout_geometry::geometry::box_sides::LogicalBoxSides;
use layout_style::style::computed_style::ComputedStyle;
use std::sync::Arc;

use crate::algorithm::FlexLayoutAlgorithm;
use crate::object::{DispatchFlexStitchedRowGapIndex, LayoutFlexibleBox};

// cpp: layoutng_flex/assembly.cc:10-13
#[derive(Default)]
pub struct FlexLayoutEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for FlexLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<FlexLayoutAlgorithm>(params)
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<FlexLayoutAlgorithm>(input.params, input.float_input)
    }
}

impl ILayoutObjectFactory for FlexLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        _style: &ComputedStyle,
    ) -> *mut LayoutObject {
        MakeGarbageCollected(LayoutFlexibleBox::new(creation.node)).cast()
    }
}
impl IAnonymousLayoutBlockFactory for FlexLayoutEngine {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        MakeGarbageCollected(LayoutFlexibleBox::new(None)).cast()
    }
}
impl IFlexLayoutEngine for FlexLayoutEngine {
    // Blink core/layout/flex/layout_flexible_box.cc:20-47,76-82.
    fn OverflowSides(&self, style: &ComputedStyle) -> LogicalBoxSides {
        let main = style.ResolvedIsReverseFlexDirection();
        let cross = style.ResolvedIsFlexWrapReverse();
        if style.ResolvedIsColumnFlexDirection() {
            LogicalBoxSides::new(cross, !cross, main, !main)
        } else {
            LogicalBoxSides::new(main, !main, cross, !cross)
        }
    }

    fn StitchedRowGapIndex(
        &self,
        o: *const LayoutObject,
        fragment: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize {
        DispatchFlexStitchedRowGapIndex(o, fragment, gap, line)
    }
}
// cpp: layoutng_flex/assembly.h:3-3
// cpp: layoutng_flex/assembly.cc:19-23
pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IFlexLayoutEngine>) {
    registry.objects.flex = Some(engine.clone());
    registry.algorithms.flex = Some(engine);
}
