//! Document-owned style state. Mutation producers record changes here; the
//! style resolver consumes them only after a successful update.
#![allow(non_snake_case)]
use memory_allocator::MemoryAllocator;
use std::collections::{HashMap, HashSet};

/// A deduplicated node work list that keeps first-insertion order.
///
/// Style recalculation is already parent-first. Keeping that order lets the
/// Layout boundary apply ordinary `SetStyle` work without rebuilding DOM depth
/// for every changed node. Removal leaves a tombstone so the common consume
/// path stays O(1); a later insertion compacts only after tombstones dominate.
#[derive(Clone)]
pub struct OrderedNodeSet {
    entries: Vec<Option<u64>, MemoryAllocator>,
    positions: HashMap<u64, usize, std::hash::RandomState, MemoryAllocator>,
}

impl Default for OrderedNodeSet {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl OrderedNodeSet {
    fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            entries: Vec::new_in(owner.clone()),
            positions: HashMap::new_in(owner),
        }
    }

    pub fn insert(&mut self, node: u64) -> bool {
        if self.positions.contains_key(&node) {
            return false;
        }
        if self.entries.len() > self.positions.len().saturating_mul(2).saturating_add(32) {
            self.compact();
        }
        let position = self.entries.len();
        self.entries.push(Some(node));
        self.positions.insert(node, position);
        true
    }

    pub fn remove(&mut self, node: &u64) -> bool {
        let Some(position) = self.positions.remove(node) else {
            return false;
        };
        self.entries[position] = None;
        true
    }

    pub fn contains(&self, node: &u64) -> bool {
        self.positions.contains_key(node)
    }

    pub fn iter(&self) -> impl Iterator<Item = &u64> {
        self.entries.iter().filter_map(Option::as_ref)
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.positions.clear();
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.positions.clear();
        for (position, node) in self.entries.iter().enumerate() {
            self.positions
                .insert(node.expect("retained node"), position);
        }
    }
}

/// ContainerNode::ChildrenChange's element boundaries. Unknown boundaries
/// (for example a batched slot reassignment) retain conservative invalidation.
#[derive(Clone, Copy, Debug)]
pub struct ChildrenChangeBoundary {
    pub before: Option<usize>,
    pub after: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlPseudoState {
    State,
    Valid,
    Invalid,
    UserValid,
    UserInvalid,
    InRange,
    OutOfRange,
    Open,
    ActiveOption,
    Filtered,
    Default,
    HasDatalist,
    Indeterminate,
    Paused,
    Playing,
    Buffering,
    Stalled,
    Muted,
    Seeking,
    /// ScrollMarkerPseudoElement::SetSelected / ScrollMarkerGroupData::
    /// ApplyPendingScrollMarker: PseudoStateChanged(kPseudoTargetCurrent /
    /// kPseudoTargetBefore / kPseudoTargetAfter).
    TargetCurrent,
    TargetBefore,
    TargetAfter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserActionPseudoState {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleChange {
    /// LayoutSelection focus change: local ::selection recalc and the
    /// source kPseudoSelection descendant/sibling/relational invalidations.
    PseudoSelection(usize),
    Node(usize),
    /// Attribute mutation with old/new selector keys retained below.
    AttributeValue(usize),
    /// TextControlElement::UpdatePlaceholderVisibility changed its pseudo state.
    PlaceholderShown(usize),
    /// A character-data mutation toggled the parent's `:empty` state without
    /// changing its element-child sequence. Chromium carries this distinction
    /// in ChildrenChange::affects_elements.
    EmptyState(usize),
    /// Element::UpdateDirectionalityAndDescendant changed the cached direction.
    Directionality(usize),
    /// CustomElementDefinition::Upgrade changed the element's `:defined`
    /// pseudo state. Constructor DOM mutations are recorded independently.
    Defined(usize),
    /// Form association/group observers notify a specific pseudo, without
    /// changing this control's attributes or every sibling selector input.
    ControlPseudo(usize, ControlPseudoState),
    /// Element::SetHovered/SetActive changed the canonical DOM state.
    UserAction(usize, UserActionPseudoState),
    /// Element::SetDragged carries its actual native attachment at mutation;
    /// selector flags and local/subtree invalidation remain Style-owned.
    Dragged(usize, bool),
    /// Only the inline declaration attribute changed. The resolver may keep
    /// selector dependencies local after proving no rule reads that attribute.
    InlineStyle(usize),
    /// The retained exportparts NamesMap changed. ::part invalidation starts
    /// at this host's attached ShadowRoot and reaches all exposed descendants.
    ExportParts(usize),
    Children(usize),
    /// Element::FinishParsingChildren -> DidFinishParsingChildren
    /// (element.cc:8083-8103): the parser closed this element, so its
    /// structural pseudo-classes that waited for IsFinishedParsingChildren
    /// (:last-child, :only-child, :last-of-type, :nth-last-*) now evaluate
    /// against the complete child list: CheckForSiblingStyleChanges(
    /// kFinishedParsingChildren, nullptr, lastChild(), nullptr).
    FinishedParsingChildren(usize),
    Animation(usize),
    /// Resolved image payload changed; DOM and selector inputs are unchanged.
    Resource(usize),
    /// Node::SetNeedsStyleRecalc(kSubtreeStyleChange) from a DOM owner (e.g.
    /// HTMLTextAreaElement::SetValueCommon's kControlValue request): the node
    /// and its flat subtree (subtree_style_recalc_roots) recalc; no
    /// selector invalidation is scheduled.
    SubtreeStyleChange(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleUpdateImpact {
    pub reattach: bool,
    pub layout: bool,
    pub paint: bool,
}

impl StyleUpdateImpact {
    pub fn Merge(&mut self, other: Self) {
        self.reattach |= other.reattach;
        self.layout |= other.layout;
        self.paint |= other.paint;
    }
    pub fn IsEmpty(self) -> bool {
        !self.reattach && !self.layout && !self.paint
    }
    pub const LAYOUT: Self = Self {
        reattach: false,
        layout: true,
        paint: true,
    };
    pub const TREE: Self = Self {
        reattach: true,
        layout: true,
        paint: true,
    };
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StyleUpdateStats {
    pub resolved_nodes: usize,
    pub changed_nodes: usize,
    pub rule_sets_built: usize,
}

/// DOM mutation facts consumed by compiled StyleEngine invalidation sets.
#[derive(Default)]
pub struct AttributeStyleChange {
    pub names: HashSet<String>,
    pub classes: HashSet<String>,
    pub ids: HashSet<String>,
}

type UpdateSet<T> = HashSet<T, std::hash::RandomState, MemoryAllocator>;
type UpdateMap<K, V> = HashMap<K, V, std::hash::RandomState, MemoryAllocator>;

/// Read-only computed counter maps for generated content. A document
/// retains only the definitions, never the resolver or its active sheets.
pub trait ICounterStyleResolver {
    /// Begin at the declaring stylesheet's scope and search its ancestors.
    fn FindCounterStyle(
        &self,
        root: crate::LiveNode<'_>,
        name: &foundation::AtomicString,
    ) -> Option<foundation::Persistent<layout_style::style::counter_style::CounterStyle>>;
}

/// Supplied after a successful resolver pass. No-work commits preserve the
/// previous counter maps and all pending layout reattachment requests.
pub struct StyleDependencies {
    pub counters: Option<std::rc::Rc<dyn ICounterStyleResolver>>,
    pub reattach: HashSet<u64>,
}

pub struct StyleState {
    // Touched indices only. The actual bits belong to each DOMNode, including
    // detached nodes supplied by standalone style documents.
    pub(crate) style_flag_nodes: std::cell::RefCell<Vec<usize>>,
    pub counter_styles: Option<std::rc::Rc<dyn ICounterStyleResolver>>,
    pub sheet_revision: u64,
    /// LinkStyle request lifetime. Disconnecting an owner invalidates its
    /// pending load even if it is reinserted with the very same attributes.
    pub link_style_requests: UpdateMap<u64, std::rc::Rc<str>>,
    pub parsed_style_elements: UpdateSet<u64>,
    pub dirty_style_elements: UpdateSet<u64>,
    // Media type, viewport width/height, resolution, preferred color scheme.
    pub environment: Option<(u8, Option<f64>, Option<f64>, Option<f64>, u8)>,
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
    /// Unknown/document-wide source input changes require full tree attachment.
    pub layout_inputs_require_tree: bool,
    /// Known dirty attachment roots. An unknown or document-wide input still
    /// sets layout_inputs_require_tree; these identities never replace DOM.
    pub layout_tree_roots: UpdateSet<u64>,
    /// Subset of layout_tree_roots needing only a visit to the children.
    /// A change to the element itself always takes precedence.
    pub child_needs_reattach_layout_tree: UpdateSet<u64>,
    /// Style's NeedsReattachLayoutTree result for individual source objects.
    pub layout_reattach_nodes: UpdateSet<u64>,
    pub impact: StyleUpdateImpact,
    pub stats: StyleUpdateStats,
    /// Style inputs not yet delivered to resident LayoutObjects. A synchronous
    /// layout consumes this delta independently of the frame's paint work.
    pub layout_style_nodes: OrderedNodeSet,
    /// Style clients whose fragments/paint still need updating this frame.
    /// Cleared by Paint commit, not by synchronous layout or a second recalc.
    pub paint_style_nodes: UpdateSet<u64>,
    /// Generated/flattened paint input changes need ordinary fragment export.
    pub paint_style_requires_export: bool,
    /// Geometry-query inputs changed during source style resolution or DOM
    /// flat-tree attachment or rendered character data. Equal-style
    /// redistribution still revokes geometry;
    /// paint-only changes retain their ordinary layout/paint impact.
    pub measurement_geometry_revision: u64,
    /// Attribute metadata awaiting validation by the resident LayoutEngine.
    /// Acknowledging query geometry does not consume the frame's paint impact.
    pub geometry_input_nodes: UpdateSet<u64>,
    /// Canonical DOM editing metadata awaiting a resident LayoutObject update.
    pub editing_input_nodes: OrderedNodeSet,
    /// StyleEngine::fonts_need_update_ (style_engine.cc:1363-1366), set by
    /// StyleEngine::FontsNeedUpdate when the FontFaceCache changed. The
    /// StyleEngine consumes it at its next Update: the MatchedPropertiesCache
    /// is invalidated (style_engine.cc:1378-1380) because cached styles hold
    /// font-relative lengths resolved against the old fonts.
    pub(crate) fonts_need_update: std::cell::Cell<bool>,
}

impl Default for StyleState {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl StyleState {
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
            style_flag_nodes: Default::default(),
            sheet_revision: 0,
            counter_styles: None,
            environment: None,
            link_style_requests: HashMap::new_in(owner.clone()),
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
            layout_inputs_require_tree: true,
            layout_tree_roots: HashSet::new_in(owner.clone()),
            child_needs_reattach_layout_tree: HashSet::new_in(owner.clone()),
            layout_reattach_nodes: HashSet::new_in(owner.clone()),
            impact: StyleUpdateImpact::TREE,
            stats: Default::default(),
            layout_style_nodes: OrderedNodeSet::new_in(owner.clone()),
            paint_style_nodes: HashSet::new_in(owner.clone()),
            paint_style_requires_export: true,
            measurement_geometry_revision: 0,
            geometry_input_nodes: HashSet::new_in(owner.clone()),
            editing_input_nodes: OrderedNodeSet::new_in(owner.clone()),
            fonts_need_update: Default::default(),
        }
    }
}

/// Borrow the inputs and sparse scheduling queue for one style pass.
/// Layout work and published metrics stay with the host.
#[derive(Clone, Copy)]
pub struct StyleDirtyTraverser<'a> {
    pub(crate) state: &'a StyleState,
    pub(crate) document: &'a dyn crate::style_document::IStyleDocument,
    full: bool,
}

/// Invalidation has already selected direct recalc targets. Notifications
/// still need selector-dependent expansion by the style engine.
#[derive(Clone, Copy, Debug)]
pub enum StyleDirtyNode<'a> {
    Recalc(usize),
    Change(&'a StyleChange),
}

pub enum StyleDirtyNodes<'a> {
    Subtree(StyleSubtree<'a>),
    Changes(std::collections::hash_set::Iter<'a, StyleChange>),
}

impl<'a> Iterator for StyleDirtyNodes<'a> {
    type Item = StyleDirtyNode<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Subtree(nodes) => nodes.next().map(StyleDirtyNode::Recalc),
            Self::Changes(changes) => changes.next().map(StyleDirtyNode::Change),
        }
    }
}

/// Keep the same stack order as subtree invalidation. A slot distribution
/// edge would visit light children twice, so follow only DOM and shadow edges.
pub struct StyleSubtree<'a> {
    document: &'a dyn crate::style_document::IStyleDocument,
    pending: Vec<usize>,
}

impl<'a> StyleSubtree<'a> {
    pub fn new(document: &'a dyn crate::style_document::IStyleDocument, root: usize) -> Self {
        Self { document, pending: vec![root] }
    }
}

impl Iterator for StyleSubtree<'_> {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        use crate::style_document::StyleRelation::{Children, ShadowRoot};
        while let Some(index) = self.pending.pop() {
            let node = self.document.Query(index).node;
            self.pending.extend_from_slice(self.document.Traverse(index, Children).AsSlice());
            if let Some(shadow) = self.document.Traverse(index, ShadowRoot).First() {
                self.pending.push(shadow);
            }
            if node.Type() == crate::persistent_document::DOMNodeType::kElement {
                return Some(index);
            }
        }
        None
    }
}

impl<'a> IntoIterator for StyleDirtyTraverser<'a> {
    type Item = StyleDirtyNode<'a>;
    type IntoIter = StyleDirtyNodes<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        if self.full {
            StyleDirtyNodes::Subtree(StyleSubtree::new(self.document, self.document.Root()))
        } else {
            StyleDirtyNodes::Changes(self.state.changes.iter())
        }
    }
}

impl<'a> StyleDirtyTraverser<'a> {
    /// Frame and sheet changes can require a full pass even for a clean DOM.
    pub fn ForRecalc(mut self, invalidate_all: bool) -> Self {
        self.full |= invalidate_all;
        self
    }

    /// Global cache invalidation is independent of visiting individual nodes.
    pub fn GlobalInputsChanged(self) -> bool {
        self.state.all_dirty
    }

    /// Cache maintenance inspects original reasons, never the expanded tree.
    pub fn Notifications(self) -> impl ExactSizeIterator<Item = &'a StyleChange> {
        self.state.changes.iter()
    }

    /// Check local notifications separately from global and sheet changes.
    #[inline]
    pub fn HasNodeChanges(self) -> bool {
        !self.state.changes.is_empty()
    }
    #[inline]
    pub fn AttributeChanges(self) -> &'a UpdateMap<usize, AttributeStyleChange> {
        &self.state.attribute_changes
    }
    #[inline]
    pub fn FontsNeedUpdate(self) -> bool {
        self.state.fonts_need_update.get()
    }
    #[inline]
    pub fn TakeFontUpdate(self) -> bool {
        self.state.fonts_need_update.replace(false)
    }
    #[inline]
    pub fn SheetRevision(self) -> u64 {
        self.state.sheet_revision
    }
    #[inline]
    pub fn IndependentInlineStyles(self) -> &'a UpdateSet<usize> {
        &self.state.independent_inline_styles
    }
    #[inline]
    pub fn SubtreeStyleRecalcRoots(self) -> &'a UpdateSet<usize> {
        &self.state.subtree_style_recalc_roots
    }
    #[inline]
    pub fn DetachParentRecalcRoots(self) -> &'a UpdateSet<usize> {
        &self.state.detach_parent_recalc_roots
    }
    #[inline]
    pub fn ChildChangeBoundaries(
        self,
    ) -> &'a UpdateMap<usize, Option<Vec<ChildrenChangeBoundary>>> {
        &self.state.child_change_boundaries
    }
    #[inline]
    pub fn HasChangedChildren(self) -> &'a UpdateMap<usize, Option<Vec<usize>>> {
        &self.state.has_changed_children
    }
    #[inline]
    pub fn InsertedStyleSubtrees(self) -> &'a UpdateSet<usize> {
        &self.state.inserted_style_subtrees
    }
    #[inline]
    pub fn SiblingSensitiveNodes(self) -> &'a UpdateSet<usize> {
        &self.state.sibling_sensitive_nodes
    }
    #[inline]
    pub fn DescendantSensitiveNodes(self) -> &'a UpdateSet<usize> {
        &self.state.descendant_sensitive_nodes
    }
    #[inline]
    pub fn DirtyStyleElements(self) -> &'a UpdateSet<u64> {
        &self.state.dirty_style_elements
    }
}

impl StyleState {
    #[inline]
    pub fn DirtyTraverser<'a>(&'a self, document: &'a dyn crate::style_document::IStyleDocument) -> StyleDirtyTraverser<'a> {
        StyleDirtyTraverser { state: self, document, full: self.all_dirty }
    }

    /// Commit only a completed pass. Preserve dirty inputs across an error
    /// and keep pending layout work until layout consumes it.
    pub fn ClearStyleDirty(&mut self) {
        self.all_dirty = false;
        self.changes.clear();
        self.independent_inline_styles.clear();
        self.subtree_style_recalc_roots.clear();
        self.style_recalc_dirty_nodes.clear();
        self.child_needs_style_recalc.clear();
        self.detach_parent_recalc_roots.clear();
        self.attribute_changes.clear();
        self.sibling_sensitive_nodes.clear();
        self.descendant_sensitive_nodes.clear();
        self.append_only_children.clear();
        self.non_append_children.clear();
        self.child_change_boundaries.clear();
        self.has_changed_children.clear();
        self.inserted_style_subtrees.clear();
    }

    /// Publish the completed pass and acknowledge its style dirtiness together.
    pub fn FinishStyleUpdate(
        &mut self,
        stats: StyleUpdateStats,
        impact: StyleUpdateImpact,
        dependencies: Option<StyleDependencies>,
    ) {
        if let Some(dependencies) = dependencies {
            self.counter_styles = dependencies.counters;
            self.layout_reattach_nodes.extend(dependencies.reattach);
        }
        self.stats = stats;
        if impact.layout {
            self.measurement_geometry_revision = self.measurement_geometry_revision.wrapping_add(1);
        }
        self.impact.Merge(impact);
        self.ClearStyleDirty();
    }
}
