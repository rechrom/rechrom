//! Storage belongs to the document. Each consumer acknowledges its own work.
use super::*;

pub(crate) struct StyleInputs {
    // Touched indices only. The actual bits belong to each DOMNode, including
    // detached nodes supplied by standalone style documents.
    pub(crate) style_flag_nodes: std::cell::RefCell<Vec<usize>>,
    pub(crate) sheet_revision: u64,
    pub(crate) parsed_style_elements: UpdateSet<u64>,
    pub(crate) dirty_style_elements: UpdateSet<u64>,
    pub(crate) all_dirty: bool,
    pub(crate) changes: UpdateSet<StyleChange>,
    /// CSSOM's Node::kInlineIndependentStyleChange fact. The resolver combines
    /// it with stronger pending invalidations and inheritance propagation.
    pub(crate) independent_inline_styles: UpdateSet<usize>,
    /// Node::SetNeedsStyleRecalc(kSubtreeStyleChange). The resolver expands
    /// these roots when it performs the existing parent-first style walk.
    pub(crate) subtree_style_recalc_roots: UpdateSet<usize>,
    /// Node's local/child style-recalc bits and pending source detach traversal.
    pub(crate) style_recalc_dirty_nodes: UpdateSet<usize>,
    pub(crate) child_needs_style_recalc: UpdateSet<usize>,
    pub(crate) detach_parent_recalc_roots: UpdateSet<usize>,
    pub(crate) attribute_changes: UpdateMap<usize, AttributeStyleChange>,
    /// Nodes whose old or new state can match the left side of a sibling
    /// combinator. Kept separately so StyleChange remains compact and deduped.
    pub(crate) sibling_sensitive_nodes: UpdateSet<usize>,
    /// Nodes whose old or new selector state can affect a descendant target.
    /// This is the small equivalent of Blink's descendant invalidation sets:
    /// ordinary local attribute changes do not dirty the whole subtree.
    pub(crate) descendant_sensitive_nodes: UpdateSet<usize>,
    /// Child-list changes that only appended at the end during this update.
    /// This lets style invalidation resolve the new subtree without revisiting
    /// every existing sibling. A remove or insert-before clears this proof.
    pub(crate) append_only_children: UpdateSet<usize>,
    pub(crate) non_append_children: UpdateSet<usize>,
    pub(crate) child_change_boundaries: UpdateMap<usize, Option<Vec<ChildrenChangeBoundary>>>,
    /// The element children each parent gained or lost in this batch: the
    /// `changed_element` of StyleEngine::
    /// ScheduleInvalidationsForHasPseudoAffectedByInsertionOrRemoval
    /// (style_engine.cc:2263-2302), which ContainerNode reports for every
    /// inserted or removed element. Style tests these subtrees against the
    /// :has() argument features (RuleInvalidationData::
    /// NeedsHasInvalidationForInsertedOrRemovedElement). None when the change
    /// is not a known element insertion or removal (a slot's flat-tree
    /// reassignment), which keeps the conservative :has() invalidation.
    pub(crate) has_changed_children: UpdateMap<usize, Option<Vec<usize>>>,
    /// Newly connected element subtrees. Structural pseudo-classes on
    /// existing siblings are invalidated through child_change_boundaries.
    pub(crate) inserted_style_subtrees: UpdateSet<usize>,
    /// StyleEngine::fonts_need_update_ (style_engine.cc:1363-1366), set by
    /// StyleEngine::FontsNeedUpdate when the FontFaceCache changed. The
    /// StyleEngine consumes it at its next Update: the MatchedPropertiesCache
    /// is invalidated (style_engine.cc:1378-1380) because cached styles hold
    /// font-relative lengths resolved against the old fonts.
    pub(crate) fonts_need_update: std::cell::Cell<bool>,
}

impl Default for StyleInputs {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl StyleInputs {
    pub(crate) fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            style_flag_nodes: Default::default(),
            sheet_revision: 0,
            parsed_style_elements: HashSet::new_in(owner.clone()),
            dirty_style_elements: HashSet::new_in(owner.clone()),
            all_dirty: true,
            changes: HashSet::new_in(owner.clone()),
            independent_inline_styles: HashSet::new_in(owner.clone()),
            subtree_style_recalc_roots: HashSet::new_in(owner.clone()),
            style_recalc_dirty_nodes: HashSet::new_in(owner.clone()),
            child_needs_style_recalc: HashSet::new_in(owner.clone()),
            detach_parent_recalc_roots: HashSet::new_in(owner.clone()),
            attribute_changes: HashMap::new_in(owner.clone()),
            sibling_sensitive_nodes: HashSet::new_in(owner.clone()),
            descendant_sensitive_nodes: HashSet::new_in(owner.clone()),
            append_only_children: HashSet::new_in(owner.clone()),
            non_append_children: HashSet::new_in(owner.clone()),
            child_change_boundaries: HashMap::new_in(owner.clone()),
            has_changed_children: HashMap::new_in(owner.clone()),
            inserted_style_subtrees: HashSet::new_in(owner.clone()),
            fonts_need_update: Default::default(),
        }
    }
}

#[derive(Default)]
pub(crate) struct StyleResults {
    pub(crate) counter_styles: Option<std::rc::Rc<dyn ICounterStyleResolver>>,
    pub(crate) stats: StyleUpdateStats,
}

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

impl StyleResults {
    /// Publish the completed pass and acknowledge its style dirtiness together.
    pub(crate) fn FinishStyleUpdate(
        &mut self,
        inputs: &mut StyleInputs,
        layout: &mut LayoutUpdates,
        paint: &mut PaintUpdates,
        stats: StyleUpdateStats,
        impact: StyleUpdateImpact,
        dependencies: Option<StyleDependencies>,
    ) {
        if let Some(dependencies) = dependencies {
            self.counter_styles = dependencies.counters;
            layout.layout_reattach_nodes.extend(dependencies.reattach);
        }
        self.stats = stats;
        if impact.layout {
            layout.measurement_geometry_revision =
                layout.measurement_geometry_revision.wrapping_add(1);
        }
        paint.impact.Merge(impact);
        inputs.ClearStyleDirty();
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
