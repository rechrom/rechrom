//! Storage belongs to the document. Each consumer acknowledges its own work.
use super::*;

pub struct StyleInputs {
    pub(super) revision: u64,
    // Touched indices only. The actual bits belong to each DOMNode, including
    // detached nodes supplied by standalone style documents.
    pub(crate) style_flag_nodes: std::cell::RefCell<Vec<usize>>,
    pub sheet_revision: u64,
    pub parsed_style_elements: UpdateSet<u64>,
    pub dirty_style_elements: UpdateSet<u64>,
    pub all_dirty: bool,
    pub changes: UpdateSet<StyleChange>,
    /// CSSOM's Node::kInlineIndependentStyleChange fact. The resolver combines
    /// it with stronger pending invalidations and inheritance propagation.
    pub independent_inline_styles: UpdateSet<usize>,
    /// Node::SetNeedsStyleRecalc(kSubtreeStyleChange). The resolver expands
    /// these roots when it performs the existing parent-first style walk.
    pub subtree_style_recalc_roots: UpdateSet<usize>,
    /// Node's local/child style-recalc bits and pending source detach traversal.
    pub style_recalc_dirty_nodes: UpdateSet<usize>,
    pub child_needs_style_recalc: UpdateSet<usize>,
    pub detach_parent_recalc_roots: UpdateSet<usize>,
    pub attribute_changes: UpdateMap<usize, AttributeStyleChange>,
    /// Nodes whose old or new state can match the left side of a sibling
    /// combinator. Kept separately so StyleChange remains compact and deduped.
    pub sibling_sensitive_nodes: UpdateSet<usize>,
    /// Nodes whose old or new selector state can affect a descendant target.
    /// This is the small equivalent of Blink's descendant invalidation sets:
    /// ordinary local attribute changes do not dirty the whole subtree.
    pub descendant_sensitive_nodes: UpdateSet<usize>,
    /// Child-list changes that only appended at the end during this update.
    /// This lets style invalidation resolve the new subtree without revisiting
    /// every existing sibling. A remove or insert-before clears this proof.
    pub append_only_children: UpdateSet<usize>,
    pub non_append_children: UpdateSet<usize>,
    pub child_change_boundaries: UpdateMap<usize, Option<Vec<ChildrenChangeBoundary>>>,
    /// The element children each parent gained or lost in this batch: the
    /// `changed_element` of StyleEngine::
    /// ScheduleInvalidationsForHasPseudoAffectedByInsertionOrRemoval
    /// (style_engine.cc:2263-2302), which ContainerNode reports for every
    /// inserted or removed element. Style tests these subtrees against the
    /// :has() argument features (RuleInvalidationData::
    /// NeedsHasInvalidationForInsertedOrRemovedElement). None when the change
    /// is not a known element insertion or removal (a slot's flat-tree
    /// reassignment), which keeps the conservative :has() invalidation.
    pub has_changed_children: UpdateMap<usize, Option<Vec<usize>>>,
    /// Newly connected element subtrees. Structural pseudo-classes on
    /// existing siblings are invalidated through child_change_boundaries.
    pub inserted_style_subtrees: UpdateSet<usize>,
    /// StyleEngine::fonts_need_update_ (style_engine.cc:1363-1366), set by
    /// StyleEngine::FontsNeedUpdate when the FontFaceCache changed. The
    /// StyleEngine consumes it at its next Update: the MatchedPropertiesCache
    /// is invalidated (style_engine.cc:1378-1380) because cached styles hold
    /// font-relative lengths resolved against the old fonts.
    pub fonts_need_update: std::cell::Cell<bool>,
}

impl Default for StyleInputs {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl StyleInputs {
    pub fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            revision: 0,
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
