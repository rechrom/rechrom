#![allow(non_snake_case)]

use layout_base::box_fragment_builder::BoxFragmentBuilder;
use layout_base::layout_registry::LayoutRegistry;

use crate::out_of_flow_layout_part::OutOfFlowLayoutPart;

// cpp: layoutng_out_of_flow/assembly.cc:9-11
pub struct OutOfFlowLayoutEngine;

impl layout_base::internal::layout_algorithm_set::IOutOfFlowLayoutEngine for OutOfFlowLayoutEngine {
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_out_of_flow"
    }

    fn Run(&self, builder: &mut BoxFragmentBuilder) {
        let _trace = browser_tracing::span("layout", "layout_algo_out_of_flow.Layout");
        OutOfFlowLayoutPart::new(builder).Run();
    }
}

// cpp: layoutng_out_of_flow/assembly.h:3-5
// cpp: layoutng_out_of_flow/assembly.cc:15-17
pub fn Register(registry: &mut LayoutRegistry) {
    registry.algorithms.out_of_flow = Some(std::sync::Arc::new(OutOfFlowLayoutEngine));
}
