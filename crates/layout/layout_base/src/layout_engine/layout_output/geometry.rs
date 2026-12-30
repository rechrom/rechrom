use super::*;

/// The resident geometry and services used by layout results. The owner
/// supplies a stable tree and matching tables for the entire result borrow.
// Kept: an embedder can publish geometry without the built-in lifecycle.
pub trait LayoutGeometry {
    fn GetLayoutTree(&self) -> Option<&LayoutObjectTree>;
    fn LayoutTables(&self) -> (&LayoutAlgorithmSet, &LayoutObjectFactorySet);
    fn LayoutZoomFactor(&self) -> f64;
    fn LogicalTreeOrder(&self, object: &LayoutObject) -> Option<u64>;
    fn WheelScrollableAreaTraversal(
        &self,
        node: u64,
    ) -> crate::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal;
    fn TextControlValueWithHardLineBreaks(&self, node: u64) -> Option<std::rc::Rc<[u16]>>;
    fn BlockZoomBoundsForNode(&self, node: u64) -> Option<(bool, gfx::Rect)>;
    fn PageScaleGeometry(
        &self,
    ) -> Option<crate::engine::scroll::page_scale_geometry::NativePageScaleGeometry>;
}

impl dyn LayoutGeometry + '_ {
    pub(crate) fn NativeScrollPassScope(&self) -> LayoutPassScope {
        let (algorithms, objects) = self.LayoutTables();
        LayoutPassScope::new(algorithms, objects)
    }
}

impl LayoutGeometry for LayoutEngine {
    fn GetLayoutTree(&self) -> Option<&LayoutObjectTree> {
        self.tree_.as_ref()
    }
    fn LayoutTables(&self) -> (&LayoutAlgorithmSet, &LayoutObjectFactorySet) {
        (&self.algorithms_, &self.objects_)
    }
    fn LayoutZoomFactor(&self) -> f64 {
        LayoutEngine::LayoutZoomFactor(self)
    }
    fn LogicalTreeOrder(&self, object: &LayoutObject) -> Option<u64> {
        self.boundary_cache_
            .sources
            .get(&(object as *const LayoutObject))
            .map(|source| source.logical_tree_order)
    }
    fn WheelScrollableAreaTraversal(
        &self,
        node: u64,
    ) -> crate::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal {
        LayoutEngine::WheelScrollableAreaTraversal(self, node)
    }
    fn TextControlValueWithHardLineBreaks(&self, node: u64) -> Option<std::rc::Rc<[u16]>> {
        LayoutEngine::TextControlValueWithHardLineBreaks(self, node)
    }
    fn BlockZoomBoundsForNode(&self, node: u64) -> Option<(bool, gfx::Rect)> {
        crate::engine::scroll::page_scale_geometry::BlockZoomBoundsForNode(self, node)
    }
    fn PageScaleGeometry(
        &self,
    ) -> Option<crate::engine::scroll::page_scale_geometry::NativePageScaleGeometry> {
        LayoutEngine::PageScaleGeometry(self)
    }
}

impl<'a> LayoutNode<'a> {
    pub fn from_resident(engine: &'a dyn LayoutGeometry, id: u64) -> Option<Self> {
        Some(Self {
            output: LayoutOutput { engine },
            object: engine.GetLayoutTree()?.GetLayoutObjectForNode(id)?,
        })
    }
}

impl<'a> LayoutOutput<'a> {
    /// Publish only geometry that has completed layout.
    pub fn from_resident(engine: &'a dyn LayoutGeometry) -> Option<Self> {
        let tree = engine.GetLayoutTree()?;
        let root = tree.Root();
        if root.NeedsLayout() {
            return None;
        }
        let box_ = DynamicTo::<LayoutBox>(root as *const _);
        let box_ = unsafe { box_.as_ref() }?;
        (!box_.GetLayoutResults().is_empty()).then_some(Self { engine })
    }
}
