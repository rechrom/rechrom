//! Opt-in single-axis grid layout. The host supplies one engine to its
//! document for both object factories, intrinsic measurement and placement.
#![allow(non_snake_case)]

mod algorithm;
mod alignment;
mod baselines;
mod contributions;
mod fragmentation;
mod gaps;
mod openings;
mod placement;
mod positioned;
mod sizing;
mod space;

use algorithm::GridLanesLayoutAlgorithm;
use foundation::{MakeGarbageCollected, UnsupportedLayout};
use layout_base::internal::{
    algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
    algorithm_forward::{
        GridItems, GridLanesSizingSubtreeRequest, GridLanesSubgriddedItemsRequest,
    },
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, IGridLanesLayoutEngine, ILayoutAlgorithmEngine,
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

#[derive(Default)]
pub struct GridLanesLayoutEngine;

// Blink core/layout/grid_lanes/layout_grid_lanes.h:15-33,
// layout_object.cc:444-447 and layout_block.cc:581-612.
fn CreateBlock(block: LayoutBlock) -> *mut LayoutBlock {
    block.SetRuntimeClass(LayoutObjectClass::GridLanes);
    MakeGarbageCollected(block)
}

impl ILayoutObjectFactory for GridLanesLayoutEngine {
    fn Create(&self, creation: &LayoutObjectCreation<'_>, _: &ComputedStyle) -> *mut LayoutObject {
        CreateBlock(LayoutBlock::new(creation.node)).cast()
    }
}

impl IAnonymousLayoutBlockFactory for GridLanesLayoutEngine {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        CreateBlock(LayoutBlock::new(None))
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for GridLanesLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<GridLanesLayoutAlgorithm>(input.params, input.float_input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<GridLanesLayoutAlgorithm>(params)
    }
}

fn Unsupported(reason: &'static str) -> ! {
    std::panic::panic_any(UnsupportedLayout::new(reason))
}

impl IGridLanesLayoutEngine for GridLanesLayoutEngine {
    fn AdjustAnchorContainingBlock(
        &self,
        object: &layout_base::internal::layout_box::LayoutBox,
        data: layout_base::algorithm_data::LayoutAlgorithmData,
        padding: &layout_geometry::geometry::logical_rect::LogicalRect,
        query: &layout_base::internal::layout_box::LayoutBox,
    ) -> layout_geometry::geometry::logical_rect::LogicalRect {
        positioned::AdjustAnchorContainingBlock(object, data, padding, query)
    }

    fn BuildSizingSubtree(&self, _: *const GridLanesSizingSubtreeRequest) {
        Unsupported("Grid Lanes subgrid sizing")
    }

    fn ConstructSubgriddedItems(
        &self,
        _: *const GridLanesSubgriddedItemsRequest,
    ) -> *mut GridItems {
        Unsupported("Grid Lanes subgrid items")
    }
}
