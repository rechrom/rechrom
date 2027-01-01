use grid_tracks::contributions::GetLogicalBaseline;
use crate::geometry::GridLayoutData;
use crate::{
    node::GridNode,
    tree::{GridSizingSubtree, SubgriddedItemData},
    track_sizing::GridTrackSizingAlgorithm,
    object::LayoutGrid,
};
use font_engine::description::FontBaseline;
use foundation::LayoutUnit;
use foundation::WritingMode;
use crate::items::GridItemData;
use crate::tracks::GridLayoutTrackCollection;
use layout_base::logical_box_fragment::LogicalBoxFragment;
use crate::items::AxisEdge;
use crate::tracks::{GridSizingTrackCollection, GridTrackBaselines, PropertyId};
use layout_base::{
    internal::{
        baseline_utils::BaselineGroup,
        block_node::BlockNode,
        constraint_space::ConstraintSpace,
        gap::gap_geometry::GapGeometry,
        length_utils::*,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{
    box_strut::BoxStrut,
    fragment_geometry::FragmentGeometry,
    logical_offset::LogicalOffset,
    logical_size::LogicalSize,
    static_position::{BlockEdge, InlineEdge, LogicalStaticPosition},
};
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_area::{GridArea, GridSpan},
    grid_enums::GridTrackSizingDirection::{self, *},
};

// cpp: layoutng_grid/grid_layout_utils.h:50-68
#[derive(Clone, Copy)]
pub struct GridTrackGap {
    pub line_index: u32,
    pub center_offset: LayoutUnit,
}
#[derive(Default)]
pub struct GridTrackGapData {
    pub gaps: Vec<GridTrackGap>,
    pub content_start: LayoutUnit,
    pub content_end: LayoutUnit,
    pub track_count: u32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GridTrackGapType {
    kMain,
    kCross,
}
// cpp: layoutng_grid/grid_layout_utils.cc:58-127
pub fn BuildGridTrackGapData(
    tracks: &GridLayoutTrackCollection,
    kind: GridTrackGapType,
    geometry: &mut GapGeometry,
) -> GridTrackGapData {
    let positions = LayoutGrid::ComputeExpandedPositions(tracks);
    let mut data = GridTrackGapData {
        track_count: positions.len() as u32 - 1,
        ..Default::default()
    };
    if !tracks.HasNonCollapsedLine() {
        return data;
    }
    data.content_start = positions[0];
    data.content_end = *positions.last().unwrap();
    let hint = data.track_count.saturating_sub(1);
    data.gaps.reserve(hint as usize);
    if kind == GridTrackGapType::kMain {
        geometry.ReserveMainGaps(hint);
    } else {
        geometry.ReserveCrossGaps(hint);
    }
    let first = tracks.FirstNonCollapsedLineIndex();
    let gutter = tracks.GutterSize();
    for range in 0..tracks.RangeCount() {
        if tracks
            .RangeProperties(range)
            .HasProperty(PropertyId::kIsCollapsed)
        {
            continue;
        }
        let start = tracks.RangeStartLine(range);
        let end = start + tracks.RangeTrackCount(range);
        let mut line = start;
        if start == first {
            line += 1;
        }
        while line < end {
            let center = LayoutUnit::from_f32(positions[line as usize] - gutter / 2.0f32);
            data.gaps.push(GridTrackGap {
                line_index: line,
                center_offset: center,
            });
            if kind == GridTrackGapType::kMain {
                geometry.AddMainGap(center);
            } else {
                geometry.AddCrossGap(LogicalOffset::new(center, LayoutUnit::default()));
            }
            line += 1;
        }
    }
    assert_eq!(
        data.gaps.len() as u32,
        if kind == GridTrackGapType::kMain {
            geometry.MainGapCount()
        } else {
            geometry.CrossGapCount()
        }
    );
    data
}
// cpp: layoutng_grid/grid_layout_utils.cc:129-142
pub fn GetTrackBaseline(
    item: &GridItemData,
    layout: &GridLayoutData,
    direction: GridTrackSizingDirection,
) -> LayoutUnit {
    let indices = item.SetIndices(direction);
    if item.BaselineGroup(direction) == BaselineGroup::kMajor {
        layout.MajorBaseline(direction, indices.begin)
    } else {
        layout.MinorBaseline(direction, indices.end.wrapping_sub(1))
    }
}
// cpp: layoutng_grid/grid_layout_utils.cc:153-169
pub fn SetTrackBaseline(
    item: &GridItemData,
    direction: GridTrackSizingDirection,
    baseline: LayoutUnit,
    layout: &mut GridLayoutData,
) {
    let indices = item.SetIndices(direction);
    if item.BaselineGroup(direction) == BaselineGroup::kMajor {
        layout.SetMajorBaseline(direction, indices.begin, baseline);
    } else {
        layout.SetMinorBaseline(direction, indices.end.wrapping_sub(1), baseline);
    }
}
// cpp: layoutng_grid/grid_layout_utils.cc:171-190
pub fn GetExtraMarginForBaseline(
    margins: &BoxStrut,
    item: &SubgriddedItemData,
    direction: GridTrackSizingDirection,
    mode: WritingMode,
) -> LayoutUnit {
    let tracks = if direction == kForColumns {
        item.Columns(Some(mode))
    } else {
        item.Rows(Some(mode))
    };
    let indices = item.SetIndices(tracks.Direction());
    let extra = if item.BaselineGroup(direction) == BaselineGroup::kMajor {
        tracks.StartExtraMargin(indices.begin)
    } else {
        tracks.EndExtraMargin(indices.end)
    };
    extra
        + if item.IsLastBaselineSpecified(direction) {
            margins.block_end
        } else {
            margins.block_start
        }
}
// cpp: layoutng_grid/grid_layout_utils.cc:192-208
pub fn StoreItemBaseline(
    fragment: &LogicalBoxFragment,
    direction: GridTrackSizingDirection,
    font: FontBaseline,
    extra: LayoutUnit,
    layout: &mut GridLayoutData,
    item: &mut GridItemData,
) {
    crate::items::GridItemDataSetAlignmentFallbackProvider(item, direction, fragment.FirstBaseline().is_none());
    let baseline = GetLogicalBaseline(fragment, font, item.IsLastBaselineSpecified(direction));
    SetTrackBaseline(item, direction, extra + baseline, layout);
}
// cpp: layoutng_grid/grid_layout_utils.cc:210-235
pub fn MeasureAndStoreItemBaseline(
    result: &LayoutResult,
    item: &mut GridItemData,
    subgridded: &SubgriddedItemData,
    space: &ConstraintSpace,
    direction: GridTrackSizingDirection,
    font: FontBaseline,
    mode: WritingMode,
    layout: &mut GridLayoutData,
) {
    let physical = foundation::To::<PhysicalBoxFragment>(result.GetPhysicalFragment());
    let fragment = LogicalBoxFragment::new(item.BaselineWritingDirection(direction), unsafe {
        &*physical
    });
    crate::items::GridItemDataSetAlignmentFallbackProvider(item, direction, fragment.FirstBaseline().is_none());
    if !item.IsBaselineAligned(direction) {
        return;
    }
    let margins = ComputeMarginsForDirection(
        space,
        item.node.Style(),
        item.BaselineWritingDirection(direction),
    );
    let extra = GetExtraMarginForBaseline(&margins, subgridded, direction, mode);
    StoreItemBaseline(&fragment, direction, font, extra, layout, item);
}
// cpp: layoutng_grid/grid_layout_utils.cc:237-264
pub fn ComputeBaselineOffset(
    item: &GridItemData,
    layout: &GridLayoutData,
    baseline_fragment: &LogicalBoxFragment,
    fragment: &LogicalBoxFragment,
    font: FontBaseline,
    direction: GridTrackSizingDirection,
    available: LayoutUnit,
) -> LayoutUnit {
    if !item.IsBaselineAligned(direction) {
        return LayoutUnit::default();
    }
    let delta = GetTrackBaseline(item, layout, direction)
        - GetLogicalBaseline(
            baseline_fragment,
            font,
            item.IsLastBaselineSpecified(direction),
        );
    if item.BaselineGroup(direction) == BaselineGroup::kMajor {
        return delta;
    }
    available
        - delta
        - if direction == kForColumns {
            fragment.InlineSize()
        } else {
            fragment.BlockSize()
        }
}
// cpp: layoutng_grid/grid_layout_utils.cc:467-494
fn ComputeTrackSizesInRange(
    tracks: &GridLayoutTrackCollection,
    begin: u32,
    count: u32,
) -> Vec<(i32, i32)> {
    let mut sizes = Vec::with_capacity(count as usize);
    for i in begin..begin + count {
        let size = tracks.GetSetOffset(i + 1) - tracks.GetSetOffset(i);
        let track_count = tracks.GetSetTrackCount(i);
        debug_assert!(size >= LayoutUnit::default());
        let size = (size - tracks.GutterSize() * track_count).ClampNegativeToZero();
        debug_assert!(track_count > 0);
        sizes.push((
            size.RawValue() / track_count as i32,
            size.RawValue() % track_count as i32,
        ));
    }
    sizes
}
// cpp: layoutng_grid/grid_layout_utils.cc:498-531
fn ComputeTrackOffsetInRange(
    tracks: &GridLayoutTrackCollection,
    begin: u32,
    count: u32,
    offset: u32,
) -> LayoutUnit {
    if count == 0 || offset == 0 {
        return LayoutUnit::default();
    }
    let sizes = ComputeTrackSizesInRange(tracks, begin, count);
    let floor = offset / count;
    let remaining = offset % count;
    let mut result = tracks.GutterSize() * offset;
    for (i, (quot, rem)) in sizes.into_iter().enumerate() {
        let set_count = floor + u32::from((remaining as usize) > i);
        result += LayoutUnit::FromRawValue(
            (set_count as i32).min(rem) + (set_count.wrapping_mul(quot as u32)) as i32,
        );
    }
    result
}
// cpp: layoutng_grid/grid_layout_utils.cc:534-569
fn TrackOffset<const SNAP: bool>(
    tracks: &GridLayoutTrackCollection,
    range: u32,
    offset: u32,
) -> LayoutUnit {
    let begin = tracks.RangeBeginSetIndex(range);
    let track_count = tracks.RangeTrackCount(range);
    let set_count = tracks.RangeSetCount(range);
    let mut result;
    if offset == track_count {
        debug_assert!(SNAP);
        result = tracks.GetSetOffset(begin + set_count);
    } else {
        debug_assert!(offset != 0 || !SNAP);
        debug_assert!(offset < track_count);
        result = tracks.GetSetOffset(begin)
            + ComputeTrackOffsetInRange(tracks, begin, set_count, offset);
    }
    if SNAP && (set_count != 0 || range != 0) {
        result -= tracks.GutterSize();
    }
    result
}
// cpp: layoutng_grid/grid_layout_utils.h:164-171
// cpp: layoutng_grid/grid_layout_utils.cc:573-599
pub fn TrackStartOffset(tracks: &GridLayoutTrackCollection, range: u32, offset: u32) -> LayoutUnit {
    if tracks.RangeCount() == 0 {
        debug_assert_eq!(range, 0);
        debug_assert_eq!(offset, 0);
        return tracks.GetSetOffset(0);
    }
    let count = tracks.RangeTrackCount(range);
    if offset == count && range == tracks.RangeCount() - 1 {
        return TrackOffset::<true>(tracks, range, offset);
    }
    debug_assert!(offset < count);
    TrackOffset::<false>(tracks, range, offset)
}
// cpp: layoutng_grid/grid_layout_utils.h:173-176
// cpp: layoutng_grid/grid_layout_utils.cc:601-622
pub fn TrackEndOffset(tracks: &GridLayoutTrackCollection, range: u32, offset: u32) -> LayoutUnit {
    if tracks.RangeCount() == 0 {
        debug_assert_eq!(range, 0);
        debug_assert_eq!(offset, 0);
        return tracks.GetSetOffset(0);
    }
    if offset == 0 && range == 0 {
        return TrackOffset::<false>(tracks, range, offset);
    }
    debug_assert!(offset > 0);
    TrackOffset::<true>(tracks, range, offset)
}

// cpp: layoutng_grid/grid_layout_utils.cc:624-662
pub fn AlignmentOffsetForOutOfFlow(
    inline: AxisEdge,
    block: AxisEdge,
    size: LogicalSize,
    pos: &mut LogicalStaticPosition,
) {
    match inline {
        AxisEdge::kStart | AxisEdge::kFirstBaseline => pos.inline_edge = InlineEdge::kInlineStart,
        AxisEdge::kCenter => {
            pos.inline_edge = InlineEdge::kInlineCenter;
            pos.offset.inline_offset += size.inline_size / 2;
        }
        AxisEdge::kEnd | AxisEdge::kLastBaseline => {
            pos.inline_edge = InlineEdge::kInlineEnd;
            pos.offset.inline_offset += size.inline_size;
        }
    }
    match block {
        AxisEdge::kStart | AxisEdge::kFirstBaseline => pos.block_edge = BlockEdge::kBlockStart,
        AxisEdge::kCenter => {
            pos.block_edge = BlockEdge::kBlockCenter;
            pos.offset.block_offset += size.block_size / 2;
        }
        AxisEdge::kEnd | AxisEdge::kLastBaseline => {
            pos.block_edge = BlockEdge::kBlockEnd;
            pos.offset.block_offset += size.block_size;
        }
    }
}
// cpp: layoutng_grid/grid_layout_utils.cc:776-795
pub fn SubgriddedAreaInParent(item: &SubgriddedItemData) -> GridArea {
    if !item.IsSubgrid() {
        return GridArea::default();
    }
    let mut area = item.resolved_position.clone();
    if !item.has_subgridded_columns {
        area.columns = GridSpan::IndefiniteGridSpan(1);
    }
    if !item.has_subgridded_rows {
        area.rows = GridSpan::IndefiniteGridSpan(1);
    }
    if !item.is_parallel_with_root_grid {
        std::mem::swap(&mut area.columns, &mut area.rows);
    }
    area
}
// cpp: layoutng_grid/grid_layout_utils.cc:803-854
pub fn CalculateInitialFragmentGeometryForSubgrid(
    item: &GridItemData,
    space: &ConstraintSpace,
    subtree: &GridSizingSubtree,
) -> FragmentGeometry {
    debug_assert!(item.IsSubgrid());
    let node = &item.node;
    let standalone = if item.is_parallel_with_root_grid {
        !item.has_subgridded_columns
    } else {
        !item.has_subgridded_rows
    };
    if node.IsGrid() && standalone && subtree.IsPresent() {
        let grid = GridNode::new(node.GetLayoutBox());
        return CalculateInitialFragmentGeometryWithMinMaxSizes(
            space,
            &grid,
            std::ptr::null(),
            &|_| grid.ComputeSubgridMinMaxSizes(subtree, space),
            false,
        );
    }
    let needs = std::cell::Cell::new(false);
    let geometry = CalculateInitialFragmentGeometryWithMinMaxSizes(
        space,
        node,
        std::ptr::null(),
        &|_| {
            needs.set(true);
            MinMaxSizesResult::default()
        },
        false,
    );
    if needs.get() {
        return CalculateInitialFragmentGeometry(space, node, std::ptr::null(), true);
    }
    geometry
}
// cpp: layoutng_grid/grid_layout_utils.cc:856-886
pub fn CreateSubgridTrackCollection(
    item: &SubgriddedItemData,
    style: &ComputedStyle,
    space: &ConstraintSpace,
    bsp: &BoxStrut,
    available: LogicalSize,
    direction: GridTrackSizingDirection,
) -> *mut GridLayoutTrackCollection {
    debug_assert!(item.IsSubgrid());
    let columns = if item.is_parallel_with_root_grid {
        direction == kForColumns
    } else {
        direction == kForRows
    };
    let parent = if columns {
        item.Columns(None)
    } else {
        item.Rows(None)
    };
    let ranges = if columns {
        &item.column_range_indices
    } else {
        &item.row_range_indices
    };
    parent.CreateSubgridTrackCollection(
        ranges.begin,
        ranges.end,
        GridTrackSizingAlgorithm::CalculateGutterSizeWithParent(
            style,
            &available,
            direction,
            parent.GutterSize(),
        ),
        &ComputeMarginsForSelf(space, style),
        bsp,
        direction,
        if columns {
            item.is_opposite_direction_in_root_grid_columns
        } else {
            item.is_opposite_direction_in_root_grid_rows
        },
        item.is_auto_placed,
    )
}
// cpp: layoutng_grid/grid_layout_utils.cc:888-919
pub fn CreateSubgridBaselines(
    item: &SubgriddedItemData,
    style: &ComputedStyle,
    space: &ConstraintSpace,
    bsp: &BoxStrut,
    available: LogicalSize,
    direction: GridTrackSizingDirection,
    baselines: &GridTrackBaselines,
) -> *mut GridTrackBaselines {
    debug_assert!(item.IsSubgrid());
    let columns = if item.is_parallel_with_root_grid {
        direction == kForColumns
    } else {
        direction == kForRows
    };
    let parent = if columns {
        item.Columns(None)
    } else {
        item.Rows(None)
    };
    let ranges = if columns {
        &item.column_range_indices
    } else {
        &item.row_range_indices
    };
    parent.CreateSubgridBaselines(
        ranges.begin,
        ranges.end,
        GridTrackSizingAlgorithm::CalculateGutterSizeWithParent(
            style,
            &available,
            direction,
            parent.GutterSize(),
        ),
        &ComputeMarginsForSelf(space, style),
        bsp,
        direction,
        if columns {
            item.is_opposite_direction_in_root_grid_columns
        } else {
            item.is_opposite_direction_in_root_grid_rows
        },
        baselines,
    )
}
// cpp: layoutng_grid/grid_layout_utils.cc:921-941
pub fn InitializeTrackCollection(
    item: &SubgriddedItemData,
    style: &ComputedStyle,
    space: &ConstraintSpace,
    bsp: &BoxStrut,
    available: LogicalSize,
    direction: GridTrackSizingDirection,
    layout: &mut GridLayoutData,
) {
    if layout.HasSubgriddedAxis(direction) {
        debug_assert!(item.IsSubgrid());
        layout.SetTrackCollection(CreateSubgridTrackCollection(
            item, style, space, bsp, available, direction,
        ));
        return;
    }
    crate::track_style::GridSizingTrackCollectionBuildSets(
        unsafe { &mut *layout.SizingCollection(direction) },
        style,
        &available,
    );
}
// cpp: layoutng_grid/grid_layout_utils.cc:952-992
pub fn ValidateMinMaxSizesCache(
    node: &BlockNode,
    subtree: &GridSizingSubtree,
    direction: GridTrackSizingDirection,
) -> bool {
    debug_assert!(subtree.HasValidRootFor(node));
    let mut invalidate = false;
    let mut child = subtree.FirstChild();
    if child.IsPresent() {
        let items = unsafe { &*subtree.GetGridItems() };
        let mut it = items.begin_const();
        let end = items.end_const();
        while it.NotEqual(&end) {
            let item = unsafe { &*it.Get() };
            it.Advance();
            if !item.IsSubgrid() {
                continue;
            }
            debug_assert!(child.IsPresent());
            invalidate |= ValidateMinMaxSizesCache(
                &item.node,
                &child,
                item.RelativeDirectionInSubgrid(direction),
            );
            child = child.NextSibling();
        }
    }
    let layout = unsafe { &*subtree.LayoutData() };
    if layout.IsSubgridWithStandaloneAxis(direction) {
        assert!(node.IsGrid());
        let grid = GridNode::new(node.GetLayoutBox());
        if !invalidate {
            invalidate = grid.ShouldInvalidateSubgridMinMaxSizesCacheFor(layout);
        }
        if invalidate {
            grid.InvalidateSubgridMinMaxSizesCache();
        }
    }
    invalidate
}
// cpp: layoutng_grid/grid_layout_utils.cc:1039-1061
pub fn LargestAutoPlacedSubgridContribution(
    start: LayoutUnit,
    end: LayoutUnit,
    delta: LayoutUnit,
    span: u32,
) -> LayoutUnit {
    if span == 1 {
        return start + end;
    }
    let half = delta / 2i32;
    if span == 2 {
        return (start + half).max(end + half);
    }
    (start + half).max(delta).max(end + half)
}
// cpp: layoutng_grid/grid_layout_utils.cc:1063-1160
pub fn AccommodateSubgridExtraMargins(
    subtree: &GridSizingSubtree,
    tracks: &mut GridSizingTrackCollection,
    direction: GridTrackSizingDirection,
) {
    let items = unsafe { &*subtree.GetGridItems() };
    let range = items.IncludeSubgriddedItemsConst();
    let mut it = range.begin();
    let end = range.end();
    while it.NotEqual(&end) {
        let item = unsafe { &*it.Get() };
        it.Advance();
        if !item.MustConsiderGridItemsForSizing(direction) {
            continue;
        }
        if !item.is_auto_placed && !item.IsSpanningIntrinsicTrack(direction) {
            continue;
        }
        debug_assert!(item.IsSubgrid());
        let columns = item.RelativeDirectionInSubgrid(direction) == kForColumns;
        let layout = unsafe { &*subtree.SubgridSizingSubtree(item).LayoutData() };
        let sub = unsafe {
            &*if columns {
                layout.Columns()
            } else {
                layout.Rows()
            }
        };
        let mut start = sub.StartExtraMarginDefault();
        let mut finish = sub.EndExtraMarginDefault();
        if item.IsOppositeDirectionInRootGrid(direction) {
            std::mem::swap(&mut start, &mut finish);
        }
        if item.is_auto_placed {
            let span = item.Span(direction);
            let count = if span.IsTranslatedDefinite() {
                span.IntegerSpan()
            } else {
                span.IndefiniteSpanSize()
            };
            let largest = LargestAutoPlacedSubgridContribution(
                start,
                finish,
                sub.AccumulatedGutterSizeDelta(),
                count,
            );
            if largest == LayoutUnit::default() {
                continue;
            }
            for i in 0..tracks.base.GetSetCount() {
                let contribution = largest * tracks.base.GetSetTrackCount(i);
                AccommodateExtraMargin(tracks, contribution, i);
            }
            continue;
        }
        let indices = item.SetIndices(direction);
        let span = indices.end - indices.begin;
        let last = indices.begin + span - 1;
        if indices.begin < last {
            AccommodateExtraMargin(tracks, start, indices.begin);
            AccommodateExtraMargin(tracks, finish, last);
        } else {
            AccommodateExtraMargin(tracks, start + finish, indices.begin);
        }
    }
}
// cpp: layoutng_grid/grid_layout_utils.cc:1071-1078
fn AccommodateExtraMargin(tracks: &mut GridSizingTrackCollection, extra: LayoutUnit, index: u32) {
    let set = unsafe { &mut *tracks.GetSetAt(index) };
    if set.track_size.HasIntrinsicMinTrackBreadth() && set.BaseSize() < extra {
        set.IncreaseBaseSize(extra);
    }
}

// cpp: layoutng_grid/grid_layout_utils.cc:1159-1184
// Source explicit template instantiations are monomorphized from the shared
// builder functions when GridLayoutAlgorithm calls them; no duplicate body.
