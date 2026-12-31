#![allow(non_snake_case)]

use layout_base::layout_registry::LayoutRegistry;

use crate::float_layout_algorithm::{
    ComputeMarginBoxInlineSizeForUnpositionedFloat, PositionFloat,
};
use crate::shape_outside_algorithm::{CreateShapeOutside, UpdateShapeOutsideInfo};

use foundation::LayoutUnit;
use layout_base::internal::{
    exclusions::exclusion_space::ExclusionSpace,
    layout_algorithm_set::{FloatShapeUpdate, IFloatLayoutEngine},
    layout_box::LayoutBox,
    positioned_float::PositionedFloat,
    shapes::shape::Shape,
    unpositioned_float::UnpositionedFloat,
};
use layout_geometry::geometry::logical_size::LogicalSize;

pub struct FloatLayoutEngine;

impl IFloatLayoutEngine for FloatLayoutEngine {
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_float"
    }

    fn MarginBoxInlineSize(&self, float: *mut UnpositionedFloat) -> LayoutUnit {
        ComputeMarginBoxInlineSizeForUnpositionedFloat(float)
    }

    fn Position(
        &self,
        float: *mut UnpositionedFloat,
        space: *mut ExclusionSpace,
    ) -> PositionedFloat {
        PositionFloat(float, space)
    }

    fn CreateShape(
        &self,
        layout_box: &LayoutBox,
        size: LogicalSize,
        basis: LayoutUnit,
    ) -> Option<Box<dyn Shape>> {
        CreateShapeOutside(layout_box, size, basis)
    }

    fn UpdateShapeOutside(&self, update: FloatShapeUpdate<'_>) {
        UpdateShapeOutsideInfo(update.node, update.result, update.space);
    }
}

// cpp: layoutng_float/assembly.h:3-5
// cpp: layoutng_float/assembly.cc:9-16
pub fn Register(registry: &mut LayoutRegistry) {
    registry.algorithms.float = Some(std::sync::Arc::new(FloatLayoutEngine));
}
