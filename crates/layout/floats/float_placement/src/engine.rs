use crate::placement::{ComputeMarginBoxInlineSizeForUnpositionedFloat, PositionFloat};
use crate::{FloatShapeUpdate, IFloatPlacementEngine, IShapeOutsideEngine, ShapeOutsideEngine};
use foundation::{LayoutUnit, UnsupportedLayout};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_base::internal::{
    exclusions::exclusion_space::ExclusionSpace, positioned_float::PositionedFloat,
    layout_box::LayoutBox, shapes::shape::Shape, unpositioned_float::UnpositionedFloat,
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

    fn shapes(&self) -> &dyn IShapeOutsideEngine {
        self.shapes.as_deref().unwrap_or_else(|| {
            std::panic::panic_any(UnsupportedLayout::new("shape-outside module is not installed"))
        })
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

    fn ShapePerformanceOwner(&self) -> Option<&'static str> {
        self.shapes.as_deref().map(|engine| engine.PerformanceOwner())
    }

    fn UpdateShape(&self, update: FloatShapeUpdate<'_>) {
        self.shapes().Update(update);
    }

    fn CreateShape(
        &self,
        object: &LayoutBox,
        size: LogicalSize,
        basis: LayoutUnit,
    ) -> Box<dyn Shape> {
        self.shapes().Create(object, size, basis)
    }
}
