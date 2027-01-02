use crate::geometry::GridLayoutData;
use crate::{
    node::GridNode,
    tree::{GridSizingSubtree, SubgriddedItemData},
    track_sizing::GridTrackSizingAlgorithm,
};
use foundation::LayoutUnit;
use foundation::WritingMode;
use crate::items::GridItemData;
use layout_base::logical_box_fragment::LogicalBoxFragment;
use crate::tracks::{GridSizingTrackCollection, SubgridAxis};
use layout_base::{
    internal::{
        block_node::BlockNode,
        constraint_space::ConstraintSpace,
        length_utils::*,
        min_max_sizes::MinMaxSizesResult,
    },
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
};
use layout_geometry::geometry::{
    box_strut::BoxStrut,
    fragment_geometry::FragmentGeometry,
    logical_size::LogicalSize,
};
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_area::GridArea,
    grid_enums::GridTrackSizingDirection::{self, *},
};

// Blink core/layout/grid/grid_layout_utils.cc:144-163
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
    item.GetExtraMarginForBaseline(direction, margins, tracks)
}
// Blink core/layout/grid/grid_layout_utils.cc:183-208
pub fn MeasureAndStoreItemBaseline(
    result: &LayoutResult,
    item: &mut GridItemData,
    subgridded: &SubgriddedItemData,
    space: &ConstraintSpace,
    direction: GridTrackSizingDirection,
    mode: WritingMode,
    layout: &mut GridLayoutData,
) {
    let physical = foundation::To::<PhysicalBoxFragment>(result.GetPhysicalFragment());
    let fragment = LogicalBoxFragment::new(item.BaselineWritingDirection(direction), unsafe {
        &*physical
    });
    item.SetAlignmentFallback(direction, fragment.FirstBaseline().is_none());
    if !item.IsBaselineAligned(direction) {
        return;
    }
    let margins = ComputeMarginsForDirection(
        space,
        item.node.Style(),
        item.BaselineWritingDirection(direction),
    );
    let extra = GetExtraMarginForBaseline(&margins, subgridded, direction, mode);
    layout.BaselinesMut(direction).StoreItemBaseline(item, direction, &fragment, extra);
}
// cpp: layoutng_grid/grid_layout_utils.cc:803-854
pub fn CalculateInitialFragmentGeometryForSubgrid(
    item: &GridItemData,
    space: &ConstraintSpace,
    subtree: &GridSizingSubtree,
) -> FragmentGeometry {
    debug_assert!(item.IsSubgrid());
    let node = &item.node;
    let standalone = !item.HasSubgriddedAxis(item.RelativeDirectionInSubgrid(kForColumns));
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
// Blink core/layout/grid/grid_layout_utils.cc:1077-1140. An orthogonal
// child exchanges parent axes for both the tracks and their baselines.
impl SubgriddedItemData {
    // Blink grid_layout_utils.cc:761-781. Only inherited axes have a
    // definite span. The child line resolver uses its own writing mode.
    pub fn SubgriddedAreaInParent(&self) -> GridArea {
        let mut area = GridArea::default();
        if self.IsSubgrid() {
            for direction in [kForColumns, kForRows] {
                if self.HasSubgriddedAxis(direction) {
                    area.SetSpan(self.Span(direction), self.RelativeDirectionInSubgrid(direction));
                }
            }
        }
        area
    }

    fn InheritedAxis(
        &self,
        style: &ComputedStyle,
        space: &ConstraintSpace,
        bsp: &BoxStrut,
        available: LogicalSize,
        direction: GridTrackSizingDirection,
    ) -> SubgridAxis<'_> {
        let parent = match self.RelativeDirectionInSubgrid(direction) {
            kForColumns => self.Columns(None),
            kForRows => self.Rows(None),
        };
        let gutter = GridTrackSizingAlgorithm::CalculateGutterSizeWithParent(
            style,
            &available,
            direction,
            parent.GutterSize(),
        );
        SubgridAxis::new(
            parent,
            self,
            direction,
            gutter,
            &ComputeMarginsForSelf(space, style),
            bsp,
        )
    }

    pub fn InheritTracks(
        &self,
        style: &ComputedStyle,
        space: &ConstraintSpace,
        bsp: &BoxStrut,
        available: LogicalSize,
        direction: GridTrackSizingDirection,
        layout: &mut GridLayoutData,
    ) {
        let axis = self.InheritedAxis(style, space, bsp, available, direction);
        layout.SetTrackCollection(foundation::MakeGarbageCollected(axis.Tracks()));
    }

    pub fn InheritBaselines(
        &self,
        style: &ComputedStyle,
        space: &ConstraintSpace,
        bsp: &BoxStrut,
        available: LogicalSize,
        direction: GridTrackSizingDirection,
        layout: &mut GridLayoutData,
    ) {
        if let Some(parent) = self.ParentBaselines(self.RelativeDirectionInSubgrid(direction)) {
            let axis = self.InheritedAxis(style, space, bsp, available, direction);
            layout.SetBaselines(
                direction,
                axis.Baselines(parent, self.InitialBaselineSpan()),
            );
        }
    }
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
        item.InheritTracks(style, space, bsp, available, direction, layout);
        return;
    }
    unsafe { &mut *layout.SizingCollection(direction) }.BuildSets(style, &available);
}

impl crate::algorithm::GridLayoutAlgorithm {
    // Blink grid_layout_algorithm.cc:1264-1281 and
    // grid_lanes_layout_algorithm.cc:2789-2834. Grid Lanes validates
    // the inherited axis once. Completing the standalone axis is a
    // recursive sizing step, even when Grid owns a separate sizing tree.
    pub(super) fn ValidateSubgridSizes(
        &self,
        subtree: &GridSizingSubtree,
        direction: GridTrackSizingDirection,
    ) {
        let mut rebuild = false;
        if let Some(parent) = self.ParentItem().LanesParent() {
            let axis = parent.tracks.Direction();
            if direction != parent.item.RelativeDirectionInSubgrid(axis) {
                return;
            }
            // Lines 523-560,1284-1317,2836-2875. A moved automatic span
            // replaces the placeholder tracks at every nested level.
            rebuild = parent.item.is_auto_placed
                && parent.item.StartLine(axis) != parent.tracks.start_offset;
        }
        ValidateMinMaxSizesCache(self.Node(), subtree, direction, rebuild);
    }
}

// cpp: layoutng_grid/grid_layout_utils.cc:952-992
fn ValidateMinMaxSizesCache(
    node: &BlockNode,
    subtree: &GridSizingSubtree,
    direction: GridTrackSizingDirection,
    rebuild: bool,
) -> bool {
    debug_assert!(subtree.HasValidRootFor(node));
    let mut invalidate = rebuild;
    let mut child = subtree.FirstChild();
    if child.IsPresent() {
        let items = unsafe { &*subtree.GetGridItems() };
        for item in items.DirectItems() {
            if !item.IsSubgrid() {
                continue;
            }
            debug_assert!(child.IsPresent());
            invalidate |= ValidateMinMaxSizesCache(
                &item.node,
                &child,
                item.RelativeDirectionInSubgrid(direction),
                rebuild,
            );
            child = child.NextSibling();
        }
    }
    let layout = unsafe { &*subtree.LayoutData() };
    if rebuild || layout.IsSubgridWithStandaloneAxis(direction) {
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
    for item in items.IncludeSubgriddedItems() {
        if !item.MustConsiderGridItemsForSizing(direction) {
            continue;
        }
        if !item.is_auto_placed && !item.IsSpanningIntrinsicTrack(direction) {
            continue;
        }
        debug_assert!(item.IsSubgrid());
        let layout = unsafe { &*subtree.SubgridSizingSubtree(item).LayoutData() };
        let sub = layout.Tracks(item.RelativeDirectionInSubgrid(direction));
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
    let set = tracks.GetSetAt(index);
    if set.track_size.HasIntrinsicMinTrackBreadth() && set.BaseSize() < extra {
        set.IncreaseBaseSize(extra);
    }
}

// cpp: layoutng_grid/grid_layout_utils.cc:1159-1184
// Source explicit template instantiations are monomorphized from the shared
// builder functions when GridLayoutAlgorithm calls them; no duplicate body.
