//! Storage belongs to the document. Each consumer acknowledges its own work.
use super::*;

pub(crate) struct LayoutUpdates {
    /// Unknown/document-wide source input changes require full tree attachment.
    pub(crate) layout_inputs_require_tree: bool,
    /// Known dirty attachment roots. An unknown or document-wide input still
    /// sets layout_inputs_require_tree; these identities never replace DOM.
    pub(crate) layout_tree_roots: UpdateSet<u64>,
    /// Subset of layout_tree_roots needing only a visit to the children.
    /// A change to the element itself always takes precedence.
    pub(crate) child_needs_reattach_layout_tree: UpdateSet<u64>,
    /// Style's NeedsReattachLayoutTree result for individual source objects.
    pub(crate) layout_reattach_nodes: UpdateSet<u64>,
    /// Style inputs not yet delivered to resident LayoutObjects. A synchronous
    /// layout consumes this delta independently of the frame's paint work.
    pub(crate) layout_style_nodes: OrderedNodeSet,
    /// Geometry-query inputs changed during source style resolution or DOM
    /// flat-tree attachment or rendered character data. Equal-style
    /// redistribution still revokes geometry;
    /// paint-only changes retain their ordinary layout/paint impact.
    pub(crate) measurement_geometry_revision: u64,
    /// Attribute metadata awaiting validation by the resident LayoutEngine.
    /// Acknowledging query geometry does not consume the frame's paint impact.
    pub(crate) geometry_input_nodes: UpdateSet<u64>,
    /// Canonical DOM editing metadata awaiting a resident LayoutObject update.
    pub(crate) editing_input_nodes: OrderedNodeSet,
}

impl Default for LayoutUpdates {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl LayoutUpdates {
    // Node::MarkAncestorsWithChildNeedsReattachLayoutTree / SetNeedsReattachLayoutTree
    // (core/dom/node.cc:1634-1686), Element::RebuildLayoutTree
    // (core/dom/element.cc:6096-6116). Keep the distinction until attachment,
    // independently of the style recalc flags cleared by FinishUpdate.
    pub(crate) fn MarkChildLayoutTreeRoot(&mut self, id: u64) {
        if self.layout_tree_roots.insert(id) {
            self.child_needs_reattach_layout_tree.insert(id);
        }
    }

    pub(crate) fn MarkLayoutTreeRoot(&mut self, id: u64) {
        self.layout_tree_roots.insert(id);
        self.child_needs_reattach_layout_tree.remove(&id);
    }

    pub(crate) fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            layout_inputs_require_tree: true,
            layout_tree_roots: HashSet::new_in(owner.clone()),
            child_needs_reattach_layout_tree: HashSet::new_in(owner.clone()),
            layout_reattach_nodes: HashSet::new_in(owner.clone()),
            layout_style_nodes: OrderedNodeSet::new_in(owner.clone()),
            measurement_geometry_revision: 0,
            geometry_input_nodes: HashSet::new_in(owner.clone()),
            editing_input_nodes: OrderedNodeSet::new_in(owner.clone()),
        }
    }
}

pub(crate) struct PaintUpdates {
    pub(crate) impact: StyleUpdateImpact,
    /// Style clients whose fragments/paint still need updating this frame.
    /// Cleared by Paint commit, not by synchronous layout or a second recalc.
    pub(crate) paint_style_nodes: UpdateSet<u64>,
    /// Generated/flattened paint input changes need ordinary fragment export.
    pub(crate) paint_style_requires_export: bool,
}

impl Default for PaintUpdates {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl PaintUpdates {
    pub(crate) fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            impact: StyleUpdateImpact::TREE,
            paint_style_nodes: HashSet::new_in(owner.clone()),
            paint_style_requires_export: true,
        }
    }
}

impl LayoutUpdates {
    pub(crate) fn FinishAttachment(&mut self) {
        self.layout_inputs_require_tree = false;
        self.layout_tree_roots.clear();
        self.child_needs_reattach_layout_tree.clear();
        self.layout_reattach_nodes.clear();
        self.layout_style_nodes.clear();
    }
}
