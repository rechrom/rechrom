#![allow(non_snake_case)]

use foundation::MakeGarbageCollected;
use layout_base::internal::algorithm_entry::LayoutAlgorithmEntryFor;
use layout_base::internal::layout_block::LayoutBlock;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::LayoutObjectCreation;
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;

use crate::flex_layout_algorithm::FlexLayoutAlgorithm;
use crate::layout_flexible_box::{DispatchFlexStitchedRowGapIndex, LayoutFlexibleBox};

// cpp: layoutng_flex/assembly.cc:10-13
fn CreateFlexObject(creation: &LayoutObjectCreation<'_>, _style: &ComputedStyle) -> *mut LayoutObject {
    MakeGarbageCollected(LayoutFlexibleBox::new(creation.node)).cast()
}

// cpp: layoutng_flex/assembly.cc:14-16
fn CreateAnonymousFlexObject() -> *mut LayoutBlock {
    MakeGarbageCollected(LayoutFlexibleBox::new(None)).cast()
}

// cpp: layoutng_flex/assembly.h:3-3
// cpp: layoutng_flex/assembly.cc:19-23
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.flex = Some(std::sync::Arc::new(CreateFlexObject));
    registry.objects.anonymous_flex = Some(std::sync::Arc::new(CreateAnonymousFlexObject));
    registry.objects.flex_stitched_row_gap_index = Some(DispatchFlexStitchedRowGapIndex);
    registry.algorithms.flex = Some(LayoutAlgorithmEntryFor::<FlexLayoutAlgorithm>("layout_algo_flex"));
}
