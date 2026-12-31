#![allow(non_snake_case)]

use crate::algorithm::FieldsetLayoutAlgorithm;
use crate::object::{
    FieldsetAddChild, FieldsetContentLayoutBox, FieldsetInsertedIntoTree, FieldsetScrollHeight,
    FieldsetScrollWidth, FieldsetUpdateAnonymousChildStyle, LayoutFieldset,
};
use foundation::MakeGarbageCollected;
use layout_base::internal::{
    algorithm_entry::{MeasureAlgorithm, RunAlgorithm},
    layout_algorithm_set::{BlockLayoutParams, BlockMeasureParams, ILayoutAlgorithmEngine},
    layout_block_flow::LayoutBlockFlow,
    layout_box::LayoutBox,
    layout_input::NodeKind,
    layout_object::LayoutObject,
    layout_object_factory_set::{
        IFieldsetLayoutEngine, ILayoutObjectFactory, LayoutObjectCreation,
    },
    min_max_sizes::MinMaxSizesResult,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_base::layout_result::LayoutResult;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use std::sync::Arc;

pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IFieldsetLayoutEngine>) {
    registry.objects.fieldset = Some(engine.clone());
    registry.algorithms.fieldset = Some(engine);
}

#[derive(Default)]
pub struct FieldsetLayoutEngine;

impl ILayoutObjectFactory for FieldsetLayoutEngine {
    // Blink html/forms/html_field_set_element.cc:223.
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        _style: &ComputedStyle,
    ) -> *mut LayoutObject {
        assert_eq!(creation.kind, NodeKind::kFieldset);
        MakeGarbageCollected(LayoutFieldset::new(creation.node)).cast()
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>>
    for FieldsetLayoutEngine
{
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        MeasureAlgorithm::<FieldsetLayoutAlgorithm>(input.params, input.float_input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        RunAlgorithm::<FieldsetLayoutAlgorithm>(params)
    }
}

impl IFieldsetLayoutEngine for FieldsetLayoutEngine {
    fn FieldsetAddChild(
        &self,
        fieldset: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        FieldsetAddChild(fieldset, child, before)
    }
    fn FieldsetInsertedIntoTree(&self, fieldset: &mut LayoutBlockFlow) {
        FieldsetInsertedIntoTree(fieldset)
    }
    fn FieldsetUpdateAnonymousChildStyle(
        &self,
        fieldset: &LayoutBlockFlow,
        child: *const LayoutObject,
        builder: &mut ComputedStyleBuilder,
    ) {
        FieldsetUpdateAnonymousChildStyle(fieldset, child, builder)
    }
    fn FieldsetContentLayoutBox(&self, fieldset: &LayoutBlockFlow) -> *mut LayoutBox {
        FieldsetContentLayoutBox(fieldset)
    }
    fn FieldsetScrollWidth(&self, fieldset: &LayoutBlockFlow) -> foundation::LayoutUnit {
        FieldsetScrollWidth(fieldset)
    }
    fn FieldsetScrollHeight(&self, fieldset: &LayoutBlockFlow) -> foundation::LayoutUnit {
        FieldsetScrollHeight(fieldset)
    }
}
