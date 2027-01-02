use crate::subtree::{GridSubtree, GridSubtreeTree};
use crate::geometry::{GridLayoutData, GridLayoutTree, GridTreeNode as LayoutTreeNode};
use foundation::{
    HeapHashMap, HeapVector, IsParallelWritingMode, MakeGarbageCollected, Member, Traceable,
    Visitor, WritingMode,
};
use crate::items::{GridItemData, GridItems};
use crate::tracks::{GridLayoutTrackCollection, GridSizingTrackCollection, GridTrackBaselines};
use grid_tracks::lanes::GridLanesSubgrid;
use layout_style::style::grid_area::GridSpan;
use layout_base::internal::{
    block_node::BlockNode,
    layout_box::LayoutBox,
};
use layout_style::style::grid_enums::GridTrackSizingDirection::{self, *};
use std::ops::Deref;

// Blink core/layout/grid/grid_sizing_tree.h:23-81. During a layout pass
// the sizing tree owns ordinary Grid items. A Grid Lanes constraint already
// retains the item and the finalized parent axis, including its baselines.
#[derive(Clone, Copy, Default)]
pub enum SubgriddedItemData {
    #[default]
    Absent,
    Grid {
        item: *const GridItemData,
        layout: *const GridLayoutData,
        mode: WritingMode,
    },
    Lanes(*const GridLanesSubgrid),
}

impl SubgriddedItemData {
    pub fn new(item: &GridItemData, layout: *const GridLayoutData, mode: WritingMode) -> Self {
        Self::Grid { item, layout, mode }
    }

    pub fn IsPresent(&self) -> bool {
        !matches!(self, Self::Absent)
    }

    pub fn IsSubgrid(&self) -> bool {
        self.IsPresent() && self.deref().IsSubgrid()
    }

    // Resolve the requested axis once for both writing modes.
    fn Tracks(
        &self,
        direction: GridTrackSizingDirection,
        mode: Option<WritingMode>,
    ) -> &GridLayoutTrackCollection {
        let columns = |parent_mode| {
            let parallel = mode.is_none_or(|mode| IsParallelWritingMode(mode, parent_mode));
            parallel == (direction == kForColumns)
        };
        match *self {
            Self::Grid { layout, mode, .. } => {
                let parent = unsafe { &*layout };
                parent.Tracks(if columns(mode) { kForColumns } else { kForRows })
            }
            Self::Lanes(parent) => {
                let parent = unsafe { &*parent };
                debug_assert_eq!(
                    columns(parent.Style().GetWritingMode()),
                    parent.tracks.Direction() == kForColumns
                );
                &parent.tracks
            }
            Self::Absent => unreachable!("a parent is required for inherited tracks"),
        }
    }

    pub fn Columns(&self, mode: Option<WritingMode>) -> &GridLayoutTrackCollection {
        self.Tracks(kForColumns, mode)
    }

    pub fn Rows(&self, mode: Option<WritingMode>) -> &GridLayoutTrackCollection {
        self.Tracks(kForRows, mode)
    }

    pub fn ParentBaselines(
        &self,
        direction: GridTrackSizingDirection,
    ) -> Option<&GridTrackBaselines> {
        match *self {
            Self::Absent => None,
            Self::Grid { layout, .. } => unsafe { &*layout }.GetBaselines(direction),
            Self::Lanes(parent) => {
                let tracks = unsafe { &(*parent).tracks };
                if direction == tracks.Direction() {
                    tracks.Baselines()
                } else {
                    None
                }
            }
        }
    }

    pub fn LanesParent(&self) -> Option<&GridLanesSubgrid> {
        match *self {
            Self::Lanes(parent) => Some(unsafe { &*parent }),
            _ => None,
        }
    }

    // Blink grid_lanes_layout_algorithm.cc:1284-1317,2836-2881.
    pub fn InitialBaselineSpan(&self) -> Option<GridSpan> {
        let tracks = &self.LanesParent()?.tracks;
        self.is_auto_placed
            .then(|| tracks.InitialSubgridSpan(self.Span(tracks.Direction()).SpanSize()))
    }
}

impl Deref for SubgriddedItemData {
    type Target = GridItemData;
    fn deref(&self) -> &Self::Target {
        match *self {
            Self::Grid { item, .. } => unsafe { &*item },
            Self::Lanes(parent) => unsafe { &(*parent).item },
            Self::Absent => unreachable!("missing subgridded item"),
        }
    }
}

// cpp: layoutng_grid/grid_sizing_tree.h:90-110
pub struct GridTreeNode {
    pub grid_items: Member<GridItems>,
    pub layout_data: Member<GridLayoutData>,
    pub subtree_size: u32,
    pub writing_mode: WritingMode,
}
impl Default for GridTreeNode {
    fn default() -> Self {
        Self {
            grid_items: Member::default(),
            layout_data: Member::default(),
            subtree_size: 1,
            writing_mode: WritingMode::kHorizontalTb,
        }
    }
}
impl Traceable for GridTreeNode {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        visitor.Trace(&self.grid_items);
        visitor.Trace(&self.layout_data);
    }
}
// cpp: layoutng_grid/grid_sizing_tree.h:191-194
#[derive(Clone, Copy)]
struct SubgriddedItemIndices {
    item_index_in_parent: u32,
    parent_grid_index: u32,
}
impl Traceable for SubgriddedItemIndices {
    fn Trace(&self, _visitor: &mut Visitor<'_>) {}
}

// cpp: layoutng_grid/grid_sizing_tree.h:86-233
#[derive(Default)]
pub struct GridSizingTree {
    subgrid_index_lookup_map_: HeapHashMap<Member<LayoutBox>, u32>,
    subgridded_item_data_lookup_map_: HeapHashMap<Member<LayoutBox>, SubgriddedItemIndices>,
    tree_data_: HeapVector<GridTreeNode>,
    tree_has_baselines_: bool,
    has_subgrid_with_indefinite_standalone_axis_: bool,
    has_block_size_dependent_grid_item_: bool,
    has_deferred_subgrid_baseline_: bool,
}
impl GridSizingTree {
    // cpp: layoutng_grid/grid_sizing_tree.cc:10-18
    pub fn AddToPreorderTraversal(&mut self, node: &BlockNode) {
        debug_assert!(node.IsGrid());
        let key = Member::from_ptr(node.GetLayoutBox());
        debug_assert!(!self.subgrid_index_lookup_map_.contains_key(&key));
        self.subgrid_index_lookup_map_
            .insert(key, self.tree_data_.len() as u32);
        self.tree_data_.push(GridTreeNode::default());
    }
    // cpp: layoutng_grid/grid_sizing_tree.cc:20-73
    pub fn SetSizingNodeData(
        &mut self,
        node: &BlockNode,
        items: *mut GridItems,
        layout: *mut GridLayoutData,
    ) {
        debug_assert!(node.IsGrid());
        let data = unsafe { &*layout };
        let items_ref = unsafe { &*items };
        let standalone_columns = !data.HasSubgriddedAxis(kForColumns);
        let standalone_rows = !data.HasSubgriddedAxis(kForRows);
        let node_index = self.LookupSubgridIndex(node);
        let mut child_index = node_index + 1;
        for (index, item) in items_ref.DirectItems().enumerate() {
            if item.IsSubgrid() {
                debug_assert_eq!(child_index, self.LookupSubgridIndex(&item.node));
                let size = self.SubtreeSize(child_index);
                self.AtMut(node_index).subtree_size += size;
                child_index += size;
            }
            if (standalone_columns || item.HasSubgriddedAxis(kForColumns))
                && (standalone_rows || item.HasSubgriddedAxis(kForRows))
            {
                continue;
            }
            let key = Member::from_ptr(item.node.GetLayoutBox());
            let indices = SubgriddedItemIndices {
                item_index_in_parent: index as u32,
                parent_grid_index: node_index,
            };
            debug_assert!(!self.subgridded_item_data_lookup_map_.contains_key(&key));
            self.subgridded_item_data_lookup_map_.insert(key, indices);
        }
        let tree_node = self.AtMut(node_index);
        tree_node.grid_items = Member::from_ptr(items);
        tree_node.layout_data = Member::from_ptr(layout);
        tree_node.writing_mode = node.Style().GetWritingMode();
        if data.HasBaselines(kForColumns) || data.HasBaselines(kForRows) {
            self.tree_has_baselines_ = true;
        }
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:127-145
    pub fn GetGridItems(&self, index: u32) -> *mut GridItems {
        self.At(index).grid_items.Get()
    }
    pub fn LayoutData(&self, index: u32) -> *mut GridLayoutData {
        self.At(index).layout_data.Get()
    }
    // Includes baseline alignment in descendant subgrids, not just the root.
    pub fn HasBaselines(&self) -> bool {
        self.tree_has_baselines_
    }
    // cpp: layoutng_grid/grid_sizing_tree.cc:75-77
    pub fn FinalizeTree(&self) -> *const GridLayoutTree {
        self.FinalizeSubtreeAt(0)
    }
    // cpp: layoutng_grid/grid_sizing_tree.cc:79-124
    pub fn FinalizeSubtreeAt(&self, root: u32) -> *const GridLayoutTree {
        debug_assert!((root as usize) < self.tree_data_.len());
        let size = self.SubtreeSize(root);
        let mut data = HeapVector::default();
        data.reserve(size as usize);
        for i in 0..size {
            let tree_node = &self.tree_data_[(root + i) as usize];
            let layout = tree_node.layout_data.Get();
            let layout_ref = unsafe { &*layout };
            let needs_copy = self.tree_has_baselines_
                && (layout_ref.HasBaselines(kForColumns) || layout_ref.HasBaselines(kForRows));
            let mut finalized = layout;
            if needs_copy {
                finalized = MakeGarbageCollected(layout_ref.clone());
            }
            data.push(Member::from_ptr(MakeGarbageCollected(LayoutTreeNode::new(
                finalized,
                tree_node.subtree_size,
            ))));
        }
        for i in (1..=size).rev() {
            let subtree = data[(i - 1) as usize].Get();
            if unsafe { &*subtree }.has_unresolved_geometry
                && unsafe { &*subtree }.subtree_size == 1
            {
                continue;
            }
            let next_index = i + unsafe { &*subtree }.subtree_size - 1;
            let mut j = i;
            while j < next_index && !unsafe { &*subtree }.has_unresolved_geometry {
                debug_assert!(j < size);
                let child = unsafe { &*data[j as usize].Get() };
                unsafe { &mut *subtree }.has_unresolved_geometry = child.has_unresolved_geometry;
                j += child.subtree_size;
            }
        }
        MakeGarbageCollected(GridLayoutTree::new(data))
    }
    // cpp: layoutng_grid/grid_sizing_tree.cc:126-140
    pub fn LookupSubgriddedItemData(&self, item: &GridItemData) -> SubgriddedItemData {
        let key = Member::from_ptr(item.node.GetLayoutBox());
        debug_assert!(self.subgridded_item_data_lookup_map_.contains_key(&key));
        let indices = self.subgridded_item_data_lookup_map_.get(&key).unwrap();
        let node = self.At(indices.parent_grid_index);
        SubgriddedItemData::new(
            unsafe { &*node.grid_items.Get() }.AtConst(indices.item_index_in_parent),
            node.layout_data.Get(),
            node.writing_mode,
        )
    }
    // cpp: layoutng_grid/grid_sizing_tree.cc:142-150
    pub fn LookupSubgridIndex(&self, node: &BlockNode) -> u32 {
        let key = Member::from_ptr(node.GetLayoutBox());
        debug_assert!(self.subgrid_index_lookup_map_.contains_key(&key));
        *self.subgrid_index_lookup_map_.get(&key).unwrap()
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:161-188
    pub fn Size(&self) -> u32 {
        self.tree_data_.len() as u32
    }
    pub fn SubtreeSize(&self, index: u32) -> u32 {
        self.At(index).subtree_size
    }
    pub fn HasSubgridWithIndefiniteStandaloneAxis(&self) -> bool {
        self.has_subgrid_with_indefinite_standalone_axis_
    }
    pub fn SetSubgridHasIndefiniteStandaloneAxis(&mut self) {
        self.has_subgrid_with_indefinite_standalone_axis_ = true;
    }
    pub fn HasBlockSizeDependentGridItem(&self) -> bool {
        self.has_block_size_dependent_grid_item_
    }
    pub fn SetHasBlockSizeDependentGridItem(&mut self) {
        self.has_block_size_dependent_grid_item_ = true;
    }
    pub fn HasDeferredSubgridBaseline(&self) -> bool {
        self.has_deferred_subgrid_baseline_
    }
    pub fn SetHasDeferredSubgridBaseline(&mut self) {
        self.has_deferred_subgrid_baseline_ = true;
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:196-204
    fn At(&self, index: u32) -> &GridTreeNode {
        debug_assert!((index as usize) < self.tree_data_.len());
        &self.tree_data_[index as usize]
    }
    fn AtMut(&mut self, index: u32) -> &mut GridTreeNode {
        debug_assert!((index as usize) < self.tree_data_.len());
        &mut self.tree_data_[index as usize]
    }
}
impl GridSubtreeTree for GridSizingTree {
    fn SubtreeSize(&self, index: u32) -> u32 {
        GridSizingTree::SubtreeSize(self, index)
    }
}

// cpp: layoutng_grid/grid_sizing_tree.h:237-327
pub struct GridSizingSubtree {
    pub base: GridSubtree<GridSizingTree>,
    sizing_tree_: *mut GridSizingTree,
}
impl Default for GridSizingSubtree {
    fn default() -> Self {
        Self {
            base: GridSubtree::default(),
            sizing_tree_: std::ptr::null_mut(),
        }
    }
}
impl GridSizingSubtree {
    // cpp: layoutng_grid/grid_sizing_tree.h:243-247
    pub fn new(tree: *mut GridSizingTree, root: u32) -> Self {
        let mut result = Self {
            base: GridSubtree::default(),
            sizing_tree_: tree,
        };
        result.base.SetSubtreeRoot(unsafe { &*tree }, root);
        result
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:318-320
    fn from_subtree(tree: *mut GridSizingTree, base: GridSubtree<GridSizingTree>) -> Self {
        Self {
            base,
            sizing_tree_: tree,
        }
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:322-325
    fn SizingTree(&self) -> &GridSizingTree {
        debug_assert!(!self.sizing_tree_.is_null());
        unsafe { &*self.sizing_tree_ }
    }
    pub fn IsPresent(&self) -> bool {
        self.base.IsPresent()
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:249-257
    pub fn FirstChild(&self) -> Self {
        Self::from_subtree(self.sizing_tree_, self.base.FirstChild(self.SizingTree()))
    }
    pub fn NextSibling(&self) -> Self {
        Self::from_subtree(self.sizing_tree_, self.base.NextSibling(self.SizingTree()))
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:259-275
    pub fn LookupSubgriddedItemData(&self, item: &GridItemData) -> SubgriddedItemData {
        self.SizingTree().LookupSubgriddedItemData(item)
    }
    pub fn LookupSubgridIndex(&self, item: &GridItemData) -> u32 {
        debug_assert!(item.IsSubgrid());
        self.SizingTree().LookupSubgridIndex(&item.node)
    }
    pub fn LookupSubgridSubtreeIndex(&self, item: &GridItemData) -> u32 {
        self.LookupSubgridIndex(item) - self.base.SubtreeRoot()
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:277-285
    pub fn SubgridSizingSubtree(&self, item: &GridItemData) -> Self {
        debug_assert!(item.IsSubgrid());
        Self::new(
            self.sizing_tree_,
            self.SizingTree().LookupSubgridIndex(&item.node),
        )
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:289-292
    pub fn HasValidRootFor(&self, node: &BlockNode) -> bool {
        !self.sizing_tree_.is_null()
            && self.SizingTree().LookupSubgridIndex(node) == self.base.SubtreeRoot()
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:294-310
    pub fn GetGridItems(&self) -> *mut GridItems {
        self.SizingTree().GetGridItems(self.base.SubtreeRoot())
    }
    pub fn LayoutData(&self) -> *mut GridLayoutData {
        self.SizingTree().LayoutData(self.base.SubtreeRoot())
    }
    pub fn SizingCollection(
        &self,
        direction: GridTrackSizingDirection,
    ) -> *mut GridSizingTrackCollection {
        unsafe { &*self.LayoutData() }.SizingCollection(direction)
    }
    // cpp: layoutng_grid/grid_sizing_tree.h:312-326
    pub fn FinalizeTree(&self) -> *const GridLayoutTree {
        self.SizingTree().FinalizeSubtreeAt(self.base.SubtreeRoot())
    }
    pub fn SetSubgridHasIndefiniteStandaloneAxis(&self) {
        unsafe { &mut *self.sizing_tree_ }.SetSubgridHasIndefiniteStandaloneAxis();
    }
    pub fn SetHasBlockSizeDependentGridItem(&self) {
        unsafe { &mut *self.sizing_tree_ }.SetHasBlockSizeDependentGridItem();
    }
    pub fn SetHasDeferredSubgridBaseline(&self) {
        unsafe { &mut *self.sizing_tree_ }.SetHasDeferredSubgridBaseline();
    }
}
// The source constexpr empty subtree is returned by value because the shared
// generic Default constructor is not const; it owns no storage or references.
// cpp: layoutng_grid/grid_sizing_tree.h:332-332
pub fn NoGridSizingSubtree() -> GridSizingSubtree {
    GridSizingSubtree::default()
}
