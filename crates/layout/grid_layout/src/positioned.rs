use crate::{geometry::GridLayoutData, positions::GridPlacementData};
use layout_geometry::geometry::logical_rect::LogicalRect;
use layout_style::style::computed_style::ComputedStyle;

// Blink core/layout/grid/grid_layout_algorithm.cc:2688-2739.
pub fn ComputeGridOutOfFlowItemContainingRect(
    placement: &GridPlacementData,
    layout: &GridLayoutData,
    padding: &LogicalRect,
    item_style: &ComputedStyle,
) -> LogicalRect {
    let mut rect = *padding;
    for tracks in [layout.Columns(), layout.Rows()] {
        let tracks = unsafe { &*tracks };
        tracks.ApplyOutOfFlowGridLines(
            &placement.line_resolver,
            placement.StartOffset(tracks.Direction()),
            item_style,
            &mut rect,
        );
    }
    rect
}
