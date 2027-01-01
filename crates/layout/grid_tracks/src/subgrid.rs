//! Project a parent track interval into one child axis. Blink
//! core/layout/grid/grid_track_collection.cc:626-930.
use crate::{
    items::{GridItemData, GridItemIndices},
    tracks::{GridLayoutTrackCollection, GridTrackBaselines, SetGeometry},
};
use foundation::LayoutUnit;
use layout_geometry::geometry::box_strut::BoxStrut;
use layout_style::style::{
    grid_area::GridSpan,
    grid_enums::GridTrackSizingDirection::{self, kForColumns},
};

/// Range endpoints are inclusive. The corresponding set interval is
/// half open. Both projections traverse it in the child's logical order.
pub struct SubgridAxis<'a> {
    parent: &'a GridLayoutTrackCollection,
    direction: GridTrackSizingDirection,
    ranges: GridItemIndices,
    opposite: bool,
    auto_placed: bool,
    gutter: LayoutUnit,
    margin_start: LayoutUnit,
    bsp_start: LayoutUnit,
    edge_end: LayoutUnit,
}

impl<'a> SubgridAxis<'a> {
    pub fn new(
        parent: &'a GridLayoutTrackCollection,
        item: &GridItemData,
        direction: GridTrackSizingDirection,
        gutter: LayoutUnit,
        margin: &BoxStrut,
        bsp: &BoxStrut,
    ) -> Self {
        let axis = parent.Direction();
        debug_assert_eq!(item.RelativeDirectionInSubgrid(direction), axis);
        let (margin_start, bsp_start, edge_end) = if direction == kForColumns {
            (
                margin.inline_start,
                bsp.inline_start,
                margin.inline_end + bsp.inline_end,
            )
        } else {
            (
                margin.block_start,
                bsp.block_start,
                margin.block_end + bsp.block_end,
            )
        };
        Self {
            parent,
            direction,
            ranges: if axis == kForColumns {
                item.column_range_indices
            } else {
                item.row_range_indices
            },
            opposite: item.IsOppositeDirectionInRootGrid(axis),
            auto_placed: item.is_auto_placed,
            gutter,
            margin_start,
            bsp_start,
            edge_end,
        }
    }

    fn Sets(&self, ranges: GridItemIndices) -> std::ops::Range<u32> {
        debug_assert!(ranges.begin <= ranges.end);
        let begin = self.parent.RangeBeginSetIndex(ranges.begin);
        let end =
            self.parent.RangeBeginSetIndex(ranges.end) + self.parent.RangeSetCount(ranges.end);
        debug_assert!(begin < end);
        begin..end
    }

    fn ParentSets(&self, sets: std::ops::Range<u32>) -> impl ExactSizeIterator<Item = usize> {
        let opposite = self.opposite;
        (0..sets.end - sets.start).map(move |i| {
            (if opposite {
                sets.end - i - 1
            } else {
                sets.start + i
            }) as usize
        })
    }

    // Lines 626-861. The first geometry entry is the start boundary.
    // Each later entry describes the preceding set in child order.
    pub fn Tracks(&self) -> GridLayoutTrackCollection {
        let parent = self.parent;
        let sets = self.Sets(self.ranges);
        debug_assert!((sets.end as usize) < parent.sets_geometry_.len());
        let mut sub = GridLayoutTrackCollection::new(self.direction);
        let mut current_set = 0;
        let mut current_line = 0;
        let GridItemIndices { begin, end } = self.ranges;
        sub.ranges_.reserve((end - begin + 1) as usize);
        for i in 0..=end - begin {
            let index = if self.opposite { end - i } else { begin + i };
            let mut range = parent.ranges_[index as usize];
            range.begin_set_index = current_set;
            current_set += range.set_count;
            range.start_line = current_line;
            current_line += range.track_count;
            sub.properties_ |= &range.properties;
            sub.ranges_.push(range);
        }

        let span = sets.len();
        let delta = self.gutter - parent.GutterSize();
        sub.gutter_size_ = self.gutter;
        sub.accumulated_gutter_size_delta_ = delta + parent.AccumulatedGutterSizeDelta();
        let (start, end) =
            ExtraMarginsFromParent(parent, &sub, sets.start, sets.end, self.auto_placed);
        sub.accumulated_start_extra_margin_ =
            self.margin_start + self.bsp_start + if self.opposite { end } else { start };
        sub.accumulated_end_extra_margin_ = self.edge_end + if self.opposite { start } else { end };

        let first = if self.opposite {
            parent.GetSetOffset(sets.end) - self.margin_start
        } else {
            parent.GetSetOffset(sets.start) + self.margin_start
        };
        sub.sets_geometry_.reserve(span + 1);
        sub.sets_geometry_.push(SetGeometry::new(self.bsp_start, 0));
        let mut last_indefinite = u32::MAX;
        if !parent.last_indefinite_index_.is_empty() {
            sub.last_indefinite_index_.reserve(span + 1);
            sub.last_indefinite_index_.push(last_indefinite);
        }
        for (i, index) in self.ParentSets(sets).enumerate() {
            // A reversed set ends at its parent's start boundary, but its
            // track count still belongs to the parent's end boundary.
            let mut set = parent.sets_geometry_[index + 1];
            debug_assert!(set.track_count > 0);
            set.offset = if self.opposite {
                first - parent.sets_geometry_[index].offset
            } else {
                set.offset - first
            };
            set.offset += if i + 1 == span {
                delta - self.edge_end
            } else {
                delta / 2
            };
            sub.sets_geometry_.push(set);
            if !parent.last_indefinite_index_.is_empty() {
                if parent.last_indefinite_index_[index + 1] != parent.last_indefinite_index_[index]
                {
                    last_indefinite = i as u32;
                }
                sub.last_indefinite_index_.push(last_indefinite);
            }
        }
        sub
    }

    // Lines 863-927. An automatic Grid Lanes child may have moved after
    // sizing. Its baseline slice still starts at the initial position.
    pub fn Baselines(
        &self,
        parent: &GridTrackBaselines,
        initial: Option<GridSpan>,
    ) -> GridTrackBaselines {
        let ranges = initial.map_or(self.ranges, |span| GridItemIndices {
            begin: self.parent.RangeIndexFromGridLine(span.StartLine()),
            end: self.parent.RangeIndexFromGridLine(span.EndLine() - 1),
        });
        parent.Project(
            self.ParentSets(self.Sets(ranges)),
            self.opposite,
            self.margin_start + self.bsp_start,
            self.edge_end,
            (self.gutter - self.parent.GutterSize()) / 2,
        )
    }
}

// Blink core/layout/grid/grid_track_collection.cc:699-765.
fn ExtraMarginsFromParent(
    parent: &GridLayoutTrackCollection,
    sub: &GridLayoutTrackCollection,
    begin: u32,
    end: u32,
    auto_placed: bool,
) -> (LayoutUnit, LayoutUnit) {
    if !auto_placed {
        return (parent.StartExtraMargin(begin), parent.EndExtraMargin(end));
    }
    let mut start = parent.accumulated_start_extra_margin_;
    let mut finish = parent.accumulated_end_extra_margin_;
    let parent_count = parent.EndLineOfImplicitGrid();
    let child_count = sub.EndLineOfImplicitGrid();
    if parent_count == child_count {
        return (start, finish);
    }
    debug_assert!(child_count < parent_count);
    let half = parent.accumulated_gutter_size_delta_ / 2;
    if parent_count - child_count == 1 {
        if start >= finish {
            finish = half;
        } else {
            start = half;
        }
        return (start, finish);
    }
    (start.max(half), finish.max(half))
}
