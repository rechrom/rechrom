// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//
// The Document as SelectorChecker, SelectorQuery and SelectorFilter reach it
// through `Element::GetDocument()`: the live dom arena plus the selector facts
// Blink keeps on Document and Element that the dom arena does not store.
//
// - SelectorDocumentState is owned by the StyleEngine (shared with the
//   bindings' querySelector path): Document's SelectorQueryCache, the
//   resident SelectorFilter, ElementData's atomized class/id/attribute values,
//   Element's subtree bloom filter and the ChildrenAffectedBy* / AffectedBy*
//   style flags Blink stores on Node and ElementRareData, plus the
//   hover/focus/active, FocusController and DevTools forced-state inputs.
// - SelectorDocument<'d> borrows one live dom Document for a lifecycle pass
//   and shares the state's caches. Its methods are the Blink Element / Node /
//   Document methods the checker calls that dom does not provide; each names
//   its Blink method. Element, ContainerNode, TreeScope and Node are dom arena
//   indices: identity is index equality, as a raw `Element*` compares by
//   address.
#![allow(non_snake_case)]

use crate::css_selector::{
    CSSSelectorComplex, MatchType, PseudoType, QualifiedName, RelationType,
};
use crate::css_selector_list::CSSSelectorList;
use crate::match_flags::MatchFlags;
use crate::parser::css_selector_parser::{
    CSSSelectorParser, SelectorParserContext, SelectorParserOptions,
};
use crate::selector_checker::{
    ContainerInvalidationFlag, ElementClass, ElementInvalidationFlag, MatchResult, Mode,
    SelectorChecker, SelectorCheckingContext, SelectorRuntimeFeature,
};
use crate::selector_filter::{
    FilterForAttribute, FilterForString, IsExcludedAttribute, SelectorFilter,
    AttributesToExcludeHashesFor, kAttributeSalt, kClassSalt, kIdSalt, kTagNameSalt,
};
use crate::selector_query::{SelectorQuery, SelectorQueryCache, SelectorQuerySyntaxError};
use crate::style_scope_frame::{StyleScope, StyleScopeFrame};
use dom::persistent_document::{
    CompatibilityMode, DOMAttribute, DOMAutofillState, DOMInputType, DOMNamespace, DOMNodeType,
    DOMShadowRootMode,
};
use dom::user_interaction_state::UserInteractionState;
use dom::Document;
use foundation::AtomicString;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Admitted frame setting for spatial-navigation selector matching.
///
/// cpp: core/frame/settings.json5:397-402 defaults spatialNavigationEnabled
/// to false. Rechrom has no spatial-navigation controller/active-selection-end
/// producer yet, so enabling it must be rejected at this input boundary rather
/// than represented by fabricated focus state or a negative selector result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpatialNavigationPolicy {
    #[default]
    Disabled,
}

impl TryFrom<bool> for SpatialNavigationPolicy {
    type Error = SelectorQueryError;

    fn try_from(enabled: bool) -> Result<Self, Self::Error> {
        if enabled {
            Err(SelectorQueryError::Unsupported(
                "enabled spatial navigation requires its interaction controller and listbox active-selection-end owner".into(),
            ))
        } else {
            Ok(Self::Disabled)
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedSelectorMatch {
    pub specificity: u32,
    pub proximity: u32,
}
/// The bindings' error for querySelector / matches / closest: the source
/// SyntaxError, or a selector feature whose DOM owner is not admitted yet.
#[derive(Debug)]
pub enum SelectorQueryError {
    Syntax(SelectorQuerySyntaxError),
    Unsupported(std::string::String),
}
impl From<SelectorQuerySyntaxError> for SelectorQueryError {
    fn from(value: SelectorQuerySyntaxError) -> Self {
        Self::Syntax(value)
    }
}

// cpp: Attribute::Matches (core/dom/attribute.h:107-111). Blink's AttributeCollection
// is a borrowed view over ElementData: read the document's resident attributes
// instead of copying their strings per attribute revision.
pub fn AttributeMatches(data: &DOMAttribute, name: &QualifiedName, ignore_case: bool) -> bool {
    (if ignore_case {
        name.LocalName()
            .EqualsUtf8IgnoringAsciiCase(&data.local_name)
    } else {
        name.LocalName().EqualsUtf8(&data.local_name)
    }) && (name.NamespaceURI().IsNull() && data.namespace_uri.is_empty()
        || name.NamespaceURI().EqualsUtf8("*")
        || name.NamespaceURI().EqualsUtf8(&data.namespace_uri))
}

/// The atomized per-element facts Blink keeps on ElementData (class list,
/// id, attribute atoms) and Element (subtree and attribute/class bloom
/// filters), keyed by the dom's selector-filter revisions, plus the resident
/// ancestor SelectorFilter.
#[derive(Default)]
struct ElementDataCache {
    ancestor: Rc<RefCell<SelectorFilter>>,
    subjects: Vec<Option<(u64, u32)>>,
    subtrees: Vec<Option<(u64, u32)>>,
    identifiers: Vec<Option<(u64, Rc<Vec<u32>>)>>,
    classes: Vec<Option<(u64, Rc<[AtomicString]>)>>,
    // Blink's Attribute stores atomized names and values in ElementData. The
    // compact DOM boundary keeps UTF-8 strings, so retain their exact atoms in
    // the document-owned selector cache instead of re-entering the global atom
    // table for every RuleData candidate.
    attribute_atoms: HashMap<String, AtomicString>,
    empty_classes: Rc<[AtomicString]>,
    local_name_atoms: Vec<Option<AtomicString>>,
    id_atoms: Vec<Option<(u64, AtomicString)>>,
    ancestor_revision: Option<(dom::Node, u64)>,
}

fn NodeCacheGet<T>(cache: &[Option<T>], index: usize) -> Option<&T> {
    cache.get(index).and_then(Option::as_ref)
}

fn NodeCacheInsert<T>(cache: &mut Vec<Option<T>>, index: usize, value: T) {
    if cache.len() <= index {
        cache.resize_with(index + 1, || None);
    }
    cache[index] = Some(value);
}

fn NamespaceURI(namespace: DOMNamespace) -> AtomicString {
    static HTML: std::sync::LazyLock<AtomicString> =
        std::sync::LazyLock::new(|| AtomicString::from_str("http://www.w3.org/1999/xhtml"));
    static SVG: std::sync::LazyLock<AtomicString> =
        std::sync::LazyLock::new(|| AtomicString::from_str("http://www.w3.org/2000/svg"));
    static MATHML: std::sync::LazyLock<AtomicString> =
        std::sync::LazyLock::new(|| AtomicString::from_str("http://www.w3.org/1998/Math/MathML"));
    match namespace {
        DOMNamespace::kHTML => HTML.clone(),
        DOMNamespace::kSVG => SVG.clone(),
        DOMNamespace::kMathML => MATHML.clone(),
        DOMNamespace::kNone => AtomicString::from_str(""),
    }
}

type ElementFlags = Rc<RefCell<HashMap<usize, Vec<ElementInvalidationFlag>>>>;
type ContainerFlags = Rc<RefCell<HashMap<usize, Vec<ContainerInvalidationFlag>>>>;

/// One live dom Document as the selector code reaches it through
/// `Element::GetDocument()`, bound for one lifecycle pass.
pub struct SelectorDocument<'d> {
    document: &'d Document,
    ancestor: Rc<RefCell<SelectorFilter>>,
    element_data: Rc<RefCell<ElementDataCache>>,
    interaction: UserInteractionState,
    spatial_navigation_policy: SpatialNavigationPolicy,
    forced: HashMap<u64, Vec<PseudoType>>,
    frame_active: bool,
    page_active: bool,
    slot_assignment_dirty: HashSet<u64>,
    // cpp: Document::in_pseudo_has_checking_ via CheckPseudoHasCacheScope.
    has_depth: Cell<u32>,
    element_flags: ElementFlags,
    subject_flags: Rc<RefCell<HashMap<usize, MatchFlags>>>,
    sibling_has_flags: Rc<RefCell<HashMap<usize, u8>>>,
    container_flags: ContainerFlags,
    logical_pseudo_enabled: Cell<bool>,
}
impl<'d> SelectorDocument<'d> {
    /// cpp: Node::GetDocument.
    pub fn document(&self) -> &'d Document {
        self.document
    }

    /// Runs one translated SelectorChecker operation with Chromium's runtime
    /// feature state for logical pseudo matching, then restores the shared
    /// state before it can be reused by querySelector or another
    /// rule-collection pass.
    pub fn WithLogicalPseudoMode<T>(&self, enabled: bool, operation: impl FnOnce() -> T) -> T {
        struct LogicalPseudoScope<'a> {
            value: &'a Cell<bool>,
            previous: bool,
        }
        impl Drop for LogicalPseudoScope<'_> {
            fn drop(&mut self) {
                self.value.set(self.previous);
            }
        }
        let _scope = LogicalPseudoScope {
            value: &self.logical_pseudo_enabled,
            previous: self.logical_pseudo_enabled.replace(enabled),
        };
        operation()
    }
    /// cpp: RuntimeEnabledFeatures::CSSLogicalCombinationPseudoEnabled.
    pub fn CSSLogicalCombinationPseudoEnabled(&self) -> bool {
        self.logical_pseudo_enabled.get()
    }

    /// cpp: DynamicTo<Element>(node).
    pub fn AsElement(&self, index: usize) -> Option<usize> {
        (self.document.Node(index).Type() == DOMNodeType::kElement).then_some(index)
    }
    /// cpp: Element::FastGetAttribute.
    fn FastGetAttribute(&self, index: usize, name: &str) -> Option<&'d str> {
        self.document
            .Node(index)
            .FindAttribute(name)
            .map(|v| v.value.as_str())
    }
    /// cpp: Node::GetTreeScope().RootNode().
    pub fn TreeScopeRootNode(&self, index: usize) -> usize {
        let mut i = index;
        while let Some(p) = self.document.Node(i).Parent() {
            i = p;
        }
        i
    }
    fn Sibling(&self, index: usize, forward: bool, elements: bool) -> Option<usize> {
        let siblings = self
            .document
            .Node(self.document.Node(index).Parent()?)
            .Children();
        let position = siblings.iter().position(|&v| v == index)?;
        let candidates: Box<dyn Iterator<Item = &usize>> = if forward {
            Box::new(siblings[position + 1..].iter())
        } else {
            Box::new(siblings[..position].iter().rev())
        };
        candidates
            .filter(|&&v| !elements || self.document.Node(v).Type() == DOMNodeType::kElement)
            .next()
            .copied()
    }
    /// cpp: Node::parentNode.
    pub fn ParentNode(&self, node: &usize) -> Option<usize> {
        self.document.Node(*node).Parent()
    }
    /// cpp: Node::previousSibling.
    pub fn PreviousSiblingNode(&self, node: &usize) -> Option<usize> {
        self.Sibling(*node, false, false)
    }
    /// cpp: ElementTraversal::FirstChild.
    pub fn FirstChildElement(&self, node: &usize) -> Option<usize> {
        self.document
            .Node(*node)
            .Children()
            .iter()
            .find_map(|&v| self.AsElement(v))
    }
    /// cpp: Node::firstChild.
    pub fn FirstChildNode(&self, node: &usize) -> Option<usize> {
        self.document.Node(*node).Children().first().copied()
    }
    /// cpp: Node::nextSibling.
    pub fn NextSiblingNode(&self, node: &usize) -> Option<usize> {
        self.Sibling(*node, true, false)
    }
    /// cpp: Node::IsElementNode.
    pub fn NodeIsElement(&self, node: &usize) -> bool {
        self.document.Node(*node).Type() == DOMNodeType::kElement
    }
    /// cpp: DynamicTo<Text>(node)->data().
    pub fn TextNodeData(&self, node: &usize) -> Option<AtomicString> {
        (self.document.Node(*node).Type() == DOMNodeType::kText)
            .then(|| AtomicString::from_str(self.document.Node(*node).Data()))
    }
    /// cpp: Node::IsInTreeScope.
    pub fn IsInTreeScope(&self, node: &usize) -> bool {
        let root = self.TreeScopeRootNode(*node);
        self.document.Node(root).Type() == DOMNodeType::kDocument
            || self.document.ShadowHost(root).is_some()
    }
    /// cpp: TreeScope::ContainsMultipleElementsWithId.
    pub fn ContainsMultipleElementsWithId(&self, scope: &usize, id: &AtomicString) -> bool {
        self.document
            .TreeScopeContainsMultipleElementsWithId(*scope, &id.Utf8())
    }
    /// cpp: TreeScope::GetAllElementsById, in tree order.
    pub fn GetAllElementsById(&self, scope: &usize, id: &AtomicString) -> Vec<usize> {
        self.document.ElementsByIdInTreeScope(*scope, &id.Utf8())
    }
    /// cpp: TreeScope::getElementById.
    pub fn GetElementById(&self, scope: &usize, id: &AtomicString) -> Option<usize> {
        self.document
            .FindElementByIdInTreeScope(*scope, &id.Utf8())
    }

    pub fn AttributeAtom(&self, value: &str) -> AtomicString {
        if let Some(atom) = self.element_data.borrow().attribute_atoms.get(value) {
            return atom.clone();
        }
        let atom = AtomicString::from_str(value);
        self.element_data
            .borrow_mut()
            .attribute_atoms
            .insert(value.to_owned(), atom.clone());
        atom
    }
    pub fn RememberSubjectFlags(&self, element: usize, flags: MatchFlags) {
        *self.subject_flags.borrow_mut().entry(element).or_default() |= flags;
    }
    // cpp: Element::AttributeOrClassBloomFilter (element.h:916-930).
    pub fn ElementSubjectFilter(&self, index: usize) -> u32 {
        let revision = self.document.SelectorFilterRevisions(index).0;
        if let Some((_, bits)) = NodeCacheGet(&self.element_data.borrow().subjects, index)
            .filter(|(key, _)| *key == revision)
        {
            return *bits;
        }
        let mut bits = 0;
        let quirks = self.InQuirksMode(&index);
        for atom in self.ClassNamesForElement(index).iter() {
            bits |= FilterForString(&if quirks {
                atom.ToAsciiLower()
            } else {
                atom.clone()
            });
        }
        for a in self.document.Node(index).AttributesWithoutUpdate() {
            let name = QualifiedName::new(
                AtomicString::from_str(&a.prefix),
                AtomicString::from_str(&a.local_name),
                AtomicString::from_str(&a.namespace_uri),
            );
            if !IsExcludedAttribute(
                &name,
                AttributesToExcludeHashesFor::kExcludeAllLazilySynchronizedAttributes,
            ) {
                bits |= FilterForAttribute(&name);
            }
        }
        NodeCacheInsert(
            &mut self.element_data.borrow_mut().subjects,
            index,
            (revision, bits),
        );
        bits
    }
    // cpp: Element::SubtreeBloomFilter.
    pub fn SubtreeBloomFilter(&self, index: &usize) -> u32 {
        let index = *index;
        // cpp: Element::UpdateSubtreeBloomFilterAfterInsert/ChildRemoval.
        // Blink retains these subtree facts and propagates attribute/child
        // changes through parents. The DOM supplies that affected path through
        // revisions, so clean branches keep their existing style-owned bloom.
        let revision = self.document.SelectorFilterRevisions(index).1;
        if let Some((_, bits)) = NodeCacheGet(&self.element_data.borrow().subtrees, index)
            .filter(|(key, _)| *key == revision)
        {
            return *bits;
        }
        let _trace = browser_tracing::span("style_match", "SelectorFilter.BuildSubtree");
        let mut bits = self.ElementSubjectFilter(index);
        for &child in self.document.Node(index).Children() {
            bits |= self.SubtreeBloomFilter(&child);
        }
        NodeCacheInsert(
            &mut self.element_data.borrow_mut().subtrees,
            index,
            (revision, bits),
        );
        bits
    }
    // cpp: SelectorFilter::PushAllParentsOf/PushAncestors/PushParent.
    pub fn SelectorFilterForElement(&self, element: usize) -> std::cell::Ref<'_, SelectorFilter> {
        let parent = self.document.ParentOrShadowHostElement(element);
        let filter = self.ancestor.borrow();
        // A valid parent stack also serves every sibling and each later
        // origin/pseudo pass of this element. DOM membership revisions reset
        // the owner before a new session, including ancestor attribute edits.
        if filter.ParentStackIsConsistent(parent) {
            return filter;
        }
        drop(filter);
        let mut parents = Vec::new();
        let mut parent = parent;
        while let Some(index) = parent {
            parents.push(index);
            parent = self.document.ParentOrShadowHostElement(index);
        }
        parents.reverse();
        let mut filter = self.ancestor.borrow_mut();
        let common = filter
            .Parents()
            .iter()
            .zip(&parents)
            .take_while(|(a, b)| a == b)
            .count();
        filter.PopToParentCount(common);
        for &index in &parents[common..] {
            let hashes = self.ElementIdentifierHashes(index);
            filter.PushParent(index, hashes.iter().copied());
        }
        drop(filter);
        // ElementRuleCollector borrows the resolver's resident SelectorFilter
        // in Blink. Keep that lifetime separate from mutable identifier caches;
        // no bitmap, parent stack or identifier-vector copy is made per pass.
        self.ancestor.borrow()
    }

    // cpp: ElementData::ClassNames. Blink retains the atomized class list.
    // Reuse the unchanged element's immutable owner across collectors and
    // RuleSetGroups. Typed attribute revisions revoke only that element's
    // retained facts.
    pub fn ClassNamesForElement(&self, index: usize) -> Rc<[AtomicString]> {
        let revision = self.document.SelectorFilterRevisions(index).0;
        if let Some((_, classes)) = NodeCacheGet(&self.element_data.borrow().classes, index)
            .filter(|(key, _)| *key == revision)
        {
            return classes.clone();
        }
        let mut names = self
            .FastGetAttribute(index, "class")
            .unwrap_or("")
            .split_ascii_whitespace()
            .peekable();
        let quirks = self.InQuirksMode(&index);
        let classes: Rc<[AtomicString]> = if names.peek().is_none() {
            self.element_data.borrow().empty_classes.clone()
        } else {
            names
                .map(AtomicString::from_str)
                .map(|name| if quirks { name.ToAsciiLower() } else { name })
                .collect::<Vec<_>>()
                .into()
        };
        NodeCacheInsert(
            &mut self.element_data.borrow_mut().classes,
            index,
            (revision, classes.clone()),
        );
        classes
    }

    // cpp: selector_filter.cc:48-73 CollectElementIdentifierHashes.
    fn ElementIdentifierHashes(&self, index: usize) -> Rc<Vec<u32>> {
        let revision = self.document.SelectorFilterRevisions(index).0;
        if let Some((_, hashes)) = NodeCacheGet(&self.element_data.borrow().identifiers, index)
            .filter(|(key, _)| *key == revision)
        {
            return hashes.clone();
        }
        let quirks = self.InQuirksMode(&index);
        let mut hashes = vec![self
            .ElementLocalName(&index)
            .Hash()
            .wrapping_mul(kTagNameSalt)];
        if self.HasID(&index) {
            hashes.push(
                self.IdForStyleResolution(&index)
                    .Hash()
                    .wrapping_mul(kIdSalt),
            );
        }
        for atom in self.ClassNamesForElement(index).iter() {
            let atom = if quirks {
                atom.ToAsciiLower()
            } else {
                atom.clone()
            };
            hashes.push(atom.Hash().wrapping_mul(kClassSalt));
        }
        for attribute in self.document.Node(index).AttributesWithoutUpdate() {
            let name = AtomicString::from_str(&attribute.local_name).ToAsciiLower();
            if !matches!(name.Utf8().as_str(), "id" | "class" | "style") {
                hashes.push(name.Hash().wrapping_mul(kAttributeSalt));
            }
        }
        let hashes = Rc::new(hashes);
        NodeCacheInsert(
            &mut self.element_data.borrow_mut().identifiers,
            index,
            (revision, hashes.clone()),
        );
        hashes
    }
    // cpp: CheckPseudoHasFastRejectFilter::AddElementIdentifierHashes.
    pub(crate) fn HasIdentifierHashes(&self, index: usize, hashes: &mut HashSet<u32>) {
        let quirks = self.InQuirksMode(&index);
        hashes.insert(self.ElementLocalName(&index).Hash().wrapping_mul(13));
        if self.FastGetAttribute(index, "id").is_some() {
            hashes.insert(self.IdForStyleResolution(&index).Hash().wrapping_mul(17));
        }
        if let Some(classes) = self.FastGetAttribute(index, "class") {
            for c in classes.split_ascii_whitespace() {
                let atom = AtomicString::from_str(c);
                hashes.insert(
                    if quirks { atom.ToAsciiLower() } else { atom }
                        .Hash()
                        .wrapping_mul(19),
                );
            }
        }
        for a in self.document.Node(index).AttributesWithoutUpdate() {
            hashes.insert(
                AtomicString::from_str(&a.local_name)
                    .ToAsciiLower()
                    .Hash()
                    .wrapping_mul(23),
            );
        }
    }

    // --- TreeScope -------------------------------------------------------
    /// cpp: TreeScope::RootNode().OwnerShadowHost() for a shadow root.
    pub fn TreeScopeShadowHost(&self, scope: &usize) -> Option<usize> {
        self.document.ShadowHost(*scope)
    }
    /// cpp: TreeScope::RootNode().IsShadowRoot().
    pub fn TreeScopeIsShadowRoot(&self, scope: &usize) -> bool {
        self.document.ShadowHost(*scope).is_some()
    }
    /// cpp: TreeScope::ParentTreeScope.
    pub fn ParentTreeScope(&self, scope: &usize) -> Option<usize> {
        self.document
            .ShadowHost(*scope)
            .map(|host| self.document.TreeScopeRoot(host))
    }
    /// cpp: Node::GetTreeScope.
    pub fn ElementTreeScope(&self, e: &usize) -> usize {
        self.TreeScopeRootNode(*e)
    }

    // --- Element traversal -------------------------------------------------
    /// cpp: Node::parentElement.
    pub fn ParentElement(&self, e: &usize) -> Option<usize> {
        self.document
            .Node(*e)
            .Parent()
            .and_then(|v| self.AsElement(v))
    }
    /// cpp: ElementTraversal::PreviousSibling.
    pub fn PreviousSibling(&self, e: &usize) -> Option<usize> {
        self.Sibling(*e, false, true)
    }
    /// cpp: ElementTraversal::NextSibling.
    pub fn NextSibling(&self, e: &usize) -> Option<usize> {
        self.Sibling(*e, true, true)
    }
    /// cpp: ElementTraversal::PreviousSibling(element, HasTagName(name)).
    pub fn PreviousSiblingWithTagName(&self, e: &usize, name: &QualifiedName) -> Option<usize> {
        let mut current = self.PreviousSibling(e);
        while let Some(v) = current {
            if self.ElementTagQName(&v) == *name {
                return Some(v);
            }
            current = self.PreviousSibling(&v);
        }
        None
    }
    /// cpp: ElementTraversal::NextSibling(element, HasTagName(name)).
    pub fn NextSiblingWithTagName(&self, e: &usize, name: &QualifiedName) -> Option<usize> {
        let mut current = self.NextSibling(e);
        while let Some(v) = current {
            if self.ElementTagQName(&v) == *name {
                return Some(v);
            }
            current = self.NextSibling(&v);
        }
        None
    }
    /// cpp: Element::ParentElementOrShadowRoot.
    pub fn ParentElementOrShadowRoot(&self, e: &usize) -> Option<usize> {
        self.document.Node(*e).Parent().filter(|&p| {
            self.document.Node(p).Type() == DOMNodeType::kElement
                || self.document.ShadowHost(p).is_some()
        })
    }
    /// cpp: Element::ParentElementOrDocumentFragment.
    pub fn ParentElementOrDocumentFragment(&self, e: &usize) -> Option<usize> {
        self.document.Node(*e).Parent().filter(|&p| {
            matches!(
                self.document.Node(p).Type(),
                DOMNodeType::kElement | DOMNodeType::kDocumentFragment
            )
        })
    }
    /// cpp: ContainerNode::IsFinishedParsingChildren. The persistent DOM
    /// attaches complete subtrees, so every container has finished parsing.
    pub fn IsFinishedParsingChildren(&self, _n: &usize) -> bool {
        true
    }
    /// cpp: Document::documentElement.
    pub fn DocumentElement(&self, _e: &usize) -> Option<usize> {
        self.FirstChildElement(&self.document.Root())
    }

    // --- Element facts -----------------------------------------------------
    /// cpp: Document::InQuirksMode.
    pub fn InQuirksMode(&self, _e: &usize) -> bool {
        self.document.GetCompatibilityMode() == CompatibilityMode::kQuirks
    }
    /// cpp: Element::IsLink (node.h:652) via HTMLAnchorElement/link href.
    pub fn IsLink(&self, e: &usize) -> bool {
        matches!(self.document.Node(*e).Name(), "a" | "area" | "link")
            && self.FastGetAttribute(*e, "href").is_some()
    }
    /// cpp: Node::IsPseudoElement.
    pub fn IsPseudoElement(&self, e: &usize) -> bool {
        self.document.PseudoElementFacts(*e).is_some()
    }
    /// cpp: Node::IsScrollButtonPseudoElement.
    pub fn IsScrollButtonPseudoElement(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: IsScrollButtonPseudoElement")
    }
    /// cpp: Element::ParentComputedStyle.
    pub fn ParentComputedStyle(
        &self,
        _e: &usize,
    ) -> Option<foundation::Persistent<layout_style::style::computed_style::ComputedStyle>> {
        panic!("Chromium DOM/runtime collaborator pending: ParentComputedStyle")
    }
    /// cpp: ScrollButtonPseudoElement::PseudoIdFromArgument.
    pub fn ScrollButtonPseudoIdFromArgument(
        &self,
        _argument: &AtomicString,
        _style: &layout_style::style::computed_style::ComputedStyle,
    ) -> layout_style::style::computed_style_constants::PseudoId {
        panic!("Chromium DOM/runtime collaborator pending: ScrollButtonPseudoIdFromArgument")
    }
    /// cpp: Element::GetPseudoIdForStyling.
    pub fn ElementPseudoIdForStyling(
        &self,
        e: &usize,
    ) -> layout_style::style::computed_style_constants::PseudoId {
        self.document.PseudoElementFacts(*e).map_or(
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdNone,
            |facts| facts.pseudo_id,
        )
    }
    /// cpp: PseudoElement::GetPseudoArgument.
    pub fn ElementPseudoArgument(&self, _e: &usize) -> AtomicString {
        panic!("Chromium DOM/runtime collaborator pending: ElementPseudoArgument")
    }
    /// cpp: ViewTransitionPseudoElementBase::GetViewTransitionClassList.
    pub fn ElementViewTransitionClasses(&self, _e: &usize) -> Vec<AtomicString> {
        panic!("Chromium DOM/runtime collaborator pending: ElementViewTransitionClasses")
    }
    // Element::SynchronizeAttributeHinted, the AtomicString overload (core/dom/element.cc:13522-13549
    // at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): a CSSOM write leaves only
    // the style attribute lazily dirty; [style] matching projects it before
    // AttributesWithoutUpdate is read. Every other attribute is committed
    // synchronously by PersistentDocument::SetAttribute.
    pub fn SynchronizeAttribute(&self, e: &usize, name: &AtomicString) {
        let node = self.document.Node(*e);
        if node.StyleAttributeIsDirty() && name.Utf8().eq_ignore_ascii_case("style") {
            node.SynchronizeAttribute("style");
        }
    }
    /// cpp: Element::CouldHaveAttribute (attribute bloom filter).
    pub fn CouldHaveAttribute(&self, e: &usize, name: &QualifiedName) -> bool {
        let html_element = self.IsHTMLElement(e);
        let html_document = self.IsInHTMLDocument(e);
        self.document
            .Node(*e)
            .AttributesWithoutUpdate()
            .iter()
            .any(|attribute| {
                AttributeMatches(attribute, name, false)
                    || (!html_element && html_document && AttributeMatches(attribute, name, true))
            })
    }
    /// cpp: Node::IsHTMLElement.
    pub fn IsHTMLElement(&self, e: &usize) -> bool {
        self.document.Node(*e).Namespace() == DOMNamespace::kHTML
    }
    /// cpp: Node::IsInHTMLDocument / Document::IsHTMLDocument.
    pub fn IsInHTMLDocument(&self, e: &usize) -> bool {
        self.document.IsInHTMLDocument(*e)
    }
    /// cpp: Element::AttributesWithoutUpdate.
    pub fn AttributesWithoutUpdate(&self, e: &usize) -> &'d [DOMAttribute] {
        self.document.Node(*e).AttributesWithoutUpdate()
    }
    /// cpp: Attribute::Value, atomized as ElementData stores it.
    pub fn AttributeValue(&self, a: &DOMAttribute) -> AtomicString {
        self.AttributeAtom(&a.value)
    }
    /// cpp: Element::CouldHaveClass / ElementData::ClassNames().Contains.
    pub fn ClassNamesContain(&self, e: &usize, class: &AtomicString) -> bool {
        let classes = self.ClassNamesForElement(*e);
        let quirks = self.InQuirksMode(e);
        classes.iter().any(|candidate| {
            if quirks {
                candidate.EqualsUtf8IgnoringAsciiCase(&class.Utf8())
            } else {
                candidate == class
            }
        })
    }
    /// cpp: Element::CouldHaveClass. The persistent DOM answers exactly.
    pub fn CouldHaveClass(&self, e: &usize, class: &AtomicString) -> bool {
        self.ClassNamesContain(e, class)
    }
    /// cpp: Element::HasClass.
    pub fn HasClass(&self, e: &usize) -> bool {
        !self.ClassNamesForElement(*e).is_empty()
    }
    /// cpp: Element::HasID.
    pub fn HasID(&self, e: &usize) -> bool {
        self.FastGetAttribute(*e, "id")
            .is_some_and(|v| !v.is_empty())
    }
    /// cpp: Element::IdForStyleResolution.
    pub fn IdForStyleResolution(&self, e: &usize) -> AtomicString {
        let revision = self.document.SelectorFilterRevisions(*e).0;
        if let Some((_, value)) = NodeCacheGet(&self.element_data.borrow().id_atoms, *e)
            .filter(|(key, _)| *key == revision)
        {
            return value.clone();
        }
        let value = self
            .FastGetAttribute(*e, "id")
            .filter(|v| !v.is_empty())
            .map(|v| {
                let a = AtomicString::from_str(v);
                if self.InQuirksMode(e) {
                    a.ToAsciiLower()
                } else {
                    a
                }
            })
            .unwrap_or_default();
        NodeCacheInsert(
            &mut self.element_data.borrow_mut().id_atoms,
            *e,
            (revision, value.clone()),
        );
        value
    }
    /// The IsA<T>(element) / DynamicTo<T> checks SelectorChecker performs.
    pub fn ElementIs(&self, e: &usize, class: ElementClass) -> bool {
        let node = self.document.Node(*e);
        let name = node.Name();
        use ElementClass::*;
        match class {
            Option => node.IsHTMLElement("option"),
            Input => node.IsHTMLElement("input"),
            Select => node.IsHTMLElement("select"),
            SVG => node.Namespace() == DOMNamespace::kSVG,
            Image => node.IsHTMLElement("img"),
            TextControl => node.IsHTMLElement("textarea") || self.IsTextField(e),
            Form => node.IsHTMLElement("form"),
            HTMLElement => node.Namespace() == DOMNamespace::kHTML,
            FormControl | FormControlWithState => {
                node.Namespace() == DOMNamespace::kHTML
                    && matches!(
                        name,
                        "button"
                            | "fieldset"
                            | "input"
                            | "object"
                            | "output"
                            | "select"
                            | "textarea"
                            | "option"
                            | "optgroup"
                    )
            }
            Anchor => matches!(name, "a" | "area"),
            Dialog => node.IsHTMLElement("dialog"),
            Details => node.IsHTMLElement("details"),
            Media => matches!(name, "audio" | "video"),
            Video => node.IsHTMLElement("video"),
            Slot => node.IsHTMLElement("slot"),
            VTT => self.document.IsVTTElement(*e),
            MenuItem => node.IsHTMLElement("menuitem"),
            // IsA<ScrollMarkerPseudoElement>: the ::scroll-marker pseudo
            // element node (scroll_marker_pseudo_element.h).
            ScrollMarker => self
                .document
                .PseudoElementFacts(*e)
                .is_some_and(|facts| {
                    facts.pseudo_id
                        == layout_style::style::computed_style_constants::PseudoId::kPseudoIdScrollMarker
                }),
            // HTMLMenuOwnerElement / HTMLMenuListElement / HTMLMenuBarElement
            // and the capability (permission) elements are created only
            // behind runtime features that are off by default
            // (html_element_factory / runtime_enabled_features.json5); with
            // no such element class in the DOM, IsA<> is false.
            MenuOwner | MenuList | MenuBar | Capability => false,
        }
    }
    /// The Element/ElementRareData style flag setters
    /// (SetChildrenOrSiblingsAffectedByHover, SetAffectedBySubjectHas, ...).
    pub fn SetElementFlag(&self, e: &usize, flag: ElementInvalidationFlag) {
        let mut all = self.element_flags.borrow_mut();
        let flags = all.entry(*e).or_default();
        if !flags.contains(&flag) {
            flags.push(flag);
        }
    }
    /// The ContainerNode style flag setters
    /// (SetChildrenAffectedByFirstChildRules, ...).
    pub fn SetContainerFlag(&self, n: &usize, flag: ContainerInvalidationFlag) {
        let mut all = self.container_flags.borrow_mut();
        let flags = all.entry(*n).or_default();
        if !flags.contains(&flag) {
            flags.push(flag);
        }
    }
    /// cpp: ContainerNode::SetChildrenAffectedByDirectAdjacentRules.
    pub fn SetChildrenAffectedByDirectAdjacentRules(&self, node: &usize) {
        self.SetContainerFlag(
            node,
            ContainerInvalidationFlag::ChildrenAffectedByDirectAdjacentRules,
        );
    }
    /// cpp: ContainerNode::SetChildrenAffectedByIndirectAdjacentRules.
    pub fn SetChildrenAffectedByIndirectAdjacentRules(&self, node: &usize) {
        self.SetContainerFlag(
            node,
            ContainerInvalidationFlag::ChildrenAffectedByIndirectAdjacentRules,
        );
    }
    /// cpp: Element::SetSiblingsAffectedByHasFlags.
    pub fn SetSiblingsAffectedByHasFlags(&self, e: &usize, flags: u8) {
        *self.sibling_has_flags.borrow_mut().entry(*e).or_default() |= flags;
    }
    /// cpp: Element::AffectedByMultipleHas.
    pub fn AffectedByMultipleHas(&self, e: &usize) -> bool {
        self.element_flags
            .borrow()
            .get(e)
            .is_some_and(|v| v.contains(&ElementInvalidationFlag::AffectedByMultipleHas))
    }
    /// The RuntimeEnabledFeatures SelectorChecker consults.
    pub fn FeatureEnabled(&self, _e: &usize, feature: SelectorRuntimeFeature) -> bool {
        match feature {
            SelectorRuntimeFeature::CSSLangExtendedRanges => true,
            SelectorRuntimeFeature::CustomizableCombobox => {
                self.document.SelectSourceFeatures().customizable_combobox
            }
            SelectorRuntimeFeature::FilterableSelect => {
                self.document.SelectSourceFeatures().filterable_select
            }
            _ => panic!(
                "runtime feature not admitted by capability preflight: {:?}",
                feature
            ),
        }
    }
    /// cpp: Element::localName.
    pub fn ElementLocalName(&self, e: &usize) -> AtomicString {
        if let Some(value) = NodeCacheGet(&self.element_data.borrow().local_name_atoms, *e) {
            return value.clone();
        }
        let value = AtomicString::from_str(self.document.Node(*e).Name());
        NodeCacheInsert(
            &mut self.element_data.borrow_mut().local_name_atoms,
            *e,
            value.clone(),
        );
        value
    }
    /// cpp: Element::namespaceURI.
    pub fn ElementNamespaceURI(&self, e: &usize) -> AtomicString {
        NamespaceURI(self.document.Node(*e).Namespace())
    }
    /// cpp: Element::TagQName.
    pub fn ElementTagQName(&self, e: &usize) -> QualifiedName {
        QualifiedName::new(
            AtomicString::default(),
            self.ElementLocalName(e),
            self.ElementNamespaceURI(e),
        )
    }
    /// cpp: LocalFrame::GetPage()->GetFocusController().IsFocused() && IsActive().
    pub fn FrameFocusedAndActive(&self, _e: &usize) -> Option<bool> {
        Some(self.frame_active)
    }
    /// cpp: HTMLMenuOwnerElement::ItemList.
    pub fn MenuOwnerItems(&self, _e: &usize) -> Vec<usize> {
        panic!("Chromium DOM/runtime collaborator pending: MenuOwnerItems")
    }
    /// cpp: ShadowRoot::IsUserAgent for the element's own shadow root.
    pub fn ShadowRootIsUserAgent(&self, e: &usize) -> bool {
        self.document
            .ShadowRoot(*e)
            .and_then(|root| self.document.ShadowRootMode(root))
            == Some(DOMShadowRootMode::kUserAgent)
    }
    /// cpp: Element::ContainingShadowRoot()->IsUserAgent().
    pub fn ContainingShadowRootIsUserAgent(&self, e: &usize) -> Option<bool> {
        self.document
            .ContainingShadowRoot(*e)
            .and_then(|root| self.document.ShadowRootMode(root))
            .map(|mode| mode == DOMShadowRootMode::kUserAgent)
    }
    /// cpp: Element::ShadowPseudoId.
    pub fn ShadowPseudoId(&self, e: &usize) -> AtomicString {
        self.document
            .ShadowPseudoId(*e)
            .map(AtomicString::from_str)
            .unwrap_or_default()
    }
    /// cpp: InspectorCSSAgent::ForcePseudoState via probe::ForcePseudoState.
    pub fn ProbeForcePseudoState(&self, e: &usize, pseudo: PseudoType) -> bool {
        self.forced
            .get(&self.document.Node(*e).Id())
            .is_some_and(|v| v.contains(&pseudo))
    }
    /// cpp: CSSSelector navigation location matching (`:link-to()`).
    pub fn NavigationLocationMatches(
        &self,
        _location: &crate::css_selector::NavigationLocation,
        _e: &usize,
    ) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: NavigationLocationMatches")
    }
    /// cpp: Element::InterestInvoker.
    pub fn InterestInvoker(&self, _e: &usize) -> Option<usize> {
        panic!("Chromium DOM/runtime collaborator pending: InterestInvoker")
    }
    /// cpp: ScrollMarkerGroupData::Selected.
    pub fn ScrollMarkerSelected(&self, _e: &usize) -> Option<usize> {
        panic!("Chromium DOM/runtime collaborator pending: ScrollMarkerSelected")
    }
    /// cpp: Element::GetScrollMarkerGroupData.
    pub fn HasScrollMarkerGroupData(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: HasScrollMarkerGroupData")
    }
    /// cpp: LayoutTreeBuilderTraversal::ComparePreorderTreePosition.
    pub fn CompareLayoutPreorder(&self, _a: &usize, _b: &usize) -> i32 {
        panic!("Chromium DOM/runtime collaborator pending: CompareLayoutPreorder")
    }
    /// cpp: Document::GetNavigationSourceElement.
    pub fn NavigationSourceElement(&self, _e: &usize) -> Option<usize> {
        panic!("Chromium DOM/runtime collaborator pending: NavigationSourceElement")
    }
    /// cpp: Element::ComputeInheritedLanguage.
    pub fn ComputeInheritedLanguage(&self, e: &usize) -> AtomicString {
        let mut current = Some(*e);
        while let Some(v) = current {
            if let Some(lang) = self.FastGetAttribute(v, "lang") {
                return AtomicString::from_str(lang);
            }
            current = self.document.Node(v).Parent();
        }
        AtomicString::default()
    }
    /// cpp: Document::GetSlotAssignmentEngine().HasPendingSlotAssignmentRecalc.
    pub fn SlotAssignmentDirty(&self, e: &usize) -> bool {
        self.slot_assignment_dirty
            .contains(&self.document.Node(*e).Id())
    }
    /// cpp: SlotAssignmentEngine::RecalcSlotAssignments.
    pub fn RecalcSlotAssignments(&self, _e: &usize) {
        panic!("Chromium DOM/runtime collaborator pending: RecalcSlotAssignments")
    }
    /// cpp: Element::CachedDirectionality() == TextDirection::kRtl.
    pub fn CachedDirectionIsRtl(&self, e: &usize) -> bool {
        self.document.CachedDirectionality(*e) == foundation::TextDirection::kRtl
    }
    /// cpp: HTMLElement::GetPopoverData()->invoker().
    pub fn PopoverInvoker(&self, _e: &usize) -> Option<usize> {
        panic!("Chromium DOM/runtime collaborator pending: PopoverInvoker")
    }
    /// cpp: HTMLMenuItemElement::OwningMenuElement.
    pub fn OwningMenuElement(&self, _e: &usize) -> Option<usize> {
        panic!("Chromium DOM/runtime collaborator pending: OwningMenuElement")
    }
    /// cpp: ElementInternals::HasState.
    pub fn InternalsHasState(&self, e: &usize, state: &AtomicString) -> bool {
        self.document
            .ElementInternalsHasState(*e, &state.to_string())
    }
    /// cpp: Element::GetPseudoElement.
    pub fn GetPseudoElement(
        &self,
        e: &usize,
        pseudo: layout_style::style::computed_style_constants::PseudoId,
    ) -> Option<usize> {
        let shadow_id = match pseudo {
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdPlaceholder => {
                "-webkit-input-placeholder"
            }
            _ => return None,
        };
        self.document.UAShadowPseudoElement(*e, shadow_id)
    }
    /// cpp: Document::FocusedElement.
    pub fn FocusedElement(&self, _e: &usize) -> Option<usize> {
        self.interaction
            .focused_element
            .and_then(|focused| focused.Index(self.document))
            .and_then(|v| self.AsElement(v))
    }
    /// cpp: Document::GetFocusOptions()->focusVisible().
    pub fn FocusVisibleOption(&self, _e: &usize) -> Option<bool> {
        self.document
            .GetFocusOptions()
            .and_then(|options| options.focus_visible)
    }
    /// cpp: Document::InPseudoHasChecking.
    pub fn InPseudoHasChecking(&self, _e: &usize) -> bool {
        self.has_depth.get() > 0
    }
    // cpp: CheckPseudoHasCacheScope constructor/destructor (Document::
    // in_pseudo_has_checking_ is the selector-checking depth).
    pub(crate) fn EnterPseudoHasChecking(&self) {
        self.has_depth.set(self.has_depth.get() + 1);
    }
    pub(crate) fn ExitPseudoHasChecking(&self) {
        self.has_depth.set(self.has_depth.get() - 1);
    }
    /// cpp: HTMLOptionElement::SpatialNavigationFocused
    /// (html_option_element.cc:670-674).
    pub fn SpatialNavigationFocused(&self, e: &usize) -> bool {
        // The association belongs to DOM; focus is the immutable input
        // supplied by the interaction owner.
        let Some(select) = self.document.OptionOwnerSelect(*e) else {
            return false;
        };
        if !self.document.IsElementFocused(select) {
            return false;
        }
        // cpp: SelectType::SpatialNavigationFocusedOption (select_type.cc:
        // 2145-2147) returns null for menu lists. ListBoxSelectType's disabled
        // branch (1673-1675) also returns null. Only admitted policies reach
        // this matcher; an enabled request fails before constructing one.
        if self.document.SelectUsesMenuList(select) {
            return false;
        }
        match self.spatial_navigation_policy {
            SpatialNavigationPolicy::Disabled => false,
        }
    }
    /// cpp: HTMLMenuItemElement::IsSubmenuOpen.
    pub fn IsSubmenuOpen(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: IsSubmenuOpen")
    }
    /// cpp: SVGElement::IsResourceTarget.
    pub fn IsResourceTarget(&self, e: &usize) -> bool {
        self.ElementIs(e, ElementClass::SVG)
            && self.FastGetAttribute(*e, "id").is_some_and(|v| !v.is_empty())
            && self.ProbeForcePseudoState(e, PseudoType::kPseudoTarget)
    }
    /// cpp: HTMLImageElement::CachedImage()->IsAnimated().
    pub fn CachedImageIsAnimated(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: CachedImageIsAnimated")
    }
    /// cpp: HTMLFormElement::MatchesToolFormActive.
    pub fn MatchesToolFormActive(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: MatchesToolFormActive")
    }
    /// cpp: HTMLElement::IsUnboundedElementActive reads a dedicated element
    /// flag, never the mouse :active state. The unbounded-surface API is not
    /// exposed by this host, so no representable element can set that flag.
    pub fn IsUnboundedElementActive(&self, _e: &usize) -> bool {
        false
    }
    /// cpp: HTMLFormControlElement::MatchesToolSubmitActive.
    pub fn MatchesToolSubmitActive(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: MatchesToolSubmitActive")
    }
    /// cpp: Element::HasInterest.
    pub fn HasInterest(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: HasInterest")
    }
    /// cpp: HTMLSlotElement::HasAssignedNodesNoRecalc (flattened).
    pub fn HasFlattenedAssignedNodes(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: HasFlattenedAssignedNodes")
    }
    /// cpp: Document::IsMediaDocument. kPseudoFullPageMedia asks the owning
    /// Document class, not the element. PersistentDocument currently
    /// represents HTML/XML/SVG document trees; the media-document parser and
    /// its generated full-page media wrapper are not exposed by the DOM input
    /// boundary. Consequently every representable document answers false.
    pub fn IsMediaDocument(&self, _e: &usize) -> bool {
        false
    }
    /// cpp: Element::MatchesReadOnlyPseudoClass.
    pub fn MatchesReadOnly(&self, e: &usize) -> bool {
        !self.MatchesReadWrite(e)
    }
    /// cpp: Element::MatchesReadWritePseudoClass.
    pub fn MatchesReadWrite(&self, e: &usize) -> bool {
        if self
            .document
            .InputType(*e)
            .is_some_and(|input_type| input_type.SupportsReadOnly())
            || self.document.Node(*e).IsHTMLElement("textarea")
        {
            !self.document.MatchesDisabledPseudoClass(*e)
                && self.FastGetAttribute(*e, "readonly").is_none()
        } else {
            let mut current = Some(*e);
            while let Some(v) = current {
                if let Some(value) = self.FastGetAttribute(v, "contenteditable") {
                    return value.is_empty()
                        || value.eq_ignore_ascii_case("true")
                        || value.eq_ignore_ascii_case("plaintext-only");
                }
                current = self.document.Node(v).Parent();
            }
            false
        }
    }
    /// cpp: ScrollMarkerPseudoElement::IsSelected.
    pub fn ScrollMarkerIsSelected(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: ScrollMarkerIsSelected")
    }
    /// cpp: HTMLInputElement::IsTextField.
    pub fn IsTextField(&self, e: &usize) -> bool {
        self.document
            .InputType(*e)
            .is_some_and(|input_type| input_type.IsTextFieldInputType())
    }
    /// cpp: HTMLElement::MatchesOverscrollOpen.
    pub fn MatchesOverscrollOpen(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: MatchesOverscrollOpen")
    }
    /// cpp: Element::FastHasAttribute(html_names::kOpenAttr).
    pub fn HasOpenAttribute(&self, e: &usize) -> bool {
        self.FastGetAttribute(*e, "open").is_some()
    }
    /// cpp: HTMLInputElement::IsPickerVisible.
    pub fn IsPickerVisible(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: IsPickerVisible")
    }
    /// cpp: HTMLCapabilityElement::Granted.
    pub fn Granted(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: Granted")
    }
    /// cpp: PictureInPictureController::IsElementInPictureInPicture.
    pub fn IsPictureInPicture(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: IsPictureInPicture")
    }
    /// cpp: HTMLVideoElement::IsPersistent.
    pub fn VideoPersistent(&self, _e: &usize) -> bool {
        false
    }
    /// cpp: Element::ContainsPersistentVideo.
    pub fn ContainsPersistentVideo(&self, _e: &usize) -> bool {
        false
    }
    /// cpp: Document::IsXrOverlay.
    pub fn IsXrOverlay(&self, _e: &usize) -> bool {
        false
    }
    /// cpp: Fullscreen::IsFullscreenElement.
    pub fn IsFullscreenElement(&self, e: &usize) -> bool {
        self.document.FullscreenElement() == Some(*e)
    }
    /// cpp: Element::IsInRange.
    pub fn IsInRange(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: IsInRange")
    }
    /// cpp: Element::IsOutOfRange.
    pub fn IsOutOfRange(&self, _e: &usize) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: IsOutOfRange")
    }
    /// cpp: Element::IsDefined (element.h:1203-1209): an element whose
    /// custom element state is "uncustomized" or "custom" is defined.
    pub fn IsDefined(&self, e: &usize) -> bool {
        use dom::custom_elements::CustomElementState;
        matches!(
            self.document.CustomElementState(*e),
            CustomElementState::Uncustomized | CustomElementState::Custom
        )
    }
    /// cpp: Element::GetComputedStyle.
    pub fn GetComputedStyle(
        &self,
        _e: &usize,
    ) -> Option<foundation::Persistent<layout_style::style::computed_style::ComputedStyle>> {
        panic!("Chromium DOM/runtime collaborator pending: GetComputedStyle")
    }
    /// cpp: ComputedStyle::HasEffectiveAppearance.
    pub fn HasEffectiveAppearance(
        &self,
        _style: &layout_style::style::computed_style::ComputedStyle,
    ) -> bool {
        panic!("Chromium DOM/runtime collaborator pending: HasEffectiveAppearance")
    }
    /// cpp: Page::GetFocusController().IsActive().
    pub fn PageIsActive(&self, _e: &usize) -> bool {
        self.page_active
    }
    /// cpp: HTMLFormControlElement::GetAutofillState() == kAutofilled.
    pub fn IsAutofilled(&self, e: &usize) -> bool {
        self.document.AutofillState(*e) == DOMAutofillState::kAutofilled
    }
    /// cpp: HTMLFormControlElement::IsPreviewed.
    pub fn IsPreviewed(&self, e: &usize) -> bool {
        self.document.AutofillState(*e) == DOMAutofillState::kPreviewed
    }
    // Source: Element::MayTriggerVirtualKeyboard (element.cc:11545-11547),
    // HTMLFormControlElement::MayTriggerVirtualKeyboard, text_field_input_type.cc:146,
    // base_temporal_input_type.cc:213, html_select_element.cc:493-495.
    pub fn MayTriggerVirtualKeyboard(&self, e: &usize) -> bool {
        if let Some(input) = self.document.InputType(*e) {
            return input.IsTextFieldInputType()
                || matches!(
                    input,
                    DOMInputType::kDate
                        | DOMInputType::kDateTimeLocal
                        | DOMInputType::kMonth
                        | DOMInputType::kTime
                        | DOMInputType::kWeek
                );
        }
        let node = self.document.Node(*e);
        if node.IsHTMLElement("textarea") {
            return true;
        }
        if node.IsHTMLElement("select") {
            return !self
                .document
                .ResolvedStyleFor(*e)
                .and_then(|style| style.ComputedStyle())
                .is_some_and(|style| style.HasBaseAppearance());
        }
        if node.Namespace() == DOMNamespace::kHTML
            && matches!(node.Name(), "button" | "fieldset" | "output")
        {
            return false;
        }
        dom_values::editable::IsEditable(
            &dom::persistent_document::DOMEditableFacts(self.document),
            node.Id(),
            dom_values::editable::EditableFeatures::default(),
        )
    }
    /// cpp: Document::LastFocusType() == mojom::blink::FocusType::kMouse.
    pub fn LastFocusTypeIsMouse(&self, _e: &usize) -> bool {
        self.document.LastFocusType() == dom_values::FocusType::kMouse
    }
}

// cpp: SelectorChecker::Match entry points used by ElementRuleCollector and
// the Document's querySelector cache.
impl<'d> SelectorDocument<'d> {
    fn SubjectMayMatch(&self, index: usize, selector: CSSSelectorComplex<'_>) -> bool {
        for simple in selector.SimpleSelectors() {
            let matches = match simple.Match() {
                MatchType::kId => {
                    self.HasID(&index) && self.IdForStyleResolution(&index) == *simple.Value()
                }
                MatchType::kClass => self.ClassNamesContain(&index, &simple.Value()),
                MatchType::kTag => {
                    // cpp: selector_checker.cc:1561-1573.  Parsed HTML type
                    // selectors normally carry the wildcard namespace; a
                    // strict QualifiedName comparison would reject every one
                    // of them before SelectorChecker sees it (including the
                    // UA `head`, `style`, `script`, and `title` rules).
                    let name = simple.TagQName();
                    let local = self.ElementLocalName(&index);
                    let local_matches = name.LocalName() == &local
                        || (!self.IsHTMLElement(&index)
                            && self.IsInHTMLDocument(&index)
                            && local.EqualsUtf8IgnoringAsciiCase(&name.LocalName().Utf8()));
                    local_matches
                        && (name.NamespaceURI() == &AtomicString::from_str("*")
                            || name.NamespaceURI() == &self.ElementNamespaceURI(&index))
                }
                _ => true,
            };
            if !matches {
                return false;
            }
            if simple.Relation() != RelationType::kSubSelector {
                break;
            }
        }
        true
    }

    fn AncestorsMayMatch(&self, index: usize, selector: CSSSelectorComplex<'_>) -> bool {
        // cpp: ElementRuleCollector::CollectMatchingRules. Compatibility
        // declarations still use the translated SelectorChecker, so they need
        // the same ancestor rejection before it records dependency flags.
        // Without it, testing an impossible .class:hover ancestor can mark
        // html/body as hover dependencies before the class check fails.
        if self.document.GetCompatibilityMode() == CompatibilityMode::kQuirks {
            return true;
        }
        let filter = self.SelectorFilterForElement(index);
        if !filter.ParentStackIsConsistent(self.document.FlatTreeParentElement(index)) {
            return true;
        }
        let mut hashes = Vec::new();
        let mut subject = 0;
        crate::selector_filter::CollectIdentifierHashes(
            selector,
            None::<&StyleScope>,
            &mut hashes,
            &mut subject,
        );
        !filter.FastRejectSelector(&hashes)
    }

    /// Matches one retained complex selector from a translated `RuleData`.
    ///
    /// ElementRuleCollector operates on the selector selected by
    /// `RuleData::SelectorIndex`, rather than the complete selector list owned
    /// by the style rule, without serializing or reparsing the selector.
    pub fn MatchesCompiledComplex(
        self: &Rc<Self>,
        index: usize,
        selector: CSSSelectorComplex<'_>,
    ) -> bool {
        if !self.SubjectMayMatch(index, selector) {
            return false;
        }
        let checker = SelectorChecker::new(self.clone(), Mode::kResolvingStyle);
        let mut context = SelectorCheckingContext::new(index);
        context.selector = Some(selector);
        context.tree_scope = Some(self.ElementTreeScope(&index));
        checker.Match(&context, &mut MatchResult::default())
    }

    pub fn MatchingCompiledSpecificity(
        self: &Rc<Self>,
        index: usize,
        list: &CSSSelectorList,
    ) -> Option<u32> {
        let checker = SelectorChecker::new(self.clone(), Mode::kResolvingStyle);
        let mut best = None;
        for selector in list.ComplexSelectors() {
            if !self.SubjectMayMatch(index, selector) || !self.AncestorsMayMatch(index, selector) {
                continue;
            }
            let mut context = SelectorCheckingContext::new(index);
            context.selector = Some(selector);
            context.tree_scope = Some(self.ElementTreeScope(&index));
            let mut result = MatchResult::default();
            if checker.Match(&context, &mut result) {
                best = Some(best.map_or(selector.Specificity(), |specificity: u32| {
                    specificity.max(selector.Specificity())
                }));
            }
        }
        best
    }
}

/// The engine-owned selector state of one Document (see the module comment).
pub struct SelectorDocumentState {
    container_flags: ContainerFlags,
    element_flags: ElementFlags,
    subject_flags: Rc<RefCell<HashMap<usize, MatchFlags>>>,
    sibling_has_flags: Rc<RefCell<HashMap<usize, u8>>>,
    filter_owner: Option<(dom::Node, u64, CompatibilityMode)>,
    element_data: Rc<RefCell<ElementDataCache>>,
    // cpp: Document::GetSelectorQueryCache.
    cache: SelectorQueryCache,
    owner: Option<(dom::Node, CompatibilityMode)>,
    pub interaction: UserInteractionState,
    pub spatial_navigation_policy: SpatialNavigationPolicy,
    pub forced_pseudo_states: HashMap<u64, Vec<PseudoType>>,
    pub frame_focused_and_active: bool,
    /// FocusController::IsActive is separate from focused-frame selection.
    pub page_is_active: bool,
    pub slot_assignment_dirty: HashSet<u64>,
}
impl Default for SelectorDocumentState {
    fn default() -> Self {
        Self {
            container_flags: Default::default(),
            element_flags: Default::default(),
            subject_flags: Default::default(),
            sibling_has_flags: Default::default(),
            filter_owner: None,
            element_data: Default::default(),
            cache: SelectorQueryCache::default(),
            owner: None,
            interaction: Default::default(),
            spatial_navigation_policy: Default::default(),
            forced_pseudo_states: HashMap::new(),
            frame_focused_and_active: true,
            page_is_active: true,
            slot_assignment_dirty: HashSet::new(),
        }
    }
}
impl SelectorDocumentState {
    /// Discard the scoped style resolver's invalidation registrations without
    /// replacing the detached Document's query cache.
    pub fn ClearStyleInvalidationFlags(&self) {
        self.container_flags.borrow_mut().clear();
        self.element_flags.borrow_mut().clear();
        self.subject_flags.borrow_mut().clear();
        self.sibling_has_flags.borrow_mut().clear();
    }
    /// Binds the live `document` for one lifecycle pass.
    pub fn BindDocument<'d>(&mut self, document: &'d Document) -> Rc<SelectorDocument<'d>> {
        let owner = (document.RootHandle(), document.GetCompatibilityMode());
        if self.owner.map(|previous| previous.0) != Some(owner.0) {
            self.container_flags = Default::default();
            self.element_flags = Default::default();
            self.subject_flags = Default::default();
            self.sibling_has_flags = Default::default();
        }
        if self.owner != Some(owner) {
            self.owner = Some(owner);
            self.cache.Invalidate();
        }
        // Local attributes and affected ancestor paths carry their own
        // revisions. Replace the complete owner only for document/mode changes,
        // unknown NodeMut edits or exhausted revisions, never ordinary input.
        let filter_owner = document
            .SelectorFilterKey()
            .map(|(owner, generation)| (owner, generation, document.GetCompatibilityMode()));
        if filter_owner.is_none() || self.filter_owner != filter_owner {
            self.element_data = Default::default();
            self.filter_owner = filter_owner;
        }
        // Parent-stack membership is distinct from local element facts.
        // Reset its aggregate on mutations while retaining unaffected cached
        // attributes and subtree blooms. Passes borrow immutable DOM state.
        let membership = document.CollectionMembershipKey();
        {
            let mut data = self.element_data.borrow_mut();
            if membership.is_none() || data.ancestor_revision != membership {
                *data.ancestor.borrow_mut() = Default::default();
                data.ancestor_revision = membership;
            }
        }
        let ancestor = self.element_data.borrow().ancestor.clone();
        Rc::new(SelectorDocument {
            document,
            ancestor,
            element_data: self.element_data.clone(),
            interaction: self.interaction,
            spatial_navigation_policy: self.spatial_navigation_policy,
            forced: self.forced_pseudo_states.clone(),
            frame_active: self.frame_focused_and_active,
            page_active: self.page_is_active,
            slot_assignment_dirty: self.slot_assignment_dirty.clone(),
            has_depth: Cell::new(0),
            element_flags: self.element_flags.clone(),
            subject_flags: self.subject_flags.clone(),
            sibling_has_flags: self.sibling_has_flags.clone(),
            container_flags: self.container_flags.clone(),
            logical_pseudo_enabled: Cell::new(true),
        })
    }

    pub fn ElementHasInvalidationFlag(&self, element: usize, flag: ElementInvalidationFlag) -> bool {
        self.element_flags
            .borrow()
            .get(&element)
            .is_some_and(|flags| flags.contains(&flag))
    }
    pub fn ContainerHasInvalidationFlag(
        &self,
        container: usize,
        flag: ContainerInvalidationFlag,
    ) -> bool {
        self.container_flags
            .borrow()
            .get(&container)
            .is_some_and(|flags| flags.contains(&flag))
    }
    pub fn SiblingsAffectedByHasFlags(&self, element: usize) -> u8 {
        self.sibling_has_flags
            .borrow()
            .get(&element)
            .copied()
            .unwrap_or_default()
    }
    pub fn SubjectMatchFlags(&self, element: usize) -> MatchFlags {
        self.subject_flags
            .borrow()
            .get(&element)
            .copied()
            .unwrap_or_default()
    }
    pub fn ResetSubjectMatchFlags(&self, element: usize) {
        self.subject_flags.borrow_mut().remove(&element);
    }

    // cpp: Document::GetSelectorQueryCache().Add(selectors, document, ...).
    fn Prepare<'d>(
        &mut self,
        document: &'d Document,
        selector: &str,
    ) -> Result<(Rc<SelectorQuery>, Rc<SelectorDocument<'d>>), SelectorQueryError> {
        let bound = self.BindDocument(document);
        let root = document.Root();
        let context = SelectorParserContext {
            html: bound.IsInHTMLDocument(&root),
            quirks: bound.InQuirksMode(&root),
        };
        let query = self.cache.AddForSelectorParser(
            &AtomicString::from_str(selector),
            &context,
            |selectors| match CSSSelectorParser::UnsupportedParsedFeature(selectors) {
                Some(feature) => Err(SelectorQueryError::Unsupported(format!(
                    "selector backend pending: :{}",
                    feature
                ))),
                None => Ok(()),
            },
        )?;
        Ok((query, bound))
    }
    // cpp: element_rule_collector.cc:551-572; selector_checker.cc:1035-1072,
    // 3897-4081. All activation traversal and limit matching stay in the
    // translated checker; this method supplies the live DOM owners.
    pub fn MatchingScopedSpecificity(
        &mut self,
        document: &Document,
        index: usize,
        list: &CSSSelectorList,
        scopes: &[cssom::CSSStyleScope],
        owner_node_id: u64,
    ) -> Result<Option<ScopedSelectorMatch>, SelectorQueryError> {
        use crate::parser::css_nesting_type::CSSNestingType;
        let (_, b) = self.Prepare(document, "*")?;
        if let Some(feature) = CSSSelectorParser::UnsupportedParsedFeature(&list.CopySelectors()) {
            return Err(SelectorQueryError::Unsupported(format!(
                "scoped selector backend pending: :{}",
                feature
            )));
        }
        let context = SelectorParserContext {
            html: true,
            quirks: b.InQuirksMode(&index),
        };
        // cpp: scoped_style_resolver.cc:446-478. Ownerless sheets have no
        // implicit activation; documentElement is not an invented fallback.
        let implicit_root = document
            .FindNodeById(owner_node_id)
            .and_then(|i| document.Node(i).Parent())
            .and_then(|i| b.AsElement(i));
        let mut parent = None;
        for record in scopes {
            let parse =
                |text: &str, nesting| -> Result<Rc<CSSSelectorList>, SelectorQueryError> {
                    let text = foundation::String::from(text);
                    let list = CSSSelectorList::AdoptSelectorVector(
                        CSSSelectorParser::ParseScopeBoundary(
                            &text,
                            &context,
                            nesting,
                            &SelectorParserOptions::default(),
                        ),
                    );
                    if !list.IsValid() {
                        return Err(SelectorQueryError::Unsupported(
                            "invalid compiled scope boundary".into(),
                        ));
                    }
                    if let Some(feature) =
                        CSSSelectorParser::UnsupportedParsedFeature(&list.CopySelectors())
                    {
                        return Err(SelectorQueryError::Unsupported(format!(
                            "scope boundary backend pending: :{}",
                            feature
                        )));
                    }
                    Ok(list)
                };
            let from = match &record.root {
                cssom::CSSScopeRoot::ImplicitStylesheetOwner => None,
                cssom::CSSScopeRoot::ExplicitSelectorList(text) => Some(parse(
                    text,
                    if parent.is_some() {
                        CSSNestingType::kScope
                    } else {
                        CSSNestingType::kNone
                    },
                )?),
            };
            let to = record
                .limit
                .as_deref()
                .map(|text| parse(text, CSSNestingType::kScope))
                .transpose()?;
            parent = Some(Rc::new(StyleScope {
                from,
                to,
                parent,
                implicit_roots: implicit_root.into_iter().collect(),
            }));
        }
        let mut ancestors = Vec::new();
        let mut ancestor = Some(index);
        while let Some(e) = ancestor {
            ancestor = document.ParentOrShadowHostElement(e);
            ancestors.push(e);
        }
        let mut frame = None;
        for element in ancestors.into_iter().rev() {
            frame = Some(StyleScopeFrame::new(element, frame));
        }
        let checker = SelectorChecker::new(b.clone(), Mode::kResolvingStyle);
        let mut c = SelectorCheckingContext::new(index);
        c.tree_scope = Some(b.ElementTreeScope(&index));
        c.style_scope = parent;
        c.style_scope_frame = frame;
        let mut best: Option<ScopedSelectorMatch> = None;
        for selector in list.ComplexSelectors() {
            c.selector = Some(selector);
            let mut result = MatchResult::default();
            if checker.Match(&c, &mut result) {
                let matched = ScopedSelectorMatch {
                    specificity: selector.Specificity(),
                    proximity: result.proximity,
                };
                if best.is_none_or(|old| {
                    (matched.specificity, std::cmp::Reverse(matched.proximity))
                        > (old.specificity, std::cmp::Reverse(old.proximity))
                }) {
                    best = Some(matched);
                }
            }
        }
        Ok(best)
    }
    pub fn Specificity(
        &mut self,
        document: &Document,
        selector: &str,
    ) -> Result<u32, SelectorQueryError> {
        let (q, _) = self.Prepare(document, selector)?;
        Ok(q.Specificity())
    }
    pub fn MatchingSpecificity(
        &mut self,
        document: &Document,
        index: usize,
        selector: &str,
    ) -> Result<Option<u32>, SelectorQueryError> {
        let (q, b) = self.Prepare(document, selector)?;
        Ok(q.MatchingSpecificity(&b, index))
    }

    // cpp: element_rule_collector.cc:551-572; selector_checker.cc:1035-1072.
    // Style rules are compiled when the stylesheet is installed. Match that
    // retained selector list directly instead of feeding its serialized text
    // through the querySelector cache for every element/rule pair.
    pub fn MatchingCompiledSpecificity(
        &mut self,
        document: &Document,
        index: usize,
        list: &CSSSelectorList,
    ) -> Option<u32> {
        self.BindDocument(document)
            .MatchingCompiledSpecificity(index, list)
    }

    // cpp: Element::matches (element.cc:11549-11561; selector_query.cc:115-127) -> SelectorQuery::Matches.
    pub fn Matches(
        &mut self,
        document: &Document,
        index: usize,
        selector: &str,
    ) -> Result<bool, SelectorQueryError> {
        let (q, b) = self.Prepare(document, selector)?;
        Ok(q.Matches(&b, index))
    }
    // cpp: Element::closest (element.cc:11563-11575; selector_query.cc:129-160) -> SelectorQuery::Closest.
    pub fn Closest(
        &mut self,
        document: &Document,
        index: usize,
        selector: &str,
    ) -> Result<Option<usize>, SelectorQueryError> {
        let (q, b) = self.Prepare(document, selector)?;
        Ok(q.Closest(&b, index))
    }
    // cpp: ContainerNode::QuerySelector -> SelectorQuery::QueryFirst.
    pub fn QueryFirst(
        &mut self,
        document: &Document,
        index: usize,
        selector: &str,
    ) -> Result<Option<usize>, SelectorQueryError> {
        let (q, b) = self.Prepare(document, selector)?;
        Ok(q.QueryFirst(&b, index))
    }
    // cpp: ContainerNode::QuerySelectorAll -> SelectorQuery::QueryAll.
    pub fn QueryAll(
        &mut self,
        document: &Document,
        index: usize,
        selector: &str,
    ) -> Result<Vec<usize>, SelectorQueryError> {
        let (q, b) = self.Prepare(document, selector)?;
        Ok(q.QueryAll(&b, index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::persistent_document::DOMNamespace;

    fn element(d: &mut Document, parent: usize, tag: &str) -> usize {
        let i = d.CreateElementDefault(DOMNamespace::kHTML, tag.into());
        d.AppendChild(parent, i);
        i
    }

    #[test]
    fn compiled_html_type_selector_preserves_wildcard_namespace_matching() {
        let mut owner = dom::DOM::new();
        let d = owner.GetDocumentMut();
        let html = element(d, d.Root(), "html");
        let head = element(d, html, "head");
        let body = element(d, html, "body");
        let selector = CSSSelectorList::AdoptSelectorVector(CSSSelectorParser::ParseSelector(
            &foundation::String::from("head"),
            &SelectorParserContext {
                html: true,
                quirks: false,
            },
        ));
        let mut state = SelectorDocumentState::default();
        assert!(state
            .MatchingCompiledSpecificity(d, head, &selector)
            .is_some());
        assert!(state
            .MatchingCompiledSpecificity(d, body, &selector)
            .is_none());
    }
}
