use crate::placement::{ComputeMarginBoxInlineSizeForUnpositionedFloat, PositionFloat};
use crate::{IFloatPlacementEngine, IShapeOutsideEngine, ShapeOutsideEngine};
use foundation::LayoutUnit;
use layout_base::internal::{
    exclusions::exclusion_space::ExclusionSpace, positioned_float::PositionedFloat,
    unpositioned_float::UnpositionedFloat,
};
use layout_base::layout_registry::LayoutRegistry;
use std::sync::Arc;

pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IFloatPlacementEngine>) {
    registry.objects.floats = Some(engine);
}

pub struct FloatPlacementEngine {
    shapes: Option<Box<dyn IShapeOutsideEngine>>,
}

impl FloatPlacementEngine {
    /// A missing child supports ordinary rectangular floats. A float that
    /// requests a contour requires the shape service.
    pub fn new(shapes: Option<Box<dyn IShapeOutsideEngine>>) -> Self {
        Self { shapes }
    }
}

impl Default for FloatPlacementEngine {
    fn default() -> Self {
        Self::new(Some(Box::new(ShapeOutsideEngine)))
    }
}

impl IFloatPlacementEngine for FloatPlacementEngine {
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn MarginBoxInlineSize(&self, float: &mut UnpositionedFloat<'_>) -> LayoutUnit {
        ComputeMarginBoxInlineSizeForUnpositionedFloat(float)
    }

    fn Position(
        &self,
        float: &mut UnpositionedFloat<'_>,
        space: &mut ExclusionSpace,
    ) -> PositionedFloat {
        PositionFloat(float, space)
    }

    fn ShapeOutside(&self) -> Option<&dyn IShapeOutsideEngine> {
        self.shapes.as_deref()
    }
}
