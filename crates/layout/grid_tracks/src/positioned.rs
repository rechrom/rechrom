//! Grid and Grid Lanes resolve out-of-flow grid lines against the final
//! geometry. A positioned child cannot add tracks or change track sizes.
use crate::{
    items::{AxisEdge, GridItemData},
    lines::GridLineResolver,
    tracks::GridLayoutTrackCollection,
};
use foundation::LayoutUnit;
use layout_geometry::geometry::{
    logical_rect::LogicalRect,
    static_position::{BlockEdge, InlineEdge, LogicalStaticPosition},
};
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_enums::GridTrackSizingDirection::{kForColumns, kForRows},
};

impl GridLayoutTrackCollection {
    // Blink core/layout/grid/grid_placement.cc:667-704, grid_item.cc:376-444,
    // grid_layout_algorithm.cc:2688-2739 and
    // grid_lanes/grid_lanes_layout_algorithm.cc:3381-3426.
    pub fn ApplyOutOfFlowGridLines(
        &self,
        resolver: &GridLineResolver,
        start_offset: u32,
        style: &ComputedStyle,
        rect: &mut LogicalRect,
    ) {
        let direction = self.Direction();
        let columns = direction == kForColumns;
        let (start, end) = if columns {
            (style.GridColumnStart(), style.GridColumnEnd())
        } else {
            (style.GridRowStart(), style.GridRowEnd())
        };
        let span = resolver.ResolveGridPositionsFromStyle(style, direction);
        if span.IsIndefinite() {
            return;
        }

        // An auto side or a line beyond the implicit grid keeps the
        // corresponding edge of the padding box.
        let translate = |line: i32| {
            u32::try_from(line + start_offset as i32)
                .ok()
                .filter(|&line| self.IsGridLineWithinImplicitGrid(line))
        };
        if !start.IsAuto() {
            if let Some(line) = translate(span.UntranslatedStartLine()) {
                let edge = self.TrackEdgeOffset(line, false);
                if columns {
                    rect.ShiftInlineStartEdgeTo(edge);
                } else {
                    rect.ShiftBlockStartEdgeTo(edge);
                }
            }
        }
        if !end.IsAuto() {
            if let Some(line) = translate(span.UntranslatedEndLine()) {
                let edge = self.TrackEdgeOffset(line, true);
                if columns {
                    rect.ShiftInlineEndEdgeTo(edge);
                } else {
                    rect.ShiftBlockEndEdgeTo(edge);
                }
            }
        }
    }

    // Blink core/layout/grid/grid_layout_utils.cc:507-595. An interior
    // line has two edges separated by a gutter. At the outermost lines
    // both edges use the only neighboring track.
    fn TrackEdgeOffset(&self, line: u32, end: bool) -> LayoutUnit {
        if self.RangeCount() == 0 {
            debug_assert_eq!(line, 0);
            return self.GetSetOffset(0);
        }
        let snap_to_end = line != 0 && (end || line == self.EndLineOfImplicitGrid());
        let range = self.RangeIndexFromGridLine(if snap_to_end { line - 1 } else { line });
        let offset = line - self.RangeStartLine(range);
        let begin = self.RangeBeginSetIndex(range);
        let count = self.RangeSetCount(range);
        let mut edge = if offset == self.RangeTrackCount(range) {
            self.GetSetOffset(begin + count)
        } else {
            self.GetSetOffset(begin) + self.TrackOffsetInRange(begin, count, offset)
        };
        if snap_to_end && (count != 0 || range != 0) {
            edge -= self.GutterSize();
        }
        edge
    }

    // Blink core/layout/grid/grid_layout_utils.cc:440-505. Distribute
    // leftover layout units to the first tracks in each repeating set.
    // Read one set at a time without expanding the entire track list.
    fn TrackOffsetInRange(&self, begin: u32, count: u32, offset: u32) -> LayoutUnit {
        if count == 0 || offset == 0 {
            return LayoutUnit::default();
        }
        let mut result = self.GutterSize() * offset;
        for i in 0..count {
            let set = begin + i;
            let tracks = self.GetSetTrackCount(set);
            let extent = self.GetSetOffset(set + 1) - self.GetSetOffset(set);
            let size = (extent - self.GutterSize() * tracks)
                .ClampNegativeToZero()
                .RawValue();
            let used = (offset / count + u32::from(i < offset % count)) as i32;
            let tracks = tracks as i32;
            result += LayoutUnit::FromRawValue(used * (size / tracks) + used.min(size % tracks));
        }
        result
    }
}

impl GridItemData {
    // Blink core/layout/grid/grid_layout_utils.cc:597-635.
    pub fn OutOfFlowStaticPosition(&self, area: LogicalRect) -> LogicalStaticPosition {
        let mut pos = LogicalStaticPosition::from_offset(area.offset);
        match self.Alignment(kForColumns) {
            AxisEdge::kStart | AxisEdge::kFirstBaseline => {
                pos.inline_edge = InlineEdge::kInlineStart
            }
            AxisEdge::kCenter => {
                pos.inline_edge = InlineEdge::kInlineCenter;
                pos.offset.inline_offset += area.size.inline_size / 2;
            }
            AxisEdge::kEnd | AxisEdge::kLastBaseline => {
                pos.inline_edge = InlineEdge::kInlineEnd;
                pos.offset.inline_offset += area.size.inline_size;
            }
        }
        match self.Alignment(kForRows) {
            AxisEdge::kStart | AxisEdge::kFirstBaseline => pos.block_edge = BlockEdge::kBlockStart,
            AxisEdge::kCenter => {
                pos.block_edge = BlockEdge::kBlockCenter;
                pos.offset.block_offset += area.size.block_size / 2;
            }
            AxisEdge::kEnd | AxisEdge::kLastBaseline => {
                pos.block_edge = BlockEdge::kBlockEnd;
                pos.offset.block_offset += area.size.block_size;
            }
        }
        pos
    }
}
