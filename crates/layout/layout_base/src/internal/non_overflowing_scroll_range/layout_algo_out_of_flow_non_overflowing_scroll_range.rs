use super::super::anchor_map::AnchorElement;
use foundation::{PhysicalOffset, Visitor};
use layout_geometry::geometry::scroll_offset_range::PhysicalScrollRange;

// cpp: layoutng/internal/non_overflowing_scroll_range.h:20-42
// `Member<const Element> anchor_element` is the real DOM element
// (dom_node::Node identity), None when the range has no default anchor.
#[derive(Clone, Default)]
pub struct NonOverflowingScrollRange {
    pub containing_block_range: PhysicalScrollRange,
    pub anchor_element: Option<AnchorElement>,
}

#[allow(non_snake_case)]
impl NonOverflowingScrollRange {
    pub fn Contains(&self, anchor_scroll_offset: &PhysicalOffset) -> bool {
        self.containing_block_range.Contains(anchor_scroll_offset)
    }

    // The element handle carries no layout-heap edge.
    pub fn Trace(&self, _visitor: &mut Visitor) {}
}

impl PartialEq for NonOverflowingScrollRange {
    fn eq(&self, other: &Self) -> bool {
        self.containing_block_range == other.containing_block_range
    }
}

// cpp: layoutng/internal/non_overflowing_scroll_range.h:43-43
// ToString is declared here but has no definition in the supplied source tree.
