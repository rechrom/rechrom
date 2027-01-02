//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:3136-3300.
//! The grid area is common to placement and fragmentation. Only an
//! unfragmented pass can supply a subgrid's inherited track geometry.
use crate::algorithm::Base;
use foundation::{kIndefiniteSize, LayoutUnit, MakeGarbageCollected};
use grid_tracks::{
    items::GridItemData,
    lanes::{GridLanesSubgrid, LaneTracks},
    tracks::GridLayoutTrackCollection,
};
use layout_base::internal::{
    constraint_space::{ConstraintSpace, LayoutResultCacheSlot},
    constraint_space_builder::ConstraintSpaceBuilder,
    fragmentation_utils::SetupSpaceBuilderForFragmentationFromBuilder,
    layout_object_factory_set::{GridSubgridLayoutRequest, IGridLayoutEngine},
    layout_pass_scope::LayoutPassScope,
    length_utils::ComputeMinAndMaxContentContributionForSelf,
};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::grid_enums::GridTrackSizingDirection::{kForColumns, kForRows};

pub(super) fn WithGrid<R>(call: impl FnOnce(&dyn IGridLayoutEngine) -> R) -> R {
    LayoutPassScope::WithAlgorithms(|installed| {
        let Some(grid) = installed.grid.as_deref() else {
            crate::Unsupported("Grid Lanes subgrid requires the Grid package");
        };
        call(grid)
    })
}

// The stacking axis keeps its original percentage basis.
fn GridArea(
    mut available: LogicalSize,
    item: &GridItemData,
    tracks: &GridLayoutTrackCollection,
) -> (LogicalSize, LayoutUnit) {
    let size = item.CalculateAvailableSize(tracks, None);
    if tracks.Direction() == kForColumns {
        available.inline_size = size;
    } else {
        available.block_size = size;
    }
    (available, size)
}

pub(super) fn ForPlacement(
    base: &Base,
    available: LogicalSize,
    item: &mut GridItemData,
    tracks: &LaneTracks,
    slot: LayoutResultCacheSlot,
) -> (ConstraintSpace, LayoutUnit) {
    item.ComputeSetIndices(tracks);
    let (available, size) = GridArea(available, item, tracks);
    // Lines 1321-1339,3217-3242. Keep the same max-content constraint
    // used in track sizing if the child's inline axis is the indefinite
    // stacking axis. Its percentage basis stays indefinite.
    let mut fixed = LogicalSize::new(kIndefiniteSize, kIndefiniteSize);
    let parallel = item.is_parallel_with_root_grid;
    let inline = if parallel {
        available.inline_size
    } else {
        available.block_size
    };
    if matches!(slot, LayoutResultCacheSlot::kLayout)
        && parallel == (tracks.Direction() == kForRows)
        && inline == kIndefiniteSize
    {
        let measure = ChildSpace::Tracks(tracks).Build(
            base,
            item,
            fixed,
            LayoutResultCacheSlot::kMeasure,
            fixed,
        );
        let sizes = ComputeMinAndMaxContentContributionForSelf(&item.node, &measure);
        item.is_sizing_dependent_on_block_size |= sizes.depends_on_block_constraints;
        if parallel {
            fixed.inline_size = sizes.sizes.max_size;
        } else {
            fixed.block_size = sizes.sizes.max_size;
        }
    }
    (
        ChildSpace::Tracks(tracks).Build(base, item, available, slot, fixed),
        size,
    )
}

// Blink lines 898-901,939-945 and Chromium 156 lines 951-954,993-999.
// The item keeps its resolved area. Neither version passes a child
// layout subtree to the fragment, including for the first fragment.
pub(super) fn ForFragment(
    base: &Base,
    available: LogicalSize,
    item: &GridItemData,
    tracks: &GridLayoutTrackCollection,
    offset: LayoutUnit,
) -> ConstraintSpace {
    let (available, _) = GridArea(available, item, tracks);
    ChildSpace::Fragment(offset).Build(
        base,
        item,
        available,
        LayoutResultCacheSlot::kLayout,
        LogicalSize::new(kIndefiniteSize, kIndefiniteSize),
    )
}

pub(super) enum ChildSpace<'a> {
    Contribution,
    Tracks(&'a LaneTracks),
    Fragment(LayoutUnit),
}

impl ChildSpace<'_> {
    pub(super) fn Build(
        self,
        base: &Base,
        item: &GridItemData,
        containing: LogicalSize,
        slot: LayoutResultCacheSlot,
        fixed: LogicalSize,
    ) -> ConstraintSpace {
        let mut builder = ConstraintSpaceBuilder::new_with_inline_size_adjustment(
            base.GetConstraintSpace(),
            item.node.Style().GetWritingDirection(),
            true,
            false,
        );
        builder.SetCacheSlot(slot);
        builder.SetIsPaintedAtomically(true);
        let mut available = containing;
        if fixed.inline_size != kIndefiniteSize {
            available.inline_size = fixed.inline_size;
            builder.SetIsFixedInlineSize(true);
        }
        if fixed.block_size != kIndefiniteSize {
            available.block_size = fixed.block_size;
            builder.SetIsFixedBlockSize(true);
        }
        builder.SetAvailableSize(available);
        builder.SetPercentageResolutionSize(containing);
        builder.SetInlineAutoBehavior(item.column_auto_behavior);
        builder.SetBlockAutoBehavior(item.row_auto_behavior);
        match self {
            Self::Tracks(tracks) if item.IsSubgrid() => {
                let data = MakeGarbageCollected(GridLanesSubgrid::new(tracks, item, base.Style()));
                unsafe { builder.SetAlgorithmConstraint(data) };
                // The sizing visitor needs the parent axis. The layout
                // cache compares the child's finalized tracks on both axes.
                if slot == LayoutResultCacheSlot::kLayout {
                    let mut space = builder.ToConstraintSpace();
                    WithGrid(|grid| {
                        grid.FinalizeSubgridConstraints(GridSubgridLayoutRequest::new(&mut space));
                    });
                    return space;
                }
            }
            Self::Fragment(offset) if base.GetConstraintSpace().HasBlockFragmentation() => {
                SetupSpaceBuilderForFragmentationFromBuilder(
                    &base.container_builder_,
                    &item.node,
                    offset,
                    &mut builder,
                );
            }
            _ => {}
        }
        builder.ToConstraintSpace()
    }
}
