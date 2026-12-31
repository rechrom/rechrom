#![allow(non_snake_case)]
pub mod column_layout_algorithm;
pub mod multicol_break_token_data;
mod column_spanner_invalidation;
pub mod registration {
    use crate::column_layout_algorithm::ColumnLayoutAlgorithm;
    use layout_base::{
        internal::algorithm_entry::LayoutAlgorithmEntryFor, layout_registry::LayoutRegistry,
    };
    struct ColumnSpannerEngine;
    impl layout_base::internal::layout_object_factory_set::IColumnSpannerEngine
        for ColumnSpannerEngine
    {
        fn InvalidateColumnSpanners(
            &self,
            container: &mut layout_base::internal::layout_box::LayoutBox,
        ) {
            crate::column_spanner_invalidation::MarkColumnSpannerCandidatesForLayoutIfNeeded(
                container,
            )
        }
    }
    pub fn Register(registry: &mut LayoutRegistry) {
        registry.algorithms.multicol = Some(LayoutAlgorithmEntryFor::<ColumnLayoutAlgorithm>(
            "layout_algo_multicol",
        ));
        registry.objects.multicol = Some(std::sync::Arc::new(ColumnSpannerEngine));
    }
}
