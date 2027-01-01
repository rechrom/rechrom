//! Optional consumers of one document's resident layout. Keep core geometry,
//! anchoring and paint resource access available in non-interactive layouts.
use super::{
    ILayoutPointerEngine, ILayoutScrollEngine, ILayoutSelectionEngine, LayoutEngine, LayoutOutput,
};
use crate::internal::layout_object_builder::LayoutObjectTree;
use crate::internal::layout_pass_scope::{LayoutPassScope, SVGResourceQueryScope};
use std::sync::Arc;

/// A call-scoped view. The resident tree can also be read before publication.
#[derive(Clone, Copy)]
pub struct LayoutRead<'a>(pub(super) &'a LayoutEngine);

impl<'a> LayoutRead<'a> {
    pub fn Geometry(self) -> Option<LayoutOutput<'a>> {
        self.0.Output()
    }
    /// Install this document's virtual dispatch tables only while visiting
    /// resident objects. A nested query restores the previous document.
    pub fn WithLayoutTables<R>(self, query: impl FnOnce() -> R) -> R {
        let _scope = self.0.NativeScrollPassScope();
        query()
    }
    pub fn LayoutZoomFactor(self) -> f64 {
        self.0.LayoutZoomFactor()
    }
    pub fn Tree(self) -> Option<&'a LayoutObjectTree> {
        self.0.GetLayoutTree()
    }
}

/// A scroll source may retain this exclusive borrow until its last use.
pub struct LayoutWrite<'a>(pub(super) &'a mut LayoutEngine);

impl LayoutWrite<'_> {
    pub fn Read(&self) -> LayoutRead<'_> {
        LayoutRead(self.0)
    }
    pub fn TreeMut(&mut self) -> Option<&mut LayoutObjectTree> {
        self.0.tree_.as_mut()
    }
}

/// FrameTree lends each owner document in child-to-root order. The final
/// owner lives in LocalFrameRoot. No layout borrow outlives its document lease.
pub trait NativeIntersectionFrames {
    fn VisitAncestors(&self, visit: &mut dyn FnMut(LayoutOutput<'_>, u64, bool) -> bool) -> bool;
}

impl dyn NativeIntersectionFrames + '_ {
    /// Enter the parent's dispatch and SVG scopes for exactly one step of
    /// LayoutView::MapToVisualRectInAncestorSpaceInternal (layout_view.cc:501-527).
    pub fn VisitOwners(&self, mut visit: impl FnMut(&LayoutObjectTree, u64, bool) -> bool) -> bool {
        self.VisitAncestors(&mut |output, owner, outermost| {
            let _scope = output.engine.NativeScrollPassScope();
            let Some(tree) = output.engine.GetLayoutTree() else {
                return false;
            };
            let _svg_resources = SVGResourceQueryScope::new(tree);
            !tree.Root().FrameViewNeedsLayout() && visit(tree, owner, outermost)
        })
    }
}

impl std::fmt::Debug for dyn NativeIntersectionFrames + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NativeIntersectionFrames")
    }
}

#[derive(Clone, Copy, Debug)]
pub enum NativeIntersectionRoot<'a> {
    Document,
    Element(u64),
    ImplicitFrame(&'a dyn NativeIntersectionFrames),
}

// Kept: embedders can replace or omit intersection operations on resident layout.
pub trait ILayoutIntersectionEngine: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn ComputeIntersectionGeometryForNode(
        &self,
        pass: LayoutRead<'_>,
        target_id: u64,
        root_node: Option<NativeIntersectionRoot>,
        standardized_browser_zoom: bool,
        frame_occlusion: intersection_observer::OcclusionState,
        params: &intersection_observer::IntersectionObserverParams,
        flags: u32,
        root_geometry: &mut Option<intersection_observer::RootGeometry>,
        cache: &mut intersection_observer::CachedRects,
    ) -> Result<
        intersection_observer::IntersectionGeometry,
        intersection_observer::RequiredIntersectionMechanism,
    >;
}

impl LayoutEngine {
    pub fn PointerEngine(&self) -> Option<(&dyn ILayoutPointerEngine, LayoutRead<'_>)> {
        Some((self.registry_.pointer.as_deref()?, LayoutRead(self)))
    }
    pub fn SelectionEngine(&self) -> Option<(&dyn ILayoutSelectionEngine, LayoutRead<'_>)> {
        Some((self.registry_.selection.as_deref()?, LayoutRead(self)))
    }
    pub fn SelectionEngineMut(
        &mut self,
    ) -> Option<(Arc<dyn ILayoutSelectionEngine>, LayoutWrite<'_>)> {
        let engine = Arc::clone(self.registry_.selection.as_ref()?);
        Some((engine, LayoutWrite(self)))
    }
    pub fn ScrollEngine(&self) -> Option<(&dyn ILayoutScrollEngine, LayoutRead<'_>)> {
        Some((self.registry_.scroll.as_deref()?, LayoutRead(self)))
    }
    pub fn ScrollEngineMut(&mut self) -> Option<(Arc<dyn ILayoutScrollEngine>, LayoutWrite<'_>)> {
        let engine = Arc::clone(self.registry_.scroll.as_ref()?);
        Some((engine, LayoutWrite(self)))
    }
    /// Scope the selected query to this document. SVG filter bounds use the
    /// same live resource tree, including on a cached scroll-only update.
    #[allow(clippy::too_many_arguments)]
    pub fn ComputeIntersectionGeometryForNode(
        &self,
        target_id: u64,
        root_node: Option<NativeIntersectionRoot>,
        standardized_browser_zoom: bool,
        frame_occlusion: intersection_observer::OcclusionState,
        params: &intersection_observer::IntersectionObserverParams,
        flags: u32,
        root_geometry: &mut Option<intersection_observer::RootGeometry>,
        cache: &mut intersection_observer::CachedRects,
    ) -> Result<
        intersection_observer::IntersectionGeometry,
        intersection_observer::RequiredIntersectionMechanism,
    > {
        let engine = self
            .registry_
            .intersection
            .as_deref()
            .ok_or(intersection_observer::RequiredIntersectionMechanism::LayoutGeometry)?;
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let _svg_resources = self.GetLayoutTree().map(SVGResourceQueryScope::new);
        engine.ComputeIntersectionGeometryForNode(
            LayoutRead(self),
            target_id,
            root_node,
            standardized_browser_zoom,
            frame_occlusion,
            params,
            flags,
            root_geometry,
            cache,
        )
    }
}
