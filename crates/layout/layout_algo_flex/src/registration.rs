#![allow(non_snake_case)]

use foundation::MakeGarbageCollected;
use layout_base::internal::algorithm_entry::LayoutAlgorithmEntryFor;
use layout_base::internal::layout_block::LayoutBlock;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::LayoutObjectCreation;
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;
use std::sync::Arc;

use crate::flex_layout_algorithm::FlexLayoutAlgorithm;
use crate::layout_flexible_box::{DispatchFlexStitchedRowGapIndex, LayoutFlexibleBox};

// cpp: layoutng_flex/assembly.cc:10-13
struct FlexObjectEngine;
impl layout_base::internal::layout_object_factory_set::ILayoutObjectFactory for FlexObjectEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        _style: &ComputedStyle,
    ) -> *mut LayoutObject {
        MakeGarbageCollected(LayoutFlexibleBox::new(creation.node)).cast()
    }
}
impl layout_base::internal::layout_object_factory_set::IAnonymousLayoutBlockFactory
    for FlexObjectEngine
{
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        MakeGarbageCollected(LayoutFlexibleBox::new(None)).cast()
    }
}
impl layout_base::internal::layout_object_factory_set::IFlexLayoutObjectEngine
    for FlexObjectEngine
{
    fn StitchedRowGapIndex(
        &self,
        o: *const LayoutObject,
        fragment: &layout_base::physical_box_fragment::PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize {
        DispatchFlexStitchedRowGapIndex(o, fragment, gap, line)
    }
}
// cpp: layoutng_flex/assembly.h:3-3
// cpp: layoutng_flex/assembly.cc:19-23
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.flex = Some(Arc::new(FlexObjectEngine));
    registry.algorithms.flex = Some(LayoutAlgorithmEntryFor::<FlexLayoutAlgorithm>(
        "layout_algo_flex",
    ));
}
