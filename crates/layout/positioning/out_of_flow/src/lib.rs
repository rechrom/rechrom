//! Position absolute and fixed descendants after a container reaches its
//! final size. The fragment builder and each run's scratch state stay local.
//!
//! ```
//! use out_of_flow::{IOutOfFlowLayoutEngine, OutOfFlowLayoutEngine};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! let engine: Arc<dyn IOutOfFlowLayoutEngine> = Arc::new(OutOfFlowLayoutEngine::default());
//! registry.objects.out_of_flow = Some(engine.clone());
//! assert!(Arc::ptr_eq(registry.objects.out_of_flow.as_ref().unwrap(), &engine));
//! ```
#![allow(non_snake_case, non_upper_case_globals)]

mod absolute;
mod anchor_evaluator;
mod anchor_evaluator_impl;
mod dimensions;
mod inline_geometry;
mod positioning;
mod queries;
mod scroll;

use layout_base::box_fragment_builder::BoxFragmentBuilder;
use layout_base::internal::layout_object_factory_set::ColumnBalancing;
pub use layout_base::internal::layout_object_factory_set::IOutOfFlowLayoutEngine;
use positioning::OutOfFlowLayoutPart;

pub use simplified_oof::{
    SimplifiedOofAlgorithm, SimplifiedOofEngine, SimplifiedOofLayoutParams, SimplifiedOofWork,
};

pub struct OutOfFlowLayoutEngine {
    simplified: Option<Box<SimplifiedOofAlgorithm>>,
}

impl OutOfFlowLayoutEngine {
    /// A host that only positions unfragmented content can omit the child.
    pub fn new(simplified: Option<Box<SimplifiedOofAlgorithm>>) -> Self {
        if let Some(child) = &simplified {
            layout_base::internal::layout_algorithm_set::validate_performance_owner(
                "simplified_oof",
                child.PerformanceOwner(),
                child.RootTraceName(),
            );
        }
        Self { simplified }
    }
}

impl Default for OutOfFlowLayoutEngine {
    fn default() -> Self {
        Self::new(Some(Box::new(SimplifiedOofEngine)))
    }
}

impl IOutOfFlowLayoutEngine for OutOfFlowLayoutEngine {
    fn PerformanceOwner(&self) -> &'static str {
        "out_of_flow"
    }

    fn HandleFragmentation(
        &self,
        builder: &mut BoxFragmentBuilder,
        balancing: Option<&mut ColumnBalancing>,
    ) {
        let _trace = browser_tracing::span("layout", "out_of_flow.HandleFragmentation");
        let Some(trial) = balancing else {
            OutOfFlowLayoutPart::new(builder, self.simplified.as_deref()).HandleFragmentation();
            return;
        };

        // Keep tentative descendants out of the builder until the multicol
        // parent accepts the line. The part borrows both lists for this call.
        let mut info = positioning::ColumnBalancingInfo::default();
        for column in trial.columns.iter() {
            builder.PropagateOOFFragmentainerDescendants(
                column,
                column.offset,
                Default::default(),
                trial.containing_block_adjustment,
                std::ptr::null(),
                std::ptr::null(),
                &mut info.out_of_flow_fragmentainer_descendants,
            );
        }
        let mut part = OutOfFlowLayoutPart::new(builder, self.simplified.as_deref());
        part.SetColumnBalancingInfo(&mut info, &mut trial.columns);
        part.HandleFragmentation();
        trial.additional_columns = info.num_new_columns;
        trial.has_violating_break = info.has_violating_break;
        trial.minimal_space_shortage = (info.minimal_space_shortage
            > foundation::LayoutUnit::default())
        .then_some(info.minimal_space_shortage);
    }

    // Blink core/layout/box_fragment_builder.cc:660-671
    // and core/layout/out_of_flow_layout_part.cc:542-679.
    fn Run(&self, builder: &mut BoxFragmentBuilder) {
        let _trace = browser_tracing::span("layout", "out_of_flow.Run");
        OutOfFlowLayoutPart::new(builder, self.simplified.as_deref()).Run();
    }
}
