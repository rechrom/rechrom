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

    /// Refresh scroll-dependent paint properties after Layout retained its result.
    /// The caller must fall back to PublishLayoutResult if geometry or styles changed.
    /// Reusing sticky constraints additionally requires the offset-only Page proof.
    pub fn RefreshScrollPaintProperties(
        &self,
        root: &mut crate::internal::layout_object::LayoutObject,
        fragments: &crate::fragment_tree::LayoutResultHandle,
        reuse_sticky_constraints: bool,
    ) {
        let mut heap = foundation::LayoutHeapScope::new();
        let _pass = crate::internal::layout_pass_scope::LayoutPassScope::new(
            &self.algorithms,
            &self.objects,
        );
        crate::internal::boundary::layout_boundary::RefreshScrollPaintProperties(
            root,
            crate::layout_engine::PaintFragmentCursor::FromHandle(fragments),
            reuse_sticky_constraints,
        );
        // cppgc schedules collection from allocation pressure instead of
        // stopping a scroll update to collect at the Blink API boundary. The
        // document owner services the pending request in bounded foreground
        // collection tasks after latency-sensitive frame work.
        heap.DeferCollection();
    }

    /// Derive an owned snapshot for paint/diagnostics from the result already
    /// stored on the persistent tree. This does not perform layout.
    pub fn PublishLayoutResult(
        &self,
        root: &mut crate::internal::layout_object::LayoutObject,
        space: &crate::internal::layout_input::FrameLayoutState,
        cache: &mut crate::layout_boundary_support::LayoutBoundaryCache,
    ) -> crate::fragment_tree::LayoutResultHandle {
        use crate::internal::{layout_box::LayoutBox, layout_pass_scope::LayoutPassScope};
        let _heap = foundation::LayoutHeapScope::new();
        let _pass = LayoutPassScope::new(&self.algorithms, &self.objects);
        let root_box = foundation::DynamicTo::<LayoutBox>(root as *mut _);
        assert!(!root_box.is_null(), "snapshot root must be a LayoutBox");
        let result = unsafe { &*root_box }.GetLayoutResult(0);
        assert!(
            !result.is_null(),
            "layout must finish before publishing its source result"
        );
        crate::layout_commit::PublishLayoutResult(root, unsafe { &*result }, space, cache)
    }
}
