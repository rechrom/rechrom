//! Position absolute and fixed descendants after a container reaches its
//! final size. The fragment builder and each run's scratch state stay local.
//!
//! ```
//! use out_of_flow::{IOutOfFlowLayoutEngine, OutOfFlowLayoutEngine};
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! let engine: Arc<dyn IOutOfFlowLayoutEngine> = Arc::new(OutOfFlowLayoutEngine);
//! registry.objects.out_of_flow = Some(engine.clone());
//! assert!(Arc::ptr_eq(registry.objects.out_of_flow.as_ref().unwrap(), &engine));
//! ```
#![allow(non_snake_case, non_upper_case_globals)]

mod absolute;
mod anchor_evaluator;
mod anchor_evaluator_impl;
mod dimensions;
mod fragmentainer;
mod inline_geometry;
mod positioning;
mod queries;
mod scroll;

use layout_base::box_fragment_builder::BoxFragmentBuilder;
pub use layout_base::internal::layout_object_factory_set::IOutOfFlowLayoutEngine;
use positioning::OutOfFlowLayoutPart;

pub struct OutOfFlowLayoutEngine;

impl IOutOfFlowLayoutEngine for OutOfFlowLayoutEngine {
    fn PerformanceOwner(&self) -> &'static str {
        "out_of_flow"
    }

    // Blink core/layout/box_fragment_builder.cc:660-671
    // and core/layout/out_of_flow_layout_part.cc:542-679.
    fn Run(&self, builder: &mut BoxFragmentBuilder) {
        let _trace = browser_tracing::span("layout", "out_of_flow.Run");
        OutOfFlowLayoutPart::new(builder).Run();
    }
}
