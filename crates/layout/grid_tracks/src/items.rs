//! The direct items are a prefix in CSS order. Only sizing and baseline
//! collection also visit descendants projected from subgrids.
pub use crate::alignment::{AlignmentOffset, AxisEdge};
pub use crate::item::{GridItemData, GridItemDataVirtualItemContributions, GridItemIndices};
use foundation::{HeapVector, MakeGarbageCollected, Member, StableSort, Visitor};

// Blink core/layout/grid/grid_item.h:419-571
#[derive(Default)]
pub struct GridItems {
    first_subgridded_item_index_: u32,
    has_stacking_axis_alignment_: bool,
    item_data_: HeapVector<Member<GridItemData>>,
}

impl GridItems {
    // The traced vector contains only non-null heap allocations. Each append
    // allocates a fresh item or consumes an entire projection. No item is
    // reachable through two slots, including during mutable iteration.
    fn Item(member: &Member<GridItemData>) -> &GridItemData {
        unsafe { &*member.Get() }
    }

    fn ItemMut(member: &mut Member<GridItemData>) -> &mut GridItemData {
        unsafe { &mut *member.Get() }
    }

    pub fn DirectItems(&self) -> impl ExactSizeIterator<Item = &GridItemData> {
        self.item_data_[..self.first_subgridded_item_index_ as usize]
            .iter()
            .map(Self::Item)
    }

    pub fn DirectItemsMut(&mut self) -> impl ExactSizeIterator<Item = &mut GridItemData> {
        self.item_data_[..self.first_subgridded_item_index_ as usize]
            .iter_mut()
            .map(Self::ItemMut)
    }

    pub fn IncludeSubgriddedItems(&self) -> impl ExactSizeIterator<Item = &GridItemData> {
        self.item_data_.iter().map(Self::Item)
    }

    pub fn IncludeSubgriddedItemsMut(
        &mut self,
    ) -> impl ExactSizeIterator<Item = &mut GridItemData> {
        self.item_data_.iter_mut().map(Self::ItemMut)
    }

    pub fn IsEmpty(&self) -> bool {
        self.item_data_.is_empty()
    }

    pub fn Size(&self) -> u32 {
        self.item_data_.len() as u32
    }

    // Blink core/layout/grid/grid_item.h:523-533
    pub fn AppendItem(&mut self, item: GridItemData) {
        debug_assert!(!item.is_subgridded_to_parent_grid);
        debug_assert_eq!(self.first_subgridded_item_index_, self.Size());
        self.item_data_
            .push(Member::from_ptr(MakeGarbageCollected(item)));
        self.first_subgridded_item_index_ += 1;
    }

    // Blink core/layout/grid/grid_item.cc:471-476
    pub fn AppendSubgriddedItems(&mut self, children: Self) {
        debug_assert!(children
            .IncludeSubgriddedItems()
            .all(|item| item.is_subgridded_to_parent_grid));
        self.item_data_.extend_from_slice(&children.item_data_);
    }

    // Blink core/layout/grid/grid_item.cc:478-480
    pub fn SortByOrderProperty(&mut self) {
        debug_assert_eq!(self.first_subgridded_item_index_, self.Size());
        self.item_data_[..self.first_subgridded_item_index_ as usize]
            .stable_sort_by_key(|member| Self::Item(member).node.Style().Order());
    }

    pub fn At(&mut self, index: u32) -> &mut GridItemData {
        Self::ItemMut(&mut self.item_data_[index as usize])
    }

    pub fn AtConst(&self, index: u32) -> &GridItemData {
        Self::Item(&self.item_data_[index as usize])
    }

    pub fn GetMember(&self, index: u32) -> Member<GridItemData> {
        self.item_data_[index as usize]
    }

    // cpp: layoutng/internal/grid_item.h:554-561
    pub fn ReserveInitialCapacity(&mut self, capacity: u32) {
        let additional = (capacity as usize).saturating_sub(self.item_data_.len());
        self.item_data_.reserve(additional);
    }
    pub fn SetHasStackingAxisAlignment(&mut self) {
        self.has_stacking_axis_alignment_ = true;
    }
    pub fn HasStackingAxisAlignment(&self) -> bool {
        self.has_stacking_axis_alignment_
    }
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.item_data_);
    }
}

impl foundation::Traceable for GridItems {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        Self::Trace(self, visitor);
    }
}
