//! Float services used by Block, Inline and the shape cache in the owning tree.
use super::{
    block_node::BlockNode, constraint_space::ConstraintSpace,
    exclusions::exclusion_space::ExclusionSpace, layout_box::LayoutBox,
    positioned_float::PositionedFloat, shapes::shape::Shape, unpositioned_float::UnpositionedFloat,
};
use crate::layout_result::LayoutResult;
use foundation::{LayoutUnit, UnsupportedLayout};
use layout_geometry::geometry::logical_size::LogicalSize;

// Kept: core/layout/floats_utils.cc:173-242. Both operations share the
// float's child layout result. The child runs its own formatting algorithm.
pub trait IFloatPlacementEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn MarginBoxInlineSize(&self, float: &mut UnpositionedFloat<'_>) -> LayoutUnit;
    fn Position(
        &self,
        float: &mut UnpositionedFloat<'_>,
        space: &mut ExclusionSpace,
    ) -> PositionedFloat;
    fn ShapeOutside(&self) -> Option<&dyn IShapeOutsideEngine>;
}

/// A successful child layout, including a cached result with a new
/// percentage basis. The inputs are borrowed for this update only.
pub struct FloatShapeUpdate<'a> {
    pub node: &'a BlockNode,
    pub result: &'a LayoutResult,
    pub space: &'a ConstraintSpace,
}

// Kept: core/layout/block_node.cc:1536-1554 and shapes/shape_outside_info.cc:194-236.
// The box retains reference geometry and owns the lazily constructed contour.
pub trait IShapeOutsideEngine: Send + Sync {
    fn PerformanceOwner(&self) -> &'static str;
    fn Update(&self, update: FloatShapeUpdate<'_>);
    fn Create(
        &self,
        layout_box: &LayoutBox,
        size: LogicalSize,
        basis: LayoutUnit,
    ) -> Box<dyn Shape>;
}

impl LayoutBox {
    fn FloatPlacement(&self) -> &dyn IFloatPlacementEngine {
        self.ObjectEngines().floats.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(UnsupportedLayout::new(
                "float layout module is not installed",
            ))
        })
    }

    pub(crate) fn RequireShapeOutside(&self) -> &dyn IShapeOutsideEngine {
        self.FloatPlacement().ShapeOutside().unwrap_or_else(|| {
            std::panic::panic_any(UnsupportedLayout::new(
                "shape-outside module is not installed",
            ))
        })
    }
}

impl UnpositionedFloat<'_> {
    // core/layout/inline/line_breaker.cc:3690. The box and its construction
    // registry remain live while the parent lays out this child.
    pub fn MarginBoxInlineSize(&mut self) -> LayoutUnit {
        let owner = unsafe { &*self.node.GetLayoutBox() };
        owner.FloatPlacement().MarginBoxInlineSize(self)
    }

    // core/layout/block_layout_algorithm.cc:1819, inline/line_breaker.cc:3825
    // and inline/inline_layout_algorithm.cc:1813.
    pub fn Position(&mut self, space: &mut ExclusionSpace) -> PositionedFloat {
        let owner = unsafe { &*self.node.GetLayoutBox() };
        owner.FloatPlacement().Position(self, space)
    }
}
