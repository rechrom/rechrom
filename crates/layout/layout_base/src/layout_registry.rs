#![allow(non_snake_case)]

use crate::internal::layout_algorithm_set::LayoutAlgorithmSet;
use crate::internal::layout_object_factory_set::LayoutObjectFactorySet;

// cpp: layoutng/layout_assembly.h:9-15
#[derive(Clone, Default)]
pub struct LayoutRegistry {
    pub algorithms: LayoutAlgorithmSet,
    pub objects: LayoutObjectFactorySet,
    pub pointer: Option<std::sync::Arc<dyn crate::layout_engine::ILayoutPointerEngine>>,
    pub selection: Option<std::sync::Arc<dyn crate::layout_engine::ILayoutSelectionEngine>>,
    pub scroll: Option<std::sync::Arc<dyn crate::layout_engine::ILayoutScrollEngine>>,
    pub intersection: Option<std::sync::Arc<dyn crate::layout_engine::ILayoutIntersectionEngine>>,
    pub geometry: layout_geometry::LayoutGeometry,
    /// Omit when the consumer only reads resident geometry.
    pub paint: Option<std::sync::Arc<dyn crate::layout_engine::ILayoutPaintEngine>>,
}

// cpp: layoutng/layout_assembly.h:17-17
// FullLayoutRegistry() is `layout::CreateLayoutRegistry` in the front crate;
// the undefined link-time declaration is gone.

impl LayoutRegistry {
    // The concrete table object casts used during sizing must agree with
    // the factory that constructed those objects, even for hand-built registries.
    pub(crate) fn validate_table(&self) {
        match (&self.algorithms.table, &self.objects.table) {
            (None, None) => {}
            (Some(table), Some(objects)) if std::ptr::addr_eq(
                std::sync::Arc::as_ptr(table),
                std::sync::Arc::as_ptr(objects),
            ) => {}
            _ => panic!("table algorithms and objects must share the same engine"),
        }
    }

    /// Restore the document-wide boundary indices after a targeted subtree
    /// replacement. Chromium keeps the same live LayoutObject graph here; the
    /// extracted immutable boundary mirrors that identity in this cache.
    pub fn RebuildBoundaryObjectIndex(
        &self,
        root: &mut crate::internal::layout_object::LayoutObject,
        cache: &mut crate::layout_boundary_support::LayoutBoundaryCache,
    ) {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RebuildBoundaryObjectIndex,
        );
        let _heap = foundation::LayoutHeapScope::new();
        let _pass = crate::internal::layout_pass_scope::LayoutPassScope::new(
            &self.algorithms,
            &self.objects,
        );
        crate::internal::boundary::layout_boundary::EnsureLayoutBoundaryObjectIndex(root, cache);
        trace.set("cached_objects", cache.objects.len() as f64);
    }
}
