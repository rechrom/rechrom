use crate::{grid_layout_algorithm::GridLayoutAlgorithm, layout_grid::LayoutGrid};
use foundation::MakeGarbageCollected;
use layout_base::internal::layout_object::StyleChangeContext;
use layout_base::{
    internal::{
        algorithm_entry::LayoutAlgorithmEntryFor, layout_block::LayoutBlock, layout_box::LayoutBox,
        layout_object::LayoutObject, layout_object_factory_set::LayoutObjectCreation,
    },
    layout_registry::LayoutRegistry,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;
use std::sync::Arc;

// cpp: layoutng_grid/assembly.cc:10-12
struct GridObjectEngine;
impl layout_base::internal::layout_object_factory_set::ILayoutObjectFactory for GridObjectEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        _style: &ComputedStyle,
    ) -> *mut LayoutObject {
        MakeGarbageCollected(LayoutGrid::new(creation.node)).cast()
    }
}
impl layout_base::internal::layout_object_factory_set::IAnonymousLayoutBlockFactory
    for GridObjectEngine
{
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        MakeGarbageCollected(LayoutGrid::new(None)).cast()
    }
}
impl layout_base::internal::layout_object_factory_set::IGridLayoutObjectEngine
    for GridObjectEngine
{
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
        style: &ComputedStyle,
        padding: &layout_geometry::geometry::logical_rect::LogicalRect,
        query: &LayoutBox,
    ) -> layout_geometry::geometry::logical_rect::LogicalRect {
        // The anchor evaluator holds the builder's edge for the active pass.
        let grid = unsafe { data.Get::<crate::grid_layout_data::GridLayoutData>() }
            .map_or(std::ptr::null(), std::ptr::from_ref);
        unsafe { &*(o as *const LayoutBox).cast::<LayoutGrid>() }
            .AdjustOutOfFlowContainingBlockForAnchor(grid, style, padding, query)
    }
    fn TrackSizesForComputedStyle(
        &self,
        o: *const LayoutObject,
        columns: bool,
    ) -> Option<Vec<foundation::LayoutUnit>> {
        use layout_style::style::grid_enums::GridTrackSizingDirection::{kForColumns, kForRows};
        let grid = unsafe { &*o.cast::<LayoutGrid>() };
        if grid.LayoutData().is_null() {
            return None;
        }
        Some(grid.TrackSizesForComputedStyle(if columns { kForColumns } else { kForRows }))
    }
}
// cpp: layoutng_grid/assembly.h:3-3
// cpp: layoutng_grid/assembly.cc:17-21
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.grid = Some(Arc::new(GridObjectEngine));
    registry.algorithms.grid = Some(LayoutAlgorithmEntryFor::<GridLayoutAlgorithm>(
        "layout_algo_grid",
    ));
}
