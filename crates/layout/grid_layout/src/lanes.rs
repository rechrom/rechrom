use crate::{
    algorithm::GridLayoutAlgorithm,
    builder::BuildGridSizingTree,
    geometry::GridLayoutSubtree,
    items::GridItemData,
    positions::SubgridProjection,
    sizing::{CalculateInitialFragmentGeometryForSubgrid, LargestAutoPlacedSubgridContribution},
    tree::{GridSizingSubtree, NoGridSizingSubtree, SubgriddedItemData},
};
use grid_tracks::lanes::GridLanesSubgrid;
use layout_base::internal::{
    constraint_space::ConstraintSpace,
    layout_algorithm::LayoutAlgorithmParams,
    layout_object_factory_set::{GridSubgridItemMargins, GridSubgridItemsRequest, GridSubgridLayoutRequest},
};
use layout_style::style::grid_enums::GridTrackSizingDirection;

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
        root.VisitSubgridItems(owner, direction, projection, &mut request);
    });
}

impl GridSizingSubtree {
    fn VisitSubgridItems(
        &self,
        owner: &GridItemData,
        parent_axis: GridTrackSizingDirection,
        projection: SubgridProjection,
        request: &mut GridSubgridItemsRequest<'_>,
    ) {
        let axis = owner.RelativeDirectionInSubgrid(parent_axis);
        let layout = unsafe { &*self.LayoutData() };
        let tracks = layout.Tracks(axis);
        let items = unsafe { &*self.GetGridItems() };
        for child in items.DirectItems() {
            // The parent requests its inherited axis, independently of
            // which standalone axes participate in the local sizing pass.
            if child.HasSubgriddedAxis(axis) {
                self.SubgridSizingSubtree(child).VisitSubgridItems(
                    child,
                    axis,
                    projection.Nested(child, axis),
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
            // grid_layout_utils.cc:144-163. Only the shared edge participates
            // in alignment. The item's own margin is resolved when measuring it.
            let baseline = child.GetExtraMarginForBaseline(axis, &Default::default(), tracks);
            (request.visit)(
                &child.node,
                owner.node.Style(),
                projection.Project(*child.Span(axis)),
                GridSubgridItemMargins {
                    contribution,
                    baseline,
                },
            );
        }
    }
}
