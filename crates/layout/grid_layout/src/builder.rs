use crate::geometry::{GridLayoutData, GridLayoutSubtree, GridLayoutTree};
use crate::{
    algorithm::GridLayoutAlgorithm,
    sizing::*,
    lines::GridLineResolver,
    node::GridNode,
    tree::{
        GridSizingSubtree, GridSizingTree, NoGridSizingSubtree,
        SubgriddedItemData,
    },
    track_sizing::SizingConstraint,
};
use foundation::{HeapVector, MakeGarbageCollected, Member};
use crate::items::{GridItemData, GridItems};
use layout_base::internal::{
    layout_algorithm::LayoutAlgorithmParams,
    layout_box::LayoutBox,
};
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, *};

// Blink grid/grid_item.cc:189-209. Only a Grid box can be a subgrid.
// Grid Lanes can supply the parent axis through the root constraint space.
// All subsequent placement and recursive sizing in this tree belong to Grid.
// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:47-108
pub fn AppendSubgriddedItems(node: &GridNode, items: &mut GridItems) {
    let root = node.Style();
    let mut i = 0;
    while i < items.Size() {
        let current = items.At(i) as *mut GridItemData;
        i += 1;
        let item = unsafe { &*current };
        if !item.must_consider_grid_items_for_column_sizing
            && !item.must_consider_grid_items_for_row_sizing
        {
            continue;
        }
        debug_assert!(item.node.IsGrid());
        let mut invalidate = false;
        let grid = GridNode::new(item.node.GetLayoutBox());
        let sub = grid.ConstructGridItemsWithStyles(
            grid.CachedLineResolver(),
            root,
            grid.Style(),
            item.must_consider_grid_items_for_column_sizing,
            item.must_consider_grid_items_for_row_sizing,
            &mut invalidate,
            item.is_auto_placed,
            None,
            None,
        );
        debug_assert!(
            !invalidate,
            "cached line resolver must produce the same placement"
        );
        let child = unsafe { &mut *sub };
        let mut it = child.begin();
        let end = child.end();
        while it.NotEqual(&end) {
            let subitem = unsafe { &mut *it.Get() };
            it.Advance();
            subitem.is_subgridded_to_parent_grid = true;
            if !item.is_parallel_with_root_grid {
                std::mem::swap(
                    &mut subitem.resolved_position.columns,
                    &mut subitem.resolved_position.rows,
                );
            }
            node.AdjustSubgriddedItemSpan(item, subitem);
        }
        crate::items::GridItemsAppendProvider(items, sub);
    }
}

// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:111-280
fn BuildGridSizingSubtree(
    algorithm: &GridLayoutAlgorithm,
    resolver: &GridLineResolver,
    tree: &mut GridSizingTree,
    oof: Option<&mut HeapVector<Member<LayoutBox>>>,
    subgrid: &SubgriddedItemData,
    mut invalidate: bool,
    ignore_children: bool,
) {
    let node = algorithm.Node();
    let style = node.Style();
    tree.AddToPreorderTraversal(node);
    let space = algorithm.GetConstraintSpace();
    let mode = space.GetWritingMode();
    let mut nested = false;
    let items = if ignore_children {
        MakeGarbageCollected(GridItems::default())
    } else {
        node.ConstructGridItems(
            resolver,
            &mut invalidate,
            subgrid.IsPresent() && subgrid.is_auto_placed,
            oof,
            Some(&mut nested),
        )
    };
    let layout = MakeGarbageCollected(GridLayoutData::default());
    let area = SubgriddedAreaInParent(subgrid);
    // Both axes exist in Grid. Only standalone axes get a sizing collection,
    // first for the direct items and again after projecting descendants.
    let build_collections = |items: &mut GridItems, layout: &mut GridLayoutData| {
        for direction in [kForColumns, kForRows] {
            if area.Span(direction).IsIndefinite() {
                algorithm.BuildSizingCollection(direction, resolver, items, layout);
            }
        }
    };
    unsafe { build_collections(&mut *items, &mut *layout) };
    if !nested {
        tree.SetSizingNodeData(node, items, layout);
        return;
    }
    for direction in [kForColumns, kForRows] {
        InitializeTrackCollection(
            subgrid,
            style,
            space,
            algorithm.BorderScrollbarPadding(),
            algorithm.GetGridAvailableSize(),
            direction,
            unsafe { &mut *layout },
        );
    }
    for direction in [kForColumns, kForRows] {
        if area.Span(direction).IsIndefinite() {
            unsafe { &mut *(*layout).SizingCollection(direction) }.CacheDefiniteSetsGeometry();
        }
    }
    let mut it = unsafe { &mut *items }.begin();
    let end = unsafe { &mut *items }.end();
    // The source mutating range and const end cover the same direct-item bound.
    while it.NotEqual(&end) {
        let item = unsafe { &mut *it.Get() };
        it.Advance();
        if !item.IsSubgrid() {
            continue;
        }
        debug_assert!(item.node.IsGrid());
        node.ComputeSetIndicesForSubgrid(item, unsafe { &mut *layout });
        let data = SubgriddedItemData::new(item, layout, mode);
        let child_space = algorithm.CreateSubgridConstraintSpace(&data);
        let geometry =
            CalculateInitialFragmentGeometryForSubgrid(item, &child_space, &NoGridSizingSubtree());
        let params = LayoutAlgorithmParams::new(item.node.clone(), &geometry, &child_space);
        let child = GridLayoutAlgorithm::new(&params);
        let child_resolver = child.BuildGridLineResolver(
            &SubgriddedAreaInParent(&data),
            Some(resolver),
            true,
        );
        BuildGridSizingSubtree(&child, &child_resolver, tree, None, &data, invalidate, false);
        item.ResetPlacementIndices();
    }
    AppendSubgriddedItems(node, unsafe { &mut *items });
    unsafe { build_collections(&mut *items, &mut *layout) };
    tree.SetSizingNodeData(node, items, layout);
}

// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:283-299
pub fn BuildGridSizingTree(
    algorithm: &GridLayoutAlgorithm,
    resolver: &GridLineResolver,
    oof: Option<&mut HeapVector<Member<LayoutBox>>>,
) -> GridSizingTree {
    debug_assert!(algorithm
        .GetConstraintSpace()
        .AlgorithmConstraint::<GridLayoutSubtree>()
        .is_null());
    let mut tree = GridSizingTree::default();
    BuildGridSizingSubtree(
        algorithm,
        resolver,
        &mut tree,
        oof,
        algorithm.ParentItem(),
        algorithm.ParentItem().IsPresent(),
        false,
    );
    tree
}
// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:302-318
pub fn BuildGridSizingTreeIgnoringChildren(
    algorithm: &GridLayoutAlgorithm,
    resolver: &GridLineResolver,
) -> GridSizingTree {
    debug_assert!(algorithm
        .GetConstraintSpace()
        .AlgorithmConstraint::<GridLayoutSubtree>()
        .is_null());
    let mut tree = GridSizingTree::default();
    BuildGridSizingSubtree(
        algorithm,
        resolver,
        &mut tree,
        None,
        algorithm.ParentItem(),
        algorithm.ParentItem().IsPresent(),
        true,
    );
    tree
}
// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:322-359
pub fn ForEachSubgrid(
    subtree: &GridSizingSubtree,
    algorithm: &GridLayoutAlgorithm,
    callback: &mut dyn FnMut(&GridLayoutAlgorithm, &GridSizingSubtree, &SubgriddedItemData),
    compute_minmax: bool,
) {
    let mut child = subtree.FirstChild();
    if !child.IsPresent() {
        return;
    }
    let layout = subtree.LayoutData();
    let items = unsafe { &*subtree.GetGridItems() };
    let mut it = items.begin_const();
    let end = items.end_const();
    while it.NotEqual(&end) {
        let item = unsafe { &*it.Get() };
        it.Advance();
        if !item.IsSubgrid() {
            continue;
        }
        let data = SubgriddedItemData::new(
            item,
            layout,
            algorithm.GetConstraintSpace().GetWritingMode(),
        );
        let space = algorithm.CreateSubgridConstraintSpace(&data);
        let none = NoGridSizingSubtree();
        let geometry = CalculateInitialFragmentGeometryForSubgrid(
            item,
            &space,
            if compute_minmax { &child } else { &none },
        );
        let params = LayoutAlgorithmParams::new(item.node.clone(), &geometry, &space);
        let sub_algorithm = GridLayoutAlgorithm::new(&params);
        debug_assert!(child.IsPresent());
        callback(&sub_algorithm, &child, &data);
        child = child.NextSibling();
    }
}
// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:364-380
pub fn InitializeTrackSizesForEachSubgrid(
    subtree: &GridSizingSubtree,
    algorithm: &GridLayoutAlgorithm,
    direction: Option<GridTrackSizingDirection>,
) {
    ForEachSubgrid(
        subtree,
        algorithm,
        &mut |algo, child, data| {
            algo.InitializeTrackSizes(
                child,
                data,
                data.RelativeDirectionFilterInSubgrid(direction),
            );
        },
        false,
    );
}
// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:385-402
pub fn CompleteTrackSizingAlgorithmForEachSubgrid(
    subtree: &GridSizingSubtree,
    algorithm: &GridLayoutAlgorithm,
    direction: GridTrackSizingDirection,
    constraint: SizingConstraint,
    additional: *mut bool,
) {
    ForEachSubgrid(
        subtree,
        algorithm,
        &mut |algo, child, data| {
            algo.CompleteTrackSizingAlgorithm(
                child,
                data,
                data.RelativeDirectionInSubgrid(direction),
                constraint,
                additional,
            );
        },
        true,
    );
}
// cpp: layoutng_grid/grid_sizing_tree_builder_impl.h:407-425
pub fn ComputeBaselineAlignmentForEachSubgrid(
    subtree: &GridSizingSubtree,
    algorithm: &GridLayoutAlgorithm,
    tree: *const GridLayoutTree,
    direction: Option<GridTrackSizingDirection>,
    constraint: SizingConstraint,
    after: bool,
) {
    ForEachSubgrid(
        subtree,
        algorithm,
        &mut |algo, child, data| {
            algo.ComputeBaselineAlignment(
                tree,
                child,
                data,
                data.RelativeDirectionFilterInSubgrid(direction),
                constraint,
                after,
            );
        },
        true,
    );
}
