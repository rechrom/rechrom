//! Opt-in single-axis grid layout. The host supplies one engine to its
//! document for both object factories, intrinsic measurement and placement.
#![allow(non_snake_case)]

mod algorithm;
mod alignment;
mod baselines;
mod contributions;
mod fragmentation;
mod gaps;
mod geometry;
mod groups;
mod iteration;
mod lane_data;
mod openings;
mod placement;
mod sizing;
mod space;

use algorithm::GridLanesLayoutAlgorithm;
use foundation::{MakeGarbageCollected, UnsupportedLayout};
use layout_base::internal::{
    algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{
        BlockLayoutParams, BlockMeasureParams, IGridLanesLayoutEngine, ILayoutAlgorithmEngine,
    },
    layout_block::LayoutBlock,
    layout_object::{LayoutObject, LayoutObjectClass},
    layout_object_factory_set::{
        GridTrackMetrics, IAnonymousLayoutBlockFactory, ILayoutObjectFactory, LayoutObjectCreation,
    },
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::layout_result::LayoutResult;
use layout_geometry::geometry::box_sides::LogicalBoxSides;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::grid_enums::GridTrackSizingDirection;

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
    // Blink core/layout/grid_lanes/layout_grid_lanes.cc:14-50,100-108.
    fn OverflowSides(&self, style: &ComputedStyle) -> LogicalBoxSides {
        use layout_style::style::grid_enums::GridTrackSizingDirection::kForColumns;
        let track = style.IsReverseGridLanesTrackDirection();
        let fill = style.IsReverseGridLanesFillDirection();
        if style.GridLanesTrackSizingDirection() == kForColumns {
            LogicalBoxSides::new(track, !track, fill, !fill)
        } else {
            LogicalBoxSides::new(fill, !fill, track, !track)
        }
    }

    // Blink layout_grid_lanes.cc:181-189. The stacking axis has no tracks.
    fn TrackMetricsForComputedStyle(
        &self,
        result: &LayoutResult,
        direction: GridTrackSizingDirection,
    ) -> Option<GridTrackMetrics> {
        let tracks = &result.AlgorithmDataAs::<geometry::GridLanesLayoutData>()?.tracks;
        if tracks.Direction() != direction {
            return Some(GridTrackMetrics::default());
        }
        let object = unsafe { result.GetPhysicalFragment().GetLayoutObject().as_ref()? };
        let list = object.StyleRef().TemplateTracks(direction).GetTrackList();
        Some(GridTrackMetrics {
            sizes: tracks.TrackSizesForComputedStyle(),
            start_offset: tracks.start_offset,
            auto_repeat_tracks: tracks.repetitions * list.AutoRepeatTrackCount(),
            subgrid_span: None,
        })
    }

    fn AdjustAnchorContainingBlock(
        &self,
        object: &layout_base::internal::layout_box::LayoutBox,
        data: layout_base::algorithm_data::LayoutAlgorithmData,
        padding: &layout_geometry::geometry::logical_rect::LogicalRect,
        query: &layout_base::internal::layout_box::LayoutBox,
    ) -> layout_geometry::geometry::logical_rect::LogicalRect {
        geometry::AdjustAnchorContainingBlock(object, data, padding, query)
    }
}
