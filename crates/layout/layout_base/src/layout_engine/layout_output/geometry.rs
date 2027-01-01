use super::*;

/// The resident geometry and services used by layout results. The owner
/// supplies a stable tree and matching tables for the entire result borrow.
// Kept: an embedder can publish geometry without the built-in lifecycle.
pub trait LayoutGeometry {
    fn GetLayoutTree(&self) -> Option<&LayoutObjectTree>;
    fn LayoutTables(&self) -> (&LayoutAlgorithmSet, &LayoutObjectFactorySet);
    fn LayoutZoomFactor(&self) -> f64;
    fn LogicalTreeOrder(&self, object: &LayoutObject) -> Option<u64>;
    /// Pure geometry publishers need not provide interactive pointer queries.
    fn PointerEngine(&self) -> Option<(&dyn ILayoutPointerEngine, LayoutRead<'_>)> {
        None
    }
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
        (&self.registry_.algorithms, &self.registry_.objects)
    }
    fn LayoutZoomFactor(&self) -> f64 {
        LayoutEngine::LayoutZoomFactor(self)
    }
    fn PointerEngine(&self) -> Option<(&dyn ILayoutPointerEngine, LayoutRead<'_>)> {
        LayoutEngine::PointerEngine(self)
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
        self.ScrollEngine().map_or_else(crate::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableAreaTraversal::Empty, |(engine, pass)| engine.WheelScrollableAreaTraversal(pass, node))
    }
    fn TextControlValueWithHardLineBreaks(&self, node: u64) -> Option<std::rc::Rc<[u16]>> {
        let (engine, pass) = self.SelectionEngine()?;
        engine.TextControlValueWithHardLineBreaks(pass, node)
    }
    fn BlockZoomBoundsForNode(&self, node: u64) -> Option<(bool, gfx::Rect)> {
        let (engine, pass) = self.ScrollEngine()?;
        engine.BlockZoomBoundsForNode(pass, node)
    }
    fn PageScaleGeometry(
        &self,
    ) -> Option<crate::engine::scroll::page_scale_geometry::NativePageScaleGeometry> {
        let (engine, pass) = self.ScrollEngine()?;
        engine.PageScaleGeometry(pass)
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
        if root.FrameViewNeedsLayout() {
            return None;
        }
        let box_ = DynamicTo::<LayoutBox>(root as *const _);
        let box_ = unsafe { box_.as_ref() }?;
        (!box_.GetLayoutResults().is_empty()).then_some(Self { engine })
    }
}
