use crate::{
    algorithm::GridLayoutAlgorithm,
    builder::BuildGridSizingTree,
    geometry::GridLayoutSubtree,
    items::GridItemData,
    positions::SubgridProjection,
    sizing::{CalculateInitialFragmentGeometryForSubgrid, LargestAutoPlacedSubgridContribution},
    tree::{GridSizingSubtree, NoGridSizingSubtree, SubgriddedItemData},
};
use grid_tracks::{lanes::GridLanesSubgrid, track_sizing::SizingConstraint};
use layout_base::internal::{
    constraint_space::ConstraintSpace,
    layout_algorithm::LayoutAlgorithmParams,
    layout_object_factory_set::{
        GridSubgridItemMetrics, GridSubgridItemsRequest, GridSubgridLayoutRequest,
    },
};
use layout_style::style::grid_enums::GridTrackSizingDirection::kForRows;

// Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:2836-2875,
// grid/grid_layout_utils.cc:1077-1140. The constraint retains the resolved
// axis. Grid owns the standalone axis and its descendants' sizing tree.
pub(super) fn ParentItem(space: &ConstraintSpace) -> SubgriddedItemData {
    let constraint = space.AlgorithmConstraint::<GridLanesSubgrid>();
    let Some(parent) = (unsafe { constraint.as_ref() }) else {
        return SubgriddedItemData::default();
    };
    SubgriddedItemData::Lanes(parent)
}

// The builder borrows the initial fragment geometry for the entire pass.
fn WithSubgridAlgorithm<R>(
    space: &ConstraintSpace,
    run: impl FnOnce(&GridLanesSubgrid, &mut GridLayoutAlgorithm) -> R,
) -> R {
    let constraint = space.AlgorithmConstraint::<GridLanesSubgrid>();
    let parent = unsafe { constraint.as_ref() }.expect("missing Grid Lanes sizing input");
    let owner = &parent.item;
    let geometry = CalculateInitialFragmentGeometryForSubgrid(owner, space, &NoGridSizingSubtree());
    let params = LayoutAlgorithmParams::new(owner.node.clone(), &geometry, space);
    run(parent, &mut GridLayoutAlgorithm::new(&params))
}

// Blink grid_lanes_layout_algorithm.cc:1318-1378 and
// grid_layout_algorithm.cc:386-414. Cache the finalized geometry of the
// whole subtree. A parent style change alone cannot decide reuse.
pub(super) fn FinalizeSubgridConstraints(request: GridSubgridLayoutRequest<'_>) {
    let subtree = WithSubgridAlgorithm(request.Space(), |_, algorithm| {
        let (tree, _) = algorithm.SizeGridTracks(None);
        GridLayoutSubtree::new(tree.FinalizeTree(), 0)
    });
    request.SetSubtree(subtree);
}

// Blink grid/grid_layout_utils.h:350-402 and
// grid_lanes/grid_lanes_node.cc:247-281. Use Grid's own sizing tree for
// placement, auto-repeat, nested grids and accumulated edge adjustments.
// The standalone axis does not participate in the parent's track sizing.
pub(super) fn VisitSubgridItems(mut request: GridSubgridItemsRequest<'_>) {
    WithSubgridAlgorithm(request.space, |parent, algorithm| {
        let owner = &parent.item;
        let direction = parent.tracks.Direction();
        let mut tree = BuildGridSizingTree(algorithm, &algorithm.RootLineResolver(), None);
        let root = GridSizingSubtree::new(&mut tree, 0);
        // Building a nested child's constraint space reads the indices on
        // both axes, even though only one axis contributes to Grid Lanes.
        algorithm.InitializeTrackSizes(&root, algorithm.ParentItem(), None);
        let projection = SubgridProjection::ForLanes(owner, direction);
        // grid_lanes_layout_algorithm.cc:2763-2835. Standalone columns
        // are sized before row contributions. Standalone rows can wait
        // for the inherited columns. Translate the axis at each subgrid.
        let sizing = parent.tracks.sizing_constraint;
        if direction == kForRows || sizing.is_none() {
            algorithm.CompleteTrackSizingAlgorithm(
                &root,
                algorithm.ParentItem(),
                projection.StackingAxis(),
                sizing.unwrap_or(SizingConstraint::kLayout),
                std::ptr::null_mut(),
            );
        }
        root.VisitSubgridItems(owner, projection, &mut request);
    });
}

impl GridSizingSubtree {
    fn VisitSubgridItems(
        &self,
        owner: &GridItemData,
        projection: SubgridProjection,
        request: &mut GridSubgridItemsRequest<'_>,
    ) {
        let axis = projection.local_axis;
        let layout = unsafe { &*self.LayoutData() };
        let tracks = layout.Tracks(axis);
        let stacking_tracks = layout.Tracks(projection.StackingAxis());
        let items = unsafe { &*self.GetGridItems() };
        for child in items.DirectItems() {
            // The parent requests its inherited axis, independently of
            // which standalone axes participate in the local sizing pass.
            if child.HasSubgriddedAxis(axis) {
                self.SubgridSizingSubtree(child).VisitSubgridItems(
                    child,
                    projection.Nested(child),
                    request,
                );
                continue;
            }
            // Blink grid_lanes_layout_algorithm.cc:2020-2051.
            let contribution = if child.is_auto_placed {
                LargestAutoPlacedSubgridContribution(
                    tracks.StartExtraMarginDefault(),
                    tracks.EndExtraMarginDefault(),
                    tracks.AccumulatedGutterSizeDelta(),
                    tracks.GetSetCount(),
                )
            } else {
                let indices = child.SetIndices(axis);
                tracks.StartExtraMargin(indices.begin) + tracks.EndExtraMargin(indices.end)
            };
            // grid_layout_utils.cc:144-163. Use the original child's
            // alignment before the visitor projects it into Grid Lanes.
            let baseline = child.TrackBaselineMargin(projection.root_axis, tracks);
            (request.visit)(
                &child.node,
                owner.node.Style(),
                projection.Project(*child.Span(axis)),
                GridSubgridItemMetrics {
                    // grid_lanes_layout_algorithm.cc:3293-3344. The leaf
                    // can share only part of the standalone track list.
                    stacking_size: child.CalculateAvailableSize(stacking_tracks, None),
                    contribution,
                    baseline,
                },
            );
        }
    }
}
