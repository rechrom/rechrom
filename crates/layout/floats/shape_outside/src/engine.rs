use crate::geometry::{CreateShapeOutside, UpdateShapeOutsideInfo};
use crate::{FloatShapeUpdate, IShapeOutsideEngine};
use foundation::LayoutUnit;
use layout_base::internal::{layout_box::LayoutBox, shapes::shape::Shape};
use layout_geometry::geometry::logical_size::LogicalSize;

#[derive(Default)]
pub struct ShapeOutsideEngine;

impl IShapeOutsideEngine for ShapeOutsideEngine {
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Update(&self, update: FloatShapeUpdate<'_>) {
        UpdateShapeOutsideInfo(update.node, update.result, update.space);
    }

    fn Create(
        &self,
        layout_box: &LayoutBox,
        size: LogicalSize,
        basis: LayoutUnit,
    ) -> Box<dyn Shape> {
        CreateShapeOutside(layout_box, size, basis)
    }
}
