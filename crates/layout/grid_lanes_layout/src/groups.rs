//! Blink core/layout/grid_lanes/grid_lanes_item_group.h:22-125.
//! A sizing pass owns its candidate spans and the original items grouped
//! for measurement. Every candidate for a group reads the same contribution.
use foundation::{HashInts, HeapHashMap, HeapVector, MakeGarbageCollected, Member};
use grid_tracks::items::{GridItemData, GridItemDataVirtualItemContributions, GridItems};
use layout_base::internal::baseline_utils::BaselineGroup;
use layout_style::style::grid_area::GridSpan;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct GroupKey {
    pub span: GridSpan,
    pub baseline: Option<BaselineGroup>,
}

// grid_lanes_item_group.h:35-54. Rust's map owns empty and deleted slots.
impl Hash for GroupKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let span = self.span.GetHash();
        state.write_u32(
            self.baseline
                .map_or(span, |group| HashInts(span, group as u32)),
        );
    }
}

type GroupItems = HeapVector<Member<GridItemData>>;
pub(super) type GroupMembers = HeapHashMap<GroupKey, GroupItems>;

pub(super) struct ItemGroup {
    pub items: GroupItems,
    pub key: GroupKey,
    pub contribution_sizes: Member<GridItemDataVirtualItemContributions>,
}

impl ItemGroup {
    pub fn new(items: GroupItems, key: GroupKey) -> Self {
        Self {
            items,
            key,
            contribution_sizes: Member::from_ptr(MakeGarbageCollected(
                GridItemDataVirtualItemContributions::default(),
            )),
        }
    }
}

#[derive(Default)]
pub(super) struct VirtualItems {
    pub items: GridItems,
    pub groups: Vec<ItemGroup>,
}
