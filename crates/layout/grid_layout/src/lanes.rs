use crate::{
    lines::GridLineResolver,
    tree::{GridSizingTree, SubgriddedItemData},
};
use layout_base::internal::{
    block_node::BlockNode, constraint_space::ConstraintSpace,
    layout_object_factory_set::GridSubgridItemMargins,
};
use layout_geometry::geometry::fragment_geometry::FragmentGeometry;
use layout_style::style::{
    computed_style::ComputedStyle,
    grid_area::{GridArea, GridSpan},
};

// cpp: layoutng_grid/grid_lanes_extension.h:19-29
pub struct GridLanesSizingSubtreeRequest<'a> {
    pub node: &'a BlockNode,
    pub fragment_geometry: &'a FragmentGeometry,
    pub space: &'a ConstraintSpace,
    pub subgrid_area: &'a GridArea,
    pub subgridded_item: &'a SubgriddedItemData,
    pub parent_line_resolver: &'a GridLineResolver,
    pub can_inherit_line_names_from_parent: bool,
    pub sizing_tree: &'a mut GridSizingTree,
    pub must_invalidate_placement_cache: bool,
}
// cpp: layoutng_grid/grid_lanes_extension.h:31-38
pub struct GridLanesSubgriddedItemsRequest<'a> {
    pub node: &'a BlockNode,
    pub root_grid_style: &'a ComputedStyle,
    pub subgrid_style: &'a ComputedStyle,
    pub consider_columns: bool,
    pub must_invalidate_placement_cache: *mut bool,
    pub parent_is_auto_placed: bool,
}

// Blink core/layout/grid_lanes/grid_lanes_layout_algorithm.cc:2836-2875,
// grid/grid_layout_utils.cc:776-795,856-886. Convert the resolved parent
// axis to Grid's normal subgrid input. Grid owns the standalone axis and
// recurses into its descendants through the existing sizing tree.
pub(super) fn ParentItem(space: &ConstraintSpace) -> SubgriddedItemData {
    let constraint = space.AlgorithmConstraint::<grid_tracks::lanes::GridLanesSubgrid>();
    let Some(parent) = (unsafe { constraint.as_ref() }) else {
        return SubgriddedItemData::default();
    };
    let mut layout = crate::geometry::GridLayoutData::default();
    layout.SetTrackCollection(parent.tracks.collection.Get());
    layout.SetBaselines(parent.tracks.Direction(), parent.tracks.baselines.Get());
    SubgriddedItemData::new(
        &parent.item,
        foundation::MakeGarbageCollected(layout),
        parent.Style().GetWritingMode(),
    )
}

// Blink grid_sizing_tree_builder_impl.h:45-108 and
// grid_lanes/grid_lanes_node.cc:247-281. Use Grid's own sizing tree for
// placement, auto-repeat, nested grids and accumulated edge adjustments.
// The standalone axis does not participate in the parent's track sizing.
pub(super) fn VisitSubgridItems(
    request: layout_base::internal::layout_object_factory_set::GridSubgridItemsRequest<'_>,
) {
    let space = request.space;
    use crate::{
        algorithm::GridLayoutAlgorithm,
        builder::BuildGridSizingTree,
        sizing::CalculateInitialFragmentGeometryForSubgrid,
        track_sizing::SizingConstraint,
        tree::{GridSizingSubtree, NoGridSizingSubtree},
    };
    use layout_base::internal::layout_algorithm::LayoutAlgorithmParams;
    let constraint = space.AlgorithmConstraint::<grid_tracks::lanes::GridLanesSubgrid>();
    let parent = unsafe { constraint.as_ref() }.expect("missing Grid Lanes sizing input");
    let owner = &parent.item;
    let direction = parent.tracks.Direction();
    let geometry = CalculateInitialFragmentGeometryForSubgrid(owner, space, &NoGridSizingSubtree());
    let params = LayoutAlgorithmParams::new(owner.node.clone(), &geometry, space);
    let algorithm = GridLayoutAlgorithm::new(&params);
    let mut tree = BuildGridSizingTree(
        &algorithm,
        &algorithm.RootLineResolver(),
        None,
        SizingConstraint::kLayout,
        false,
    );
    let root = GridSizingSubtree::new(&mut tree, 0);
    // Building a nested child's constraint space reads the indices on
    // both axes, even though only one axis contributes to Grid Lanes.
    algorithm.InitializeTrackSizes(&root, algorithm.ParentItem(), None);
    Visit(&root, owner, direction, request.visit);
}

fn Visit(
    subtree: &crate::tree::GridSizingSubtree,
    owner: &crate::items::GridItemData,
    parent_axis: layout_style::style::grid_enums::GridTrackSizingDirection,
    visit: &mut dyn FnMut(&BlockNode, &ComputedStyle, GridSpan, GridSubgridItemMargins),
) {
    use crate::sizing::LargestAutoPlacedSubgridContribution;
    use layout_style::style::grid_enums::GridTrackSizingDirection::kForColumns;

    let axis = owner.RelativeDirectionInSubgrid(parent_axis);
    let layout = unsafe { &*subtree.LayoutData() };
    let tracks = unsafe {
        &*if axis == kForColumns {
            layout.Columns()
        } else {
            layout.Rows()
        }
    };
    let span = owner.Span(parent_axis);
    let mut deliver = |child: &BlockNode, container: &ComputedStyle, mut local: GridSpan, extra| {
        if owner.is_auto_placed || local.IsIndefinite() {
            local = GridSpan::IndefiniteGridSpan(local.SpanSize());
        } else {
            if owner.IsOppositeDirectionInRootGrid(parent_axis) {
                local = GridSpan::TranslatedDefiniteGridSpan(
                    span.SpanSize() - local.EndLine(),
                    span.SpanSize() - local.StartLine(),
                );
            }
            local.Translate(span.StartLine());
        }
        visit(child, container, local, extra);
    };
    let items = unsafe { &*subtree.GetGridItems() };
    let mut it = items.begin_const();
    let end = items.end_const();
    while it.NotEqual(&end) {
        let child = unsafe { &*it.Get() };
        it.Advance();
        // Grid's own sizing flags describe standalone axes. Here the
        // parent is asking for contributions on the inherited axis.
        let inherits = if axis == kForColumns {
            child.has_subgridded_columns
        } else {
            child.has_subgridded_rows
        };
        if inherits {
            Visit(
                &subtree.SubgridSizingSubtree(child),
                child,
                axis,
                &mut deliver,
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
        deliver(
            &child.node,
            owner.node.Style(),
            *child.Span(axis),
            GridSubgridItemMargins {
                contribution,
                baseline,
            },
        );
    }
}
