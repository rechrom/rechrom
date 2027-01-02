use crate::{items::GridItemData, lines::GridLineResolver};
use foundation::Vector;
use layout_style::style::grid_area::{GridArea, GridSpan};
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, kForColumns, kForRows};

// cpp: layoutng_grid/grid_data.h:18-60
// Owned vectors/resolver are moved into this record, preserving move ownership.
pub struct GridPlacementData {
    pub line_resolver: GridLineResolver,
    pub grid_item_positions: Vector<GridArea>,
    pub column_start_offset: u32,
    pub row_start_offset: u32,
}
impl GridPlacementData {
    // cpp: layoutng_grid/grid_data.h:25-26
    pub fn new(line_resolver: &GridLineResolver) -> Self {
        Self {
            line_resolver: line_resolver.clone(),
            grid_item_positions: Vec::new(),
            column_start_offset: 0,
            row_start_offset: 0,
        }
    }
    // cpp: layoutng_grid/grid_data.h:35-38
    pub fn AutoRepeatTrackCount(&self, direction: GridTrackSizingDirection) -> u32 {
        self.line_resolver.AutoRepeatTrackCount(direction)
    }
    // cpp: layoutng_grid/grid_data.h:40-43
    pub fn ExplicitGridTrackCount(&self, direction: GridTrackSizingDirection) -> u32 {
        self.line_resolver.ExplicitGridTrackCount(direction)
    }
    // cpp: layoutng_grid/grid_data.h:45-47
    pub fn HasStandaloneAxis(&self, direction: GridTrackSizingDirection) -> bool {
        self.line_resolver.HasStandaloneAxis(direction)
    }
    // cpp: layoutng_grid/grid_data.h:49-52
    pub fn StartOffset(&self, direction: GridTrackSizingDirection) -> u32 {
        if direction == kForColumns {
            self.column_start_offset
        } else {
            self.row_start_offset
        }
    }
    // cpp: layoutng_grid/grid_data.h:54-56
    pub fn SubgridSpanSize(&self, direction: GridTrackSizingDirection) -> u32 {
        self.line_resolver.SubgridSpanSize(direction)
    }
}
// cpp: layoutng_grid/grid_data.h:28-33
impl PartialEq for GridPlacementData {
    fn eq(&self, other: &Self) -> bool {
        self.grid_item_positions == other.grid_item_positions
            && self.column_start_offset == other.column_start_offset
            && self.row_start_offset == other.row_start_offset
            && self.line_resolver == other.line_resolver
    }
}

// Blink grid/grid_node.cc:139-171 and grid_lanes/grid_lanes_node.cc:247-281.
// The owner's span is in the destination grid. Descendant lines start at
// zero inside that span and run in the owner's direction.
pub(super) struct SubgridProjection {
    // The destination chooses the baseline group. The current subgrid
    // chooses the track collection and the lines used to reach it.
    pub root_axis: GridTrackSizingDirection,
    pub local_axis: GridTrackSizingDirection,
    span: GridSpan,
    reversed: bool,
}

impl SubgridProjection {
    pub fn new(owner: &GridItemData, axis: GridTrackSizingDirection) -> Self {
        debug_assert!(owner.HasSubgriddedAxis(axis));
        Self {
            root_axis: axis,
            local_axis: owner.RelativeDirectionInSubgrid(axis),
            span: *owner.Span(axis),
            reversed: owner.IsOppositeDirectionInRootGrid(axis),
        }
    }

    // Ordinary Grid has already placed the owner. Grid Lanes only knows
    // the width of an automatic span until track sizing is complete.
    pub fn ForLanes(owner: &GridItemData, axis: GridTrackSizingDirection) -> Self {
        let mut result = Self::new(owner, axis);
        if owner.is_auto_placed {
            result.span = GridSpan::IndefiniteGridSpan(result.span.SpanSize());
        }
        result
    }

    // Compose once per nested subgrid. Two reversals cancel. An indefinite
    // ancestor leaves every descendant's start unresolved.
    pub fn Nested(&self, owner: &GridItemData) -> Self {
        let child = Self::ForLanes(owner, self.local_axis);
        Self {
            root_axis: self.root_axis,
            local_axis: child.local_axis,
            span: self.Project(child.span),
            reversed: self.reversed != child.reversed,
        }
    }

    pub fn StackingAxis(&self) -> GridTrackSizingDirection {
        match self.local_axis {
            kForColumns => kForRows,
            kForRows => kForColumns,
        }
    }

    pub fn Project(&self, mut local: GridSpan) -> GridSpan {
        if self.span.IsIndefinite() || local.IsIndefinite() {
            return GridSpan::IndefiniteGridSpan(local.SpanSize());
        }
        if self.reversed {
            let size = self.span.SpanSize();
            debug_assert!(local.EndLine() <= size);
            local = GridSpan::TranslatedDefiniteGridSpan(
                size - local.EndLine(),
                size - local.StartLine(),
            );
        }
        local.Translate(self.span.StartLine());
        local
    }
}
