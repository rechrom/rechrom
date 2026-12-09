//! Actual text-content metadata emitted by the CPU DisplayItemList binding.
//! The value is the native cc::NodeInfo shape and owns no DOM or Paint object.

use crate::geometry::Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeInfo {
    pub node_id: u64,
    pub visual_rect: Rect,
}
