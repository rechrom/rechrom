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
pub(crate) struct OrderedNodeSet {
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

/// Acknowledgements apply only to the observed document and generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleChanges {
    document: crate::Node,
    revision: u64,
    tree_version: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirtyType {
    StyleInvalidation,
    ChildStyleInvalidation,
    StyleRecalc,
    ChildStyleRecalc,
    StyleChanges(StyleChanges),
}

mod updates;
pub(crate) use updates::{StyleInputs, LayoutUpdates, PaintUpdates};

/// Borrow the inputs and sparse scheduling queue for one style pass.
/// Layout work and published metrics stay with the host.
#[derive(Clone, Copy)]
pub struct StyleDirtyTraverser<'a> {
    pub(crate) state: &'a StyleInputs,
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
    /// Capture before invalidation. The token owns no queue or node borrow.
    pub fn Revision(self) -> StyleChanges {
        let root = self.document.Query(self.document.Root()).DocumentInfo();
        StyleChanges {
            document: root.handle,
            revision: self.state.revision,
            tree_version: root.DomTreeVersion(),
        }
    }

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
    pub fn HasChildListChanges(self) -> bool {
        !self.state.append_only_children.is_empty() || !self.state.non_append_children.is_empty()
    }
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

impl StyleInputs {
    #[inline]
    pub fn DirtyTraverser<'a>(&'a self, document: &'a dyn crate::style_document::IStyleDocument) -> StyleDirtyTraverser<'a> {
        StyleDirtyTraverser { state: self, document, full: self.all_dirty }
    }

    pub(crate) fn Changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Inputs coalesce by node. On a stale acknowledgement preserve the whole
    /// merged set, including a second notification for the very same node.
    pub(crate) fn Acknowledge(&mut self, current: StyleChanges, consumed: StyleChanges) {
        if current == consumed {
            self.ClearStyleDirty();
        }
    }

    /// Commit only a completed pass. Preserve dirty inputs across an error
    /// and keep pending layout work until layout consumes it.
    pub(crate) fn ClearStyleDirty(&mut self) {
        self.Changed();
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
}
