use crate::{algorithm::GridLayoutAlgorithm, object::LayoutGrid};
use foundation::MakeGarbageCollected;
use layout_base::internal::layout_object::StyleChangeContext;
use layout_base::{
    internal::{
        algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
        layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
        layout_object_factory_set::{
            GridSubgridItemsRequest, GridSubgridLayoutRequest, GridTrackMetrics,
            IAnonymousLayoutBlockFactory,
            IGridLayoutEngine, ILayoutObjectFactory,
        },
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
};
use layout_base::{
    internal::{
        layout_block::LayoutBlock, layout_box::LayoutBox, layout_object::LayoutObject,
        layout_object_factory_set::LayoutObjectCreation,
    },
    layout_registry::LayoutRegistry,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::grid_enums::GridTrackSizingDirection;
use layout_style::style::style_difference::StyleDifference;
use std::sync::Arc;

// cpp: layoutng_grid/assembly.cc:10-12
#[derive(Default)]
pub struct GridLayoutEngine;

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for GridLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<GridLayoutAlgorithm>(params)
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<GridLayoutAlgorithm>(input.params, input.float_input)
    }
}

impl ILayoutObjectFactory for GridLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        _style: &ComputedStyle,
    ) -> *mut LayoutObject {
        MakeGarbageCollected(LayoutGrid::new(creation.node)).cast()
    }
}
impl IAnonymousLayoutBlockFactory for GridLayoutEngine {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        MakeGarbageCollected(LayoutGrid::new(None)).cast()
    }
}
impl IGridLayoutEngine for GridLayoutEngine {
    fn AddChild(&self, o: *mut LayoutObject, child: *mut LayoutObject, before: *mut LayoutObject) {
        unsafe { &mut *o.cast::<LayoutGrid>() }.AddChild(child, before)
    }
    fn RemoveChild(&self, o: *mut LayoutObject, child: *mut LayoutObject) {
        unsafe { &mut *o.cast::<LayoutGrid>() }.RemoveChild(child)
    }
    fn StyleDidChange(
        &self,
        o: *mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        unsafe { &mut *o.cast::<LayoutGrid>() }
            .StyleDidChange(difference, old_style, new_style, context);
    }
    fn StitchedRowGapIndex(
        &self,
        o: *const LayoutObject,
        fragment: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize {
        unsafe { &*o.cast::<LayoutGrid>() }.StitchedRowGapIndex(
            fragment,
            gap as u32,
            line.map(|v| v as u32),
        ) as usize
    }
    fn AdjustAnchorContainingBlock(
        &self,
        o: &LayoutBox,
        data: layout_base::algorithm_data::LayoutAlgorithmData,
        _style: &ComputedStyle,
        padding: &layout_geometry::geometry::logical_rect::LogicalRect,
        query: &LayoutBox,
    ) -> layout_geometry::geometry::logical_rect::LogicalRect {
        // The anchor evaluator holds the builder's edge for the active pass.
        let grid = unsafe { data.Get::<crate::geometry::GridLayoutData>() }
            .map_or(std::ptr::null(), std::ptr::from_ref);
        unsafe { &*(o as *const LayoutBox).cast::<LayoutGrid>() }
            .AdjustOutOfFlowContainingBlockForAnchor(grid, padding, query)
    }
    fn VisitSubgridItems(&self, request: GridSubgridItemsRequest<'_>) {
        crate::lanes::VisitSubgridItems(request);
    }
    fn FinalizeSubgridConstraints(&self, request: GridSubgridLayoutRequest<'_>) {
        crate::lanes::FinalizeSubgridConstraints(request);
    }
    fn TrackMetricsForComputedStyle(
        &self,
        result: &LayoutResult,
        direction: GridTrackSizingDirection,
    ) -> Option<GridTrackMetrics> {
        let data = result.AlgorithmDataAs::<crate::geometry::GridLayoutData>()?;
        let object = result.GetPhysicalFragment().GetLayoutObject();
        // The algorithm data and the Grid class identify a live LayoutGrid.
        if !unsafe { object.as_ref()? }.IsLayoutGrid() {
            return None;
        }
        let grid = unsafe { &*object.cast::<LayoutGrid>() };
        let subgrid_span = grid.HasCachedPlacementData()
            .then(|| grid.CachedPlacementData().SubgridSpanSize(direction))
            .filter(|&span| span != u32::MAX);
        Some(GridTrackMetrics {
            sizes: data.Tracks(direction).TrackSizesForComputedStyle(),
            start_offset: grid.ExplicitGridStartForDirection(direction),
            auto_repeat_tracks: grid.AutoRepeatCountForDirection(direction),
            subgrid_span,
        })
    }
}
// cpp: layoutng_grid/assembly.h:3-3
// cpp: layoutng_grid/assembly.cc:17-21
pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IGridLayoutEngine>) {
    registry.objects.grid = Some(engine.clone());
    registry.algorithms.grid = Some(engine);
}
