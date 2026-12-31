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
    // Concrete object casts during layout must agree with the factory that
    // created the box, including in registries assembled by hand.
    pub(crate) fn validate_object_engines(&self) {
        fn paired<A: ?Sized, O: ?Sized>(algorithm: Option<&A>, objects: Option<&O>) -> bool {
            match (algorithm, objects) {
                (None, None) => true,
                (Some(a), Some(o)) => std::ptr::addr_eq(a, o),
                _ => false,
            }
        }

        assert!(
            paired(self.algorithms.inline.as_deref(), self.objects.inline.as_deref()),
            "inline formatting and object construction must share the same engine"
        );
        assert!(
            paired(self.algorithms.multicol.as_deref(), self.objects.multicol.as_deref()),
            "multicol layout and spanner invalidation must share the same engine"
        );
        assert!(
            paired(self.algorithms.fieldset.as_deref(), self.objects.fieldset.as_deref()),
            "fieldset algorithms and objects must share the same engine"
        );
        assert!(
            paired(self.algorithms.flex.as_deref(), self.objects.flex.as_deref()),
            "flex algorithms and objects must share the same engine"
        );
        assert!(
            paired(self.algorithms.grid.as_deref(), self.objects.grid.as_deref()),
            "grid algorithms and objects must share the same engine"
        );
        assert!(
            paired(self.algorithms.grid_lanes.as_deref(), self.objects.grid_lanes.as_deref()),
            "grid-lanes algorithms and objects must share the same engine"
        );
        assert!(
            paired(self.algorithms.mathml.as_deref(), self.objects.mathml.as_deref()),
            "mathml algorithms and objects must share the same engine"
        );
        assert!(
            paired(self.algorithms.replaced.as_deref(), self.objects.replaced.as_deref()),
            "replaced algorithms and objects must share the same engine"
        );
        assert!(
            paired(self.algorithms.table.as_deref(), self.objects.table.as_deref()),
            "table algorithms and objects must share the same engine"
        );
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
