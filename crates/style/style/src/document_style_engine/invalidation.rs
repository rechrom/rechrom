// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Invalidation scheduling: pseudo-state, attribute, relation and :has()
//! invalidation, slot/tree-scope dirtiness and the retained rule-candidate
//! index (Blink StyleInvalidator, PendingInvalidations, RuleFeatureSet).
#![allow(non_snake_case)]
use super::*;

pub(super) struct StyleSelector {
    pub(super) compiled_subject: Rc<CSSSelectorList>,
    pub(super) pseudo: Option<PseudoStyleKind>,
    pub(super) specificity: u32,
    // cpp: rule_set.cc:506-548 ExtractBestBucketingValues, rule_set.cc:588-834
    // RuleSet::FindBestBucketAndAdd, called from RuleSet::AddRule (836-890).
    // RuleSet indexes a selector by the strongest key in its subject compound
    // before invoking SelectorChecker.  The CSSOM projection currently owns
    // rules as source strings, so retain the same precondition beside the
    // compiled selector until the translated RuleSet backend owns production
    // sheets directly.
    pub(super) bucket: SelectorBucket,
}

pub(super) fn SelectorBucketForSubject(selectors: &CSSSelectorList) -> SelectorBucket {
    let Some(subject) = selectors.First() else {
        return SelectorBucket::Universal;
    };
    SelectorBucketForComplexSubject(subject)
}

#[derive(Default)]
pub(super) struct RuleCandidateBuckets {
    pub(super) ids: HashMap<String, Vec<usize>>,
    pub(super) classes: HashMap<String, Vec<usize>>,
    pub(super) attributes: HashMap<String, Vec<usize>>,
    pub(super) tags: HashMap<String, Vec<usize>>,
    pub(super) universal: Vec<usize>,
}

impl RuleCandidateBuckets {
    pub(super) fn Add(&mut self, order: usize, bucket: &SelectorBucket) {
        let destination = match bucket {
            SelectorBucket::Id(value) => self.ids.entry(value.clone()).or_default(),
            SelectorBucket::Class(value) => self.classes.entry(value.clone()).or_default(),
            SelectorBucket::Attribute(value) => self.attributes.entry(value.clone()).or_default(),
            SelectorBucket::Tag(value) => self.tags.entry(value.clone()).or_default(),
            SelectorBucket::Universal => &mut self.universal,
            SelectorBucket::CustomPseudo(_) => &mut self.universal,
        };
        if destination.last() != Some(&order) {
            destination.push(order);
        }
    }
}

/// Equality-only invalidation metadata, never cascade ordering. Each value
/// carries the parser-owned StyleRule identity; origin, layers, rule revisions
/// and environment are guarded by the update context.
/// Preserve duplicates and specificity/proximity; incomplete channels always
/// require ordinary resolution instead of manufacturing a matching signature.
#[derive(Clone)]
pub(super) struct RetainedRuleSignature {
    pub(super) style_complete: bool,
    pub(super) variable_dependencies: Option<Rc<RetainedVariableDependencies>>,
    pub(super) base_len: usize,
    pub(super) values: Vec<(
        crate::resolver::style_resolver::MatchedRuleIdentity,
        u32,
        u32,
    )>,
    pub(super) complete: bool,
}

impl RetainedRuleSignature {
    pub(super) fn new(
        values: Vec<(
            crate::resolver::style_resolver::MatchedRuleIdentity,
            u32,
            u32,
        )>,
        complete: bool,
    ) -> Self {
        let base_len = values.len();
        Self::with_base(values, base_len, complete)
    }
    pub(super) fn with_base(
        mut values: Vec<(
            crate::resolver::style_resolver::MatchedRuleIdentity,
            u32,
            u32,
        )>,
        base_len: usize,
        complete: bool,
    ) -> Self {
        for (_, _, proximity) in &mut values {
            *proximity = crate::element_rule_collector::CanonicalMatchedRuleProximity(*proximity);
        }
        values[..base_len].sort_unstable();
        values[base_len..].sort_unstable();
        Self {
            style_complete: false,
            variable_dependencies: None,
            base_len,
            values,
            complete,
        }
    }
    pub(super) fn Equivalent(&self, other: &Self) -> bool {
        self.complete
            && other.complete
            && self.base_len == other.base_len
            && self.values == other.values
    }
}

#[derive(Clone, Default)]
pub(super) struct RetainedVariableDependencies {
    // Shared with the resolver output and its MatchedPropertiesCache entry;
    // copied only when a later pass adds a name (Rc::make_mut).
    pub(super) referenced: Rc<HashSet<std::string::String>>,
    pub(super) local: Rc<HashSet<std::string::String>>,
}

pub(super) struct RuleCandidateIndex {
    pub(super) targets: [RuleCandidateBuckets; 12],
    // Source order is one-based in retained match signatures.
    pub(super) locations: Vec<(usize, usize)>,
    // Scope/container queries may emit diagnostics at matching time. Ordinary
    // compiled matching cannot; compile diagnostics were emitted before this
    // complete warm index was installed.
    pub(super) matching_may_report_diagnostics: bool,
}

impl RuleCandidateIndex {
    /// The union of every target's RuleCandidateBuckets::Candidates for
    /// `index`, sorted and deduplicated. ElementRuleCollector reads each
    /// RuleSet bucket once per element (element_rule_collector.cc
    /// CollectMatchingRules: id, class, attribute, tag and universal rules);
    /// the element's keys are read once and probed in all targets here, not
    /// cloned and sorted again for each pseudo target.
    pub(super) fn CandidatesForElement(
        &self,
        document: &Document,
        index: usize,
        quirks: bool,
    ) -> Vec<usize> {
        let node = document.Node(index);
        let mut result = Vec::new();
        for target in &self.targets {
            result.extend_from_slice(&target.universal);
        }
        if let Some(id) = node.FindAttribute("id") {
            let key = quirks.then(|| id.value.to_ascii_lowercase());
            let key = key.as_deref().unwrap_or(&id.value);
            for target in &self.targets {
                if let Some(rules) = target.ids.get(key) {
                    result.extend_from_slice(rules);
                }
            }
        }
        if let Some(classes) = node.FindAttribute("class") {
            for class_name in classes.value.split_ascii_whitespace() {
                let key = quirks.then(|| class_name.to_ascii_lowercase());
                let key = key.as_deref().unwrap_or(class_name);
                for target in &self.targets {
                    if let Some(rules) = target.classes.get(key) {
                        result.extend_from_slice(rules);
                    }
                }
            }
        }
        for attribute in node.AttributesWithoutUpdate() {
            for target in &self.targets {
                if let Some(rules) = target.attributes.get(&attribute.local_name) {
                    result.extend_from_slice(rules);
                }
            }
        }
        for target in &self.targets {
            if let Some(rules) = target.tags.get(node.Name()) {
                result.extend_from_slice(rules);
            }
        }
        result.sort_unstable();
        result.dedup();
        result
    }

    pub(super) fn Target(pseudo: Option<PseudoStyleKind>) -> usize {
        match pseudo {
            None => 0,
            Some(PseudoStyleKind::Before) => 1,
            Some(PseudoStyleKind::After) => 2,
            Some(PseudoStyleKind::FirstLetter) => 3,
            Some(PseudoStyleKind::Placeholder) => 4,
            Some(PseudoStyleKind::Marker) => 5,
            Some(PseudoStyleKind::BeforeMarker) => 6,
            Some(PseudoStyleKind::AfterMarker) => 7,
            Some(PseudoStyleKind::Backdrop) => 8,
            Some(PseudoStyleKind::ScrollMarkerGroupBefore) => 9,
            Some(PseudoStyleKind::ScrollMarkerGroupAfter) => 10,
            Some(PseudoStyleKind::ScrollMarker) => 11,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct SelectorDependencies {
    pub(super) descendant: bool,
    pub(super) sibling: bool,
    pub(super) has: bool,
    pub(super) positional: bool,
    pub(super) reverse_positional: bool,
    pub(super) last: bool,
    pub(super) inline_selector: bool,
    pub(super) part: bool,
}

impl SelectorDependencies {
    pub(super) fn Merge(&mut self, other: &Self) {
        self.descendant |= other.descendant;
        self.sibling |= other.sibling;
        self.has |= other.has;
        self.positional |= other.positional;
        self.reverse_positional |= other.reverse_positional;
        self.last |= other.last;
        self.inline_selector |= other.inline_selector;
        self.part |= other.part;
    }

    // cpp: RuleSet::AddRule / RuleInvalidationDataVisitor. Reuse parser-owned
    // selectors instead of serializing and reparsing a CSSOM selector string.
    pub(super) fn ForParsedSheet(
        sheet: &crate::parsed_style_sheet::ParsedStyleSheet,
    ) -> Self {
        let mut result = Self::default();
        for rule in &sheet.rules {
            result.AddList(rule.rule.Selectors());
        }
        for rule in &sheet.nested_declarations {
            result.AddList(rule.rule.InnerStyleRule().Selectors());
        }
        result
    }
    pub(super) fn AddList(&mut self, list: &crate::css_selector_list::CSSSelectorList) {
        for complex in list.ComplexSelectors() {
            for selector in complex.SimpleSelectors() {
                self.Add(selector);
            }
        }
    }

    pub(super) fn ForSheets(
        document: &Document,
        sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    ) -> Self {
        let context = SelectorParserContext {
            html: true,
            quirks: document.GetCompatibilityMode()
                == dom::persistent_document::CompatibilityMode::kQuirks,
        };
        let mut result = Self::default();
        for (sheet, _) in sheets {
            for rule in &sheet.rules {
                for selector in CSSSelectorParser::ParseSelector(
                    &foundation::String::from(rule.selector_text.as_str()),
                    &context,
                ) {
                    result.Add(&selector);
                }
            }
        }
        result
    }
    pub(super) fn Add(&mut self, selector: &CSSSelector) {
        match selector.Relation() {
            RelationType::kDescendant
            | RelationType::kChild
            | RelationType::kRelativeDescendant
            | RelationType::kRelativeChild => self.descendant = true,
            RelationType::kDirectAdjacent
            | RelationType::kIndirectAdjacent
            | RelationType::kRelativeDirectAdjacent
            | RelationType::kRelativeIndirectAdjacent => self.sibling = true,
            _ => {}
        }
        use PseudoType::*;
        match selector.GetPseudoType() {
            kPseudoHas => self.has = true,
            kPseudoNthLastChild | kPseudoNthLastOfType => {
                self.positional = true;
                self.reverse_positional = true;
            }
            kPseudoLastChild | kPseudoLastOfType | kPseudoOnlyChild | kPseudoOnlyOfType => {
                self.positional = true;
                self.last = true;
            }
            kPseudoFirstChild | kPseudoFirstOfType | kPseudoNthChild | kPseudoNthOfType => {
                self.positional = true
            }
            // Form container state depends on descendants too.
            kPseudoHasDatalist => self.has = true,
            kPseudoLang | kPseudoDisabled | kPseudoEnabled => self.descendant = true,
            kPseudoPart => self.part = true,
            _ => {}
        }
        if selector.IsAttributeSelector()
            && selector
                .Attribute()
                .LocalName()
                .Utf8()
                .eq_ignore_ascii_case("style")
        {
            self.inline_selector = true;
        }
        if selector.GetPseudoType() == PseudoType::kPseudoParent {
            if let Some(parent) = selector.ParentRule() {
                self.AddList(parent);
            }
        }
        if let Some(list) = selector.SelectorList() {
            self.AddList(&list);
        }
    }
}

fn ShadowTreeHasSlot(document: &Document, shadow_root: usize) -> bool {
    let mut stack = vec![shadow_root];
    while let Some(index) = stack.pop() {
        if document.IsSlotSupportingAssignment(index) {
            return true;
        }
        stack.extend_from_slice(document.Node(index).Children());
    }
    false
}

pub(super) fn DirtyDistributedHost(document: &Document, host: usize, dirty: &mut HashSet<usize>) {
    let Some(shadow_root) = document.ShadowRoot(host) else {
        return;
    };
    // A shadow tree without slots has no SlotAssignment to recalc
    // (ShadowRoot::HasSlotAssignment, slot_assignment.cc): no change of the
    // host's children or of the shadow tree's children redistributes
    // anything. A user-agent shadow tree's slots are created and kept by its
    // element (never removed by script), so one without a slot stays so;
    // e.g. a text control's inner editor value change re-styles nothing.
    if document.ShadowRootMode(shadow_root)
        == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
        && !ShadowTreeHasSlot(document, shadow_root)
    {
        return;
    }
    AddSubtree(document, shadow_root, dirty);
    for &child in document.Node(host).Children() {
        AddSubtree(document, child, dirty);
    }
}

pub(super) fn InvalidateSlotAssignmentForNode(
    document: &Document,
    index: usize,
    dirty: &mut HashSet<usize>,
) {
    if document.IsSlotSupportingAssignment(index) {
        if let Some(host) = document.OwnerShadowHost(index) {
            DirtyDistributedHost(document, host, dirty);
        }
        return;
    }
    let Some(parent) = document.Node(index).Parent() else {
        return;
    };
    if document.ShadowRoot(parent).is_some() {
        DirtyDistributedHost(document, parent, dirty);
    }
}

pub(super) fn InvalidateSlotAssignmentForChildren(
    document: &Document,
    parent: usize,
    dirty: &mut HashSet<usize>,
) {
    if document.ShadowRoot(parent).is_some() {
        DirtyDistributedHost(document, parent, dirty);
        return;
    }
    if let Some(host) = document.OwnerShadowHost(parent) {
        // Adding/removing a slot anywhere in this shadow scope can redistribute
        // the host's light children and toggle fallback content.
        DirtyDistributedHost(document, host, dirty);
    }
}

/// A structural pseudo-state change on `subject` (Element::PseudoStateChanged
/// / an nth invalidation set): the subject goes straight to recalc, as
/// SetNeedsStyleRecalc does; its descendants, which Chromium reaches only
/// through the set's descendant features, stay candidates. Returns
/// 1 when the subject was newly marked.
pub(super) fn AddSubjectAndDescendants(
    document: &Document,
    subject: usize,
    dirty: &mut HashSet<usize>,
    candidates: &mut HashSet<usize>,
) -> usize {
    for &child in document.Node(subject).Children() {
        AddSubtree(document, child, candidates);
    }
    if let Some(shadow_root) = document.ShadowRoot(subject) {
        AddSubtree(document, shadow_root, candidates);
    }
    usize::from(dirty.insert(subject))
}
pub(super) fn AddSubtree(document: &Document, root: usize, targets: &mut HashSet<usize>) {
    let mut stack = vec![root];
    while let Some(index) = stack.pop() {
        let node = document.Node(index);
        if node.Type() == DOMNodeType::kElement {
            targets.insert(index);
        }
        stack.extend_from_slice(node.Children());
        if let Some(shadow_root) = document.ShadowRoot(index) {
            stack.push(shadow_root);
        }
    }
}

// cpp: StyleEngine::ApplyRuleSetChanges(TreeScope&, ...). A changed shadow
// scope affects its own subtree and host/slotted subjects. Ancestor ::part
// rules can also reach nested scopes, so descendants of a changed scope are
// visited without widening the fallback to unrelated document elements.
pub(super) fn InvalidateChangedTreeScopes(
    document: &Document,
    changed_scopes: &HashSet<usize>,
    targets: &mut HashSet<usize>,
) {
    if changed_scopes.is_empty() {
        return;
    }
    // StyleEngine::InvalidateSlottedElements (style_engine.cc) visits each
    // slot's flattened assigned nodes, never the whole document per scope.
    // The same subjects, gathered once for this batch: every connected
    // element under the tree scope of each slot it is (transitively)
    // assigned to.
    let mut slotted_by_scope: Option<HashMap<usize, Vec<usize>>> = None;
    for scope in document.ActiveTreeScopes() {
        if scope == document.Root() {
            continue;
        }
        let mut ancestor_scope = Some(scope);
        let exposed_to_change = loop {
            let Some(candidate) = ancestor_scope else {
                break false;
            };
            if changed_scopes.contains(&candidate) {
                break true;
            }
            ancestor_scope = document
                .ShadowHost(candidate)
                .map(|host| document.TreeScopeRoot(host));
        };
        if !exposed_to_change {
            continue;
        }
        AddSubtree(document, scope, targets);
        if changed_scopes.contains(&scope) {
            if let Some(host) = document.ShadowHost(scope) {
                targets.insert(host);
            }
            let slotted = slotted_by_scope.get_or_insert_with(|| {
                let mut map: HashMap<usize, Vec<usize>> = HashMap::new();
                for candidate in ConnectedElements(document) {
                    let mut slot = document.AssignedSlot(candidate);
                    while let Some(current) = slot {
                        let scopes = map.entry(document.TreeScopeRoot(current)).or_default();
                        if scopes.last() != Some(&candidate) {
                            scopes.push(candidate);
                        }
                        slot = document.AssignedSlot(current);
                    }
                }
                map
            });
            if let Some(candidates) = slotted.get(&scope) {
                targets.extend(candidates.iter().copied());
            }
        }
    }
}

// The current and previous RuleSet owners of the active sheets. DOM
// invalidations recorded against the previous RuleSets keep them alive for
// this batch, as mutation-time PendingInvalidations do in Blink. None when a
// sheet has no retained RuleSet.
pub(super) fn AttributeInvalidationRuleSets(
    rule_sets: &TrustedIdentityHashMap<(u64, u64), RetainedRuleSet>,
    active_sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    old_rule_sets: Option<&[Option<RetainedRuleSet>]>,
) -> Option<Vec<RetainedRuleSet>> {
    active_sheets
        .iter()
        .map(|(sheet, _)| {
            rule_sets
                .get(&(sheet.Identity(), sheet.Revision()))
                .cloned()
        })
        .chain(old_rule_sets.into_iter().flatten().cloned())
        .collect()
}

/// Proves that the retained RuleSet identities are a complete ordinary-element
/// match signature. This does not classify selector support or alter matching;
/// it only decides whether a prior signature may be reused after a rule change.
pub(super) fn OrdinaryMatchedRuleSignaturesAreComplete(
    sheet: &crate::parsed_style_sheet::ParsedStyleSheet,
    rule_set: &crate::rule_set::RuleSet,
) -> bool {
    let flat_ordinary_sheet =
        sheet.diagnostics.is_empty()
            && (0..sheet.contents.RuleCount()).all(|index| {
                sheet.contents.RuleAt(index).AsStyle().is_some_and(|rule| {
                    rule.ChildRules().is_none_or(|children| children.is_empty())
                })
            });
    if !flat_ordinary_sheet {
        return false;
    }

    let special_rules = [
        rule_set.CuePseudoRules(),
        rule_set.ScrollbarRules(),
        rule_set.ActiveViewTransitionRules(),
        rule_set.UnboundedPseudoClassRules(),
    ]
    .into_iter()
    .flatten()
    .map(|data| Rc::as_ptr(data.Rule()) as usize)
    .collect::<HashSet<_>>();

    rule_set.AllRuleData().iter().all(|data| {
        sheet.ProjectedRuleIndexForRetainedStyleRule(data.Rule())
            == Some(data.GetPosition() as usize)
            && data.Rule().Selectors().ComplexSelectors().count() == 1
            && !data.IsStartingStyle()
            && rule_set.ScopeForRule(data).is_none()
            && rule_set.ContainerQueriesForRule(data).is_none()
            && data.Rule().GetMixinParameterBindings().is_none()
            && !special_rules.contains(&(Rc::as_ptr(data.Rule()) as usize))
            && data.Selector().SimpleSelectors().all(|selector| {
                selector.Match() != MatchType::kPseudoElement
                    && selector.SelectorList().is_none()
                    && !matches!(
                        selector.GetPseudoType(),
                        PseudoType::kPseudoHost | PseudoType::kPseudoHostContext
                    )
            })
    })
}

pub(super) fn StyleHasVariableDependencies(style: &ComputedStyle) -> bool {
    let uses_variables = |candidate: &ComputedStyle| {
        candidate.HasVariableDeclaration() || candidate.HasVariableReference()
    };
    if uses_variables(style) {
        return true;
    }
    PseudoStyleHasVariableDependencies(style)
}

pub(super) fn PseudoStyleHasVariableDependencies(style: &ComputedStyle) -> bool {
    let uses_variables = |candidate: &ComputedStyle| {
        candidate.HasVariableDeclaration() || candidate.HasVariableReference()
    };
    for kind in PseudoStyleKind::DIRECT {
        let pseudo = unsafe {
            style
                .GetCachedPseudoElementStyleWithoutArgument(kind.StylingId())
                .as_ref()
        };
        if pseudo.is_some_and(|pseudo| {
            uses_variables(pseudo)
                || unsafe {
                    pseudo
                        .GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdMarker)
                        .as_ref()
                }
                .is_some_and(uses_variables)
        }) {
            return true;
        }
    }
    let highlights = style.HighlightData();
    for (id, pointer) in [
        (PseudoId::kPseudoIdSelection, highlights.Selection()),
        (
            PseudoId::kPseudoIdSearchText,
            highlights.SearchTextCurrent(),
        ),
        (
            PseudoId::kPseudoIdSearchText,
            highlights.SearchTextNotCurrent(),
        ),
        (PseudoId::kPseudoIdTargetText, highlights.TargetText()),
        (PseudoId::kPseudoIdSpellingError, highlights.SpellingError()),
        (PseudoId::kPseudoIdGrammarError, highlights.GrammarError()),
    ] {
        if style.HasPseudoElementStyle(id)
            && unsafe { pointer.as_ref() }.is_some_and(uses_variables)
        {
            return true;
        }
    }
    style.HasPseudoElementStyle(PseudoId::kPseudoIdHighlight)
        && unsafe { style.CustomHighlightNames().as_ref() }.is_some_and(|names| {
            names.iter().any(|name| {
                unsafe { highlights.CustomHighlight(name).as_ref() }.is_some_and(uses_variables)
            })
        })
}

pub(super) fn ChangedCustomPropertyNames(
    old: &CustomProperties,
    new: &CustomProperties,
) -> HashSet<std::string::String> {
    let mut changed = HashSet::new();
    for (name, old_value) in old.values.iter() {
        if new.values.get(name).is_none_or(|new_value| {
            !crate::resolver::style_builder::custom_properties::ComputedVariablesEquivalent(
                old_value,
                new_value,
            )
        }) {
            changed.insert(name.clone());
        }
    }
    for name in new.values.keys() {
        if !old.values.contains_key(name) {
            changed.insert(name.clone());
        }
    }
    changed
}

pub(super) fn CustomPropertiesEquivalent(a: &CustomProperties, b: &CustomProperties) -> bool {
    a.CacheEquivalent(b)
}

pub(super) fn MergePseudoVariableDependencies(
    retained: &mut Option<RetainedVariableDependencies>,
    complete: bool,
    referenced: &HashSet<std::string::String>,
) {
    if !complete {
        *retained = None;
        return;
    }
    if let Some(retained) = retained {
        if referenced.iter().any(|name| !retained.referenced.contains(name)) {
            Rc::make_mut(&mut retained.referenced).extend(referenced.iter().cloned());
        }
    }
}

// cpp: ElementRuleCollector::MatchContainerQuerySet; ContainerSelector::FindContainer.
// An immutable typed projection is evaluated against the closest eligible live
// ancestor. Current traversal values take precedence over last-commit caches.
pub(super) fn ContainerConditionsMatch(
    document: &Document,
    subject: usize,
    media: &MediaValuesCachedData,
    conditions: &[cssom::CSSContainerQuerySet],
    states: &HashMap<usize, ContainerState>,
    registered: Option<&crate::property_registry::PropertyRegistry>,
    stored_custom: &NodeCustomPropertiesMap,
    computed_style: Option<&NodeComputedStyleMap>,
    current_custom: Option<&NodeCustomPropertiesMap>,
    environment_variables: Option<&dyn EnvironmentVariableResolver>,
    diagnostics: &mut Vec<DocumentStyleError>,
) -> bool {
    use crate::kleene_value::{KleeneOr, KleeneValue};
    conditions.iter().all(|set| {
        let mut result = KleeneValue::kFalse;
        for query in &set.queries {
            let mut ancestor = document.Node(subject).Parent();
            let mut matched = KleeneValue::kFalse;
            while let Some(index) = ancestor {
                let node = document.Node(index);
                ancestor = node.Parent();
                if node.Type() != DOMNodeType::kElement {
                    continue;
                }
                let style = computed_style
                    .and_then(|n| n.get(&index))
                    .and_then(|s| unsafe { s.Get().as_ref() })
                    .or_else(|| {
                        document
                            .ResolvedStyleFor(index)
                            .and_then(|s| unsafe { s.computed_style_owner.Get().as_ref() })
                    });
                let Some(style) = style else { continue };
                if !query.name.IsNull() && !query.name.Utf8().is_empty() {
                    let names = unsafe { style.ContainerName().Get().as_ref() };
                    if !names.is_some_and(|list| {
                        list.GetNames().iter().any(|name| {
                            unsafe { name.Get().as_ref() }
                                .is_some_and(|name| name.GetName() == &query.name)
                        })
                    }) {
                        continue;
                    }
                }
                let required = query
                    .condition
                    .as_ref()
                    .map_or(0, |c| RequiredContainerType(c, style));
                if style.ContainerType() & required != required {
                    continue;
                }
                let Some(condition) = &query.condition else {
                    matched = KleeneValue::kTrue;
                    break;
                };
                let empty = CustomProperties::default();
                let custom = current_custom
                    .and_then(|c| c.get(&index))
                    .or_else(|| stored_custom.get(&index))
                    .map(Rc::as_ref)
                    .unwrap_or(&empty);
                let values = DocumentMediaValues::ForContainer(
                    document,
                    index,
                    media,
                    style,
                    states.get(&index),
                );
                let mut root_index = index;
                let mut parent = node.Parent();
                while let Some(index) = parent {
                    parent = document.Node(index).Parent();
                    if document.Node(index).Type() == DOMNodeType::kElement {
                        root_index = index;
                    }
                }
                let root = computed_style
                    .and_then(|n| n.get(&root_index))
                    .and_then(|s| unsafe { s.Get().as_ref() })
                    .or_else(|| {
                        document
                            .ResolvedStyleFor(root_index)
                            .and_then(|s| unsafe { s.computed_style_owner.Get().as_ref() })
                    })
                    .unwrap_or(style);
                let values = values.WithRootStyle(root);
                let environment = CascadeEnvironment::new(environment_variables, media);
                let attribute_source = PersistentAttributeSource::new(
                    document,
                    index,
                    node.Namespace() == DOMNamespace::kHTML,
                );
                let attribute_state = AttributeResolutionState::new();
                let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
                let unsupported = Cell::new(None);
                let parent_custom = node
                    .Parent()
                    .and_then(|parent| {
                        current_custom
                            .and_then(|c| c.get(&parent))
                            .or_else(|| stored_custom.get(&parent))
                    })
                    .map(Rc::as_ref);
                let resolver = ContainerStyleResolver {
                    node: index,
                    values: &values,
                    custom,
                    parent_custom,
                    substitution: SubstitutionContext {
                        environment: Some(&environment),
                        attributes: Some(&attributes),
                    },
                    registered,
                    unsupported: &unsupported,
                };
                matched = EvaluateContainerCondition(condition, &resolver);
                if let Some(operation) = unsupported.get() {
                    diagnostics.push(DocumentStyleError::Unsupported(operation))
                }
                break;
            }
            result = KleeneOr(result, matched);
            if result == KleeneValue::kTrue {
                break;
            }
        }
        result == KleeneValue::kTrue
    })
}

impl DocumentStyleEngine {
    /// Production counterpart of StyleEngine::PseudoStateChangedForElement
    /// (style_engine.cc:1982-2021). The existing retained RuleSet/Pending-
    /// Invalidations stage consumes these roots with its compiled pseudo data.
    pub(super) fn PseudoStateChangedForElement(
        &mut self,
        document: &Document,
        id: u64,
        pseudo: PseudoType,
    ) {
        let Some(index) = document
            .FindNodeById(id)
            .filter(|&index| document.IsConnectedToDocument(index))
        else {
            return;
        };
        self.interaction_changed_nodes.insert(id);
        self.interaction_changed_pseudos.insert(pseudo);
        self.interaction_invalidation_roots
            .entry(pseudo)
            .or_default()
            .insert(index);
    }

    // cpp: Element::SetHovered/SetActive/FocusWithinStateChanged and
    // AffectedByPseudoStateChange (element.cc:6880-6998,9140-9151,13146-13192).
    // SelectorChecker's retained flags select local and relational invalidation;
    // a state change on an unrelated ancestor does not dirty the document.
    pub(super) fn RecordUserActionChange(
        &mut self,
        document: &Document,
        id: u64,
        pseudo: PseudoType,
    ) {
        use crate::resolver::match_flags::MatchFlag;
        use crate::selector_checker::ElementInvalidationFlag as F;
        let Some(index) = document.FindNodeById(id) else {
            return;
        };
        let style = document
            .ResolvedStyleFor(index)
            .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() });
        let selectors = self.selectors.borrow();
        let subject = selectors.SubjectMatchFlags(index);
        let (local, children, ancestors) = match pseudo {
            PseudoType::kPseudoHover => (
                style.is_none_or(|s| s.AffectedByHover() || s.HasEffectiveAppearance())
                    || subject & MatchFlag::kAffectedByHover as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByHover),
                Some(F::AncestorsOrSiblingsAffectedByHoverInHas),
            ),
            PseudoType::kPseudoActive => (
                style.is_none_or(|s| s.AffectedByActive() || s.HasEffectiveAppearance())
                    || subject & MatchFlag::kAffectedByActive as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByActive),
                Some(F::AncestorsOrSiblingsAffectedByActiveInHas),
            ),
            PseudoType::kPseudoDrag => (
                style.is_some_and(|s| s.AffectedByDrag())
                    || subject & MatchFlag::kAffectedByDrag as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByDrag),
                None,
            ),
            PseudoType::kPseudoFocusWithin => (
                style.is_some_and(|s| s.AffectedByFocusWithin())
                    || subject & MatchFlag::kAffectedByFocusWithin as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByFocusWithin),
                Some(F::AncestorsOrSiblingsAffectedByFocusInHas),
            ),
            PseudoType::kPseudoFocus => (
                true,
                Some(F::ChildrenOrSiblingsAffectedByFocus),
                Some(F::AncestorsOrSiblingsAffectedByFocusInHas),
            ),
            PseudoType::kPseudoFocusVisible => (
                true,
                Some(F::ChildrenOrSiblingsAffectedByFocusVisible),
                Some(F::AncestorsOrSiblingsAffectedByFocusVisibleInHas),
            ),
            _ => (true, None, None),
        };
        if local {
            self.interaction_changed_nodes.insert(id);
            // Element::FocusStateChanged/FocusVisibleStateChanged/
            // FocusWithinStateChanged preserve kSubtreeStyleChange when the
            // same canonical style owns ::first-letter (element.cc:9065-9150).
            if matches!(
                pseudo,
                PseudoType::kPseudoFocus
                    | PseudoType::kPseudoFocusVisible
                    | PseudoType::kPseudoFocusWithin
                    | PseudoType::kPseudoDrag
            ) && style.is_some_and(|style| {
                style.HasPseudoElementStyle(
                    layout_style::style::computed_style_constants::PseudoId::kPseudoIdFirstLetter,
                )
            }) {
                self.interaction_changed_subtrees.insert(id);
            }
        }
        let relational = children
            .into_iter()
            .chain(ancestors)
            .any(|flag| selectors.ElementHasInvalidationFlag(index, flag));
        // Scope activation uses the separate compiled scope dependency owner.
        let scoped = self
            .translated_rule_sets
            .values()
            .any(|rules| rules.Features().scope_pseudo_states.contains(&pseudo));
        if relational || scoped {
            self.interaction_changed_pseudos.insert(pseudo);
            self.interaction_invalidation_roots
                .entry(pseudo)
                .or_default()
                .insert(index);
        }
        if browser_tracing::enabled() {
            browser_tracing::instant(
                "style_invalidation",
                "StyleUserActionInvalidation",
                &[
                    ("node_id", id as f64),
                    ("pseudo", pseudo as u16 as f64),
                    ("local", local as u8 as f64),
                    ("relational", relational as u8 as f64),
                    ("scoped", scoped as u8 as f64),
                ],
            );
        }
    }

    // Source's invalidation traversal is separate from the style resolver.
    // Relations widen candidates; retained matched-rule signatures decide which
    // candidates need a cascade. This includes losing a selector match.
    // cpp: StyleEngine::{Class,Id,Attribute}ChangedForElement ->
    // PendingInvalidations -> StyleInvalidator. DOM supplies changed keys,
    // RuleSet supplies retained subject sets. HTML state/presentation and
    // cross-tree changes keep the existing conservative route.
    pub(super) fn InvalidateAttributeRelations(
        &self,
        document: &Document,
        index: usize,
        rule_sets: Option<&[RetainedRuleSet]>,
        candidates: &mut HashSet<usize>,
    ) -> bool {
        use crate::invalidation::{
            invalidation_set::InvalidationLists,
        };
        use dom::persistent_document::StyleChangeType;
        use style_sheets::rule_feature_set::AttributeInvalidationKey as Key;
        let Some(change) = document.StyleState().attribute_changes.get(&index) else {
            return false;
        };
        // Quirks mode keeps the precise route: Blink only folds id and class
        // case there (Element::ClassAttributeChanged `should_fold_case`; DOM
        // records the folded keys), and StyleEngine::ClassChangedForElement /
        // IdChangedForElement still schedule the compiled invalidation sets.
        // HTML control/flat-tree attributes also drive implicit pseudo
        // state, so retain their conservative route. Ordinary metadata
        // attributes use the same compiled attribute sets as class/id;
        // an unrecognized HTML attribute cannot become a whole-subtree
        // invalidation merely because it has no special DOM semantics.
        if change.names.iter().any(|name| matches!(name.as_str(),
                "disabled"|"checked"|"selected"|"readonly"|"required"|"multiple"|"size"|"type"
                |"value"|"min"|"max"|"step"|"pattern"|"minlength"|"maxlength"|"placeholder"
                |"dir"|"lang"|"contenteditable"|"inert"|"popover"|"open"
                |"align"|"bgcolor"|"background"|"text"|"link"|"vlink"|"alink"
                |"marginwidth"|"leftmargin"|"marginheight"|"topmargin"
                |"width"|"height"|"border"|"bordercolor"|"cellpadding"|"cellspacing"
                |"valign"|"nowrap"|"face"|"clear"
                |"form"|"name"|"slot"|"part"|"exportparts"|"tabindex"|"autofocus"|"is"))
        {
            return false;
        }
        let keys = change
            .names
            .iter()
            .map(|s| Key::Attribute(AtomicString::from_str(s)))
            .chain(
                change
                    .classes
                    .iter()
                    .map(|s| Key::Class(AtomicString::from_str(s))),
            )
            .chain(
                change
                    .ids
                    .iter()
                    .map(|s| Key::Id(AtomicString::from_str(s))),
            )
            .collect::<Vec<_>>();
        let mut work = Vec::new();
        let Some(rule_sets) = rule_sets else {
            return false;
        };
        // `hidden` is a local presentation hint (HTMLElement::CollectStyleFor-
        // PresentationAttribute). The caller dirties this element; computed style style
        // difference propagates display/inherited changes. Only compiled
        // selectors such as [hidden] .child invalidate additional subjects.
        for rules in rule_sets {
            for key in &keys {
                let Some(set) = rules.Features().attribute_invalidation.get(key) else {
                    continue;
                };
                if set.cross_tree {
                    return false;
                }
                let root = if set.siblings {
                    document.ParentOrShadowHostElement(index).unwrap_or(index)
                } else {
                    index
                };
                work.push((root, set.set.clone()));
            }
        }
        if work.is_empty() {
            return true;
        }
        let mut pending =
            crate::invalidation::pending_invalidations::PendingInvalidations::default();
        for (root, set) in work {
            pending.ScheduleInvalidationSetsForNode(
                &InvalidationLists {
                    descendants: vec![set],
                    siblings: Vec::new(),
                },
                root,
                document,
            );
        }
        crate::invalidation::style_invalidator::StyleInvalidator::new(
            pending.GetPendingInvalidationMap(),
        )
        .Invalidate(document, document.DocumentElement());
        // The Node style bits the pass set on dom become candidates;
        // taking them clears the bits.
        document.TakeStyleChanges(|index, change| {
            if change == StyleChangeType::SubtreeStyleChange {
                AddSubtree(document, index, candidates);
            } else {
                candidates.insert(index);
            }
        });
        true
    }

    /// cpp: RuleInvalidationData::NeedsHasInvalidationForClass / ForAttribute
    /// as gated in StyleEngine::{Class,Id,Attribute}ChangedForElement: a
    /// class, id or attribute change walks the :has() anchors only when some
    /// :has() argument names a changed key. `style` names the inline style
    /// write (Element::InvalidateStyleAttribute ->
    /// AttributeChangedForElement(kStyleAttr)).
    pub(super) fn NeedsHasInvalidationForChange(
        document: &Document,
        index: usize,
        style: bool,
        rule_sets: Option<&[RetainedRuleSet]>,
    ) -> bool {
        use style_sheets::rule_feature_set::AttributeInvalidationKey as Key;
        let Some(rule_sets) = rule_sets else {
            return true;
        };
        let mut keys = Vec::new();
        if style {
            keys.push(Key::Attribute(AtomicString::from_str("style")));
        }
        if let Some(change) = document.StyleState().attribute_changes.get(&index) {
            keys.extend(
                change
                    .names
                    .iter()
                    .map(|s| Key::Attribute(AtomicString::from_str(s))),
            );
            keys.extend(
                change
                    .classes
                    .iter()
                    .map(|s| Key::Class(AtomicString::from_str(s))),
            );
            keys.extend(change.ids.iter().map(|s| Key::Id(AtomicString::from_str(s))));
        } else if !style {
            return true;
        }
        rule_sets.iter().any(|rules| {
            keys.iter()
                .any(|key| rules.Features().has_argument_keys.contains(key))
        })
    }

    pub(super) fn InvalidateRelations(
        &self,
        document: &Document,
        index: usize,
        dependencies: &SelectorDependencies,
        candidates: &mut HashSet<usize>,
    ) {
        let state = document.StyleState();
        let before = candidates.len();
        if dependencies.descendant && state.descendant_sensitive_nodes.contains(&index) {
            AddSubtree(document, index, candidates);
        }
        if (dependencies.sibling || dependencies.positional)
            && state.sibling_sensitive_nodes.contains(&index)
        {
            if let Some(parent) = document.Node(index).Parent() {
                AddSubtree(document, parent, candidates);
            }
        }
        if browser_tracing::enabled() && candidates.len().saturating_sub(before) > 32 {
            browser_tracing::instant_with_text(
                "style_invalidation",
                "StyleRelationInvalidation",
                document.Node(index).Name(),
                &[
                    ("node_id", document.Node(index).Id() as f64),
                    (
                        "parent_id",
                        document
                            .Node(index)
                            .Parent()
                            .map_or(0, |p| document.Node(p).Id()) as f64,
                    ),
                    ("added", candidates.len().saturating_sub(before) as f64),
                    ("descendant_rules", dependencies.descendant as u8 as f64),
                    ("sibling_rules", dependencies.sibling as u8 as f64),
                    ("positional_rules", dependencies.positional as u8 as f64),
                    (
                        "sibling_sensitive",
                        state.sibling_sensitive_nodes.contains(&index) as u8 as f64,
                    ),
                ],
            );
        }
        if dependencies.has {
            self.InvalidateHasForAttribute(document, index, candidates);
        }
    }

    // cpp: PseudoHasInvalidationTraversalContext::ForAttributeOrPseudoStateChange
    // and StyleEngine::InvalidateAncestorsOrSiblingsAffectedByHas (1580-1606,
    // 1708-1752). SelectorChecker retains the same ancestor and sibling flags.
    pub(super) fn InvalidateHasForAttribute(
        &self,
        document: &Document,
        changed: usize,
        candidates: &mut HashSet<usize>,
    ) {
        self.InvalidateHasForAttributeInto(document, changed, candidates, None, false);
    }

    /// InvalidateHasForAttribute writing the elements Chromium marks for
    /// recalc (InvalidateElementAffectedByHas and the :has() invalidation
    /// sets) into 	argets, and the Rechrom-only document-wide fallback of
    /// InvalidateNonSubjectHas into allback when given.
    /// `pseudo_only` is PseudoHasInvalidationTraversalContext::
    /// SetForElementAffectedByPseudoInHas: StyleEngine::
    /// InvalidateElementAffectedByHas skips every element without the
    /// AffectedByPseudoInHas flag (style_engine.cc:1511-1517).
    pub(super) fn InvalidateHasForAttributeInto(
        &self,
        document: &Document,
        changed: usize,
        candidates: &mut HashSet<usize>,
        mut fallback: Option<&mut HashSet<usize>>,
        pseudo_only: bool,
    ) {
        use crate::selector_checker::ElementInvalidationFlag as F;
        let selectors = self.selectors.borrow();
        let flag = |index, flag| selectors.ElementHasInvalidationFlag(index, flag);
        let previous = |index| {
            let parent = document.Node(index).Parent()?;
            let siblings = document.Node(parent).Children();
            let position = siblings.iter().position(|&i| i == index)?;
            siblings[..position]
                .iter()
                .rev()
                .copied()
                .find(|&i| document.Node(i).Type() == DOMNodeType::kElement)
        };
        let mut to_parent = flag(changed, F::AncestorsOrAncestorSiblingsAffectedByHas);
        let parent = document
            .Node(changed)
            .Parent()
            .filter(|&i| document.Node(i).Type() == DOMNodeType::kElement);
        let mut shadow_host = if to_parent && parent.is_none() {
            document.ParentOrShadowHostElement(changed)
        } else {
            None
        };
        let mut current = if to_parent { parent } else { None };
        if selectors.SiblingsAffectedByHasFlags(changed) != 0 {
            if let Some(sibling) = previous(changed) {
                current = Some(sibling);
                shadow_host = None;
            }
        }
        let invalidate = |index,
                          candidates: &mut HashSet<usize>,
                          fallback: Option<&mut HashSet<usize>>| {
            if pseudo_only && !flag(index, F::AffectedByPseudoInHas) {
                return;
            }
            if flag(index, F::AffectedBySubjectHas) {
                candidates.insert(index);
            }
            if flag(index, F::AffectedByNonSubjectHas) {
                self.InvalidateNonSubjectHasInto(document, index, candidates, fallback);
            }
        };
        if flag(changed, F::AffectedByLogicalCombinationsInHas) {
            invalidate(changed, candidates, fallback.as_deref_mut());
        }
        while let Some(index) = current {
            to_parent |= flag(index, F::AncestorsOrAncestorSiblingsAffectedByHas);
            invalidate(index, candidates, fallback.as_deref_mut());
            if selectors.SiblingsAffectedByHasFlags(index) != 0 {
                if let Some(sibling) = previous(index) {
                    current = Some(sibling);
                    continue;
                }
            }
            if !to_parent {
                return;
            }
            current = document
                .Node(index)
                .Parent()
                .filter(|&i| document.Node(i).Type() == DOMNodeType::kElement);
            if current.is_none() {
                shadow_host = document.ParentOrShadowHostElement(index);
            }
            to_parent = false;
        }
        if let Some(host) = shadow_host {
            invalidate(host, candidates, fallback.as_deref_mut());
        }
    }

    /// 	argets receives the elements Chromium's :has() insertion /
    /// removal invalidation marks for recalc (they go straight to recalc, as
    /// SetNeedsStyleRecalc does); allback receives the Rechrom-only
    /// document-wide fallback of InvalidateNonSubjectHas, counted apart
    /// because it is broader than Chromium's sets.
    /// `pseudo_only` restricts the walk to AffectedByPseudoInHas elements
    /// (PseudoHasInvalidationTraversalContext::SetForElementAffectedByPseudoInHas).
    pub(super) fn InvalidateHasAncestors(
        &self,
        document: &Document,
        index: usize,
        pseudo_only: bool,
        targets: &mut HashSet<usize>,
        fallback: &mut HashSet<usize>,
    ) {
        // cpp: StyleEngine::ScheduleInvalidationsForHasPseudoAffectedByInsertion
        // / ...ByRemoval (style_engine.cc). An inserted or removed child can
        // change the :has() state of only (a) the parent and its ancestors /
        // ancestor siblings, gated by the parent's flags
        // (InsertionOrRemovalPossiblyAffectHasStateOfAncestorsOrAncestorSiblings
        // (parent)), and (b) earlier siblings, gated by sibling :has() flags
        // (InsertionOrRemovalPossiblyAffectHasStateOfPreviousSiblings). A
        // child that is itself a :has() subject is unaffected by a sibling's
        // insertion: its own children did not change. DOM batches child-list
        // facts by parent, so the children carrying sibling flags stand in
        // for the unknown previous sibling of each change.
        use crate::selector_checker::ElementInvalidationFlag as F;
        if document.Node(index).Type() != DOMNodeType::kElement {
            return;
        }
        let selectors = self.selectors.borrow();
        let skip_self = pseudo_only
            && !selectors.ElementHasInvalidationFlag(index, F::AffectedByPseudoInHas);
        let subject =
            !skip_self && selectors.ElementHasInvalidationFlag(index, F::AffectedBySubjectHas);
        let non_subject =
            !skip_self && selectors.ElementHasInvalidationFlag(index, F::AffectedByNonSubjectHas);
        let sibling_sources = document
            .Node(index)
            .Children()
            .iter()
            .copied()
            .filter(|&child| {
                document.Node(child).Type() == DOMNodeType::kElement
                    && selectors.SiblingsAffectedByHasFlags(child) != 0
            })
            .collect::<Vec<_>>();
        drop(selectors);
        if subject {
            targets.insert(index);
        }
        if non_subject {
            self.InvalidateNonSubjectHasInto(document, index, targets, Some(&mut *fallback));
        }
        self.InvalidateHasForAttributeInto(
            document,
            index,
            targets,
            Some(&mut *fallback),
            pseudo_only,
        );
        for child in sibling_sources {
            self.InvalidateHasForAttributeInto(
                document,
                child,
                targets,
                Some(&mut *fallback),
                pseudo_only,
            );
        }
    }

    /// cpp: RuleInvalidationData::NeedsHasInvalidationForInsertedOrRemovedElement
    /// (rule_invalidation_data.cc:329-352) over every active RuleSet: an
    /// inserted or removed element can change a :has() state only through a
    /// :not(), its id, a class, an attribute (when some argument names one),
    /// its tag name or a universal argument compound.
    pub(super) fn NeedsHasInvalidationForInsertedOrRemovedElement(
        document: &Document,
        element: usize,
        rule_sets: &[RetainedRuleSet],
    ) -> bool {
        use style_sheets::rule_feature_set::AttributeInvalidationKey as Key;
        let node = document.Node(element);
        if node.Type() != DOMNodeType::kElement {
            return false;
        }
        // Element::IdForStyleResolution / ClassNames fold case in quirks
        // mode, as the quirks-mode selector values are folded.
        let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
        let fold = |value: &str| {
            if quirks {
                AtomicString::from_str(&value.to_ascii_lowercase())
            } else {
                AtomicString::from_str(value)
            }
        };
        let id = node
            .FindAttribute("id")
            .filter(|attribute| !attribute.value.is_empty())
            .map(|attribute| Key::Id(fold(&attribute.value)));
        let classes = node
            .FindAttribute("class")
            .map(|attribute| {
                attribute
                    .value
                    .split_ascii_whitespace()
                    .map(|class| Key::Class(fold(class)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let has_attributes = !node.Attributes().is_empty();
        let tag = AtomicString::from_str(node.Name());
        rule_sets.iter().any(|rules| {
            let features = rules.Features();
            features.not_pseudo_in_has_argument
                || features.universal_in_has_argument
                || id
                    .as_ref()
                    .is_some_and(|id| features.has_argument_keys.contains(id))
                || classes
                    .iter()
                    .any(|class| features.has_argument_keys.contains(class))
                || (has_attributes
                    && features
                        .has_argument_keys
                        .iter()
                        .any(|key| matches!(key, Key::Attribute(_))))
                || features.has_argument_tag_names.contains(&tag)
        })
    }

    /// cpp: StyleEngine::ScheduleInvalidationsForHasPseudoAffectedByInsertion /
    /// ...ByRemoval (style_engine.cc:2304-2423) for the element children
    /// `parent` gained or lost in this batch (StyleState::
    /// has_changed_children). Propagates the :has() flags onto inserted
    /// subtrees as Blink does at insertion, and returns which :has()
    /// invalidation the change needs: None for none, Some(false) for the
    /// ordinary walk (ForInsertion / ForRemoval), Some(true) for the walk
    /// limited to AffectedByPseudoInHas elements.
    pub(super) fn HasInvalidationForChildrenChange(
        &self,
        document: &Document,
        parent: usize,
        changed: Option<&Option<Vec<usize>>>,
        rule_sets: Option<&[RetainedRuleSet]>,
    ) -> Option<bool> {
        use crate::selector_checker::{
            ContainerInvalidationFlag as C, ElementInvalidationFlag as F,
        };
        // kFlagForSiblingDescendantRelationship (SiblingsAffectedByHasFlags;
        // CheckPseudoHasArgumentContext::GetSiblingsAffectedByHasFlags).
        const SIBLING_DESCENDANT: u8 = 2;
        // A change that is not a known element insertion or removal, or a
        // sheet without a retained RuleSet, keeps the ordinary walk.
        let (Some(Some(children)), Some(rule_sets)) = (changed, rule_sets) else {
            return Some(false);
        };
        if document.Node(parent).Type() != DOMNodeType::kElement {
            return Some(false);
        }
        let selectors = self.selectors.borrow();
        // InsertionOrRemovalPossiblyAffectHasStateOfAncestorsOrAncestorSiblings
        // (style_engine.cc:1461-1472).
        let parent_affects = selectors
            .ElementHasInvalidationFlag(parent, F::AncestorsOrAncestorSiblingsAffectedByHas)
            || selectors.SiblingsAffectedByHasFlags(parent) & SIBLING_DESCENDANT != 0;
        // '.a:has(+ .b)': any insertion or removal before '.b' changes the
        // sibling order the compound after the direct adjacent combinator
        // reads (style_engine.cc:2335-2346, 2389-2399).
        let direct_adjacent =
            selectors.ContainerHasInvalidationFlag(parent, C::ChildrenAffectedByDirectAdjacentRules);
        let previous_element = |index: usize| {
            let mut sibling = document.Node(index).PreviousSibling();
            while let Some(current) = sibling {
                if document.Node(current).Type() == DOMNodeType::kElement {
                    return Some(current);
                }
                sibling = document.Node(current).PreviousSibling();
            }
            None
        };
        // A removed element's previous sibling at removal time is not
        // retained (nor that of an element removed and reinserted in this
        // batch); the current children carrying sibling :has() flags stand
        // in for it, as InvalidateHasAncestors visits them.
        let any_child_sibling_flags = document.Node(parent).Children().iter().any(|&child| {
            document.Node(child).Type() == DOMNodeType::kElement
                && selectors.SiblingsAffectedByHasFlags(child) != 0
        });
        let mut possibly_affecting = false;
        let mut needs_full = false;
        for &child in children {
            let inserted = document.Node(child).Parent() == Some(parent)
                && document.IsConnectedToDocument(child);
            let mut descendants_affect = false;
            let child_affects = if inserted {
                // InsertionOrRemovalPossiblyAffectHasStateOfPreviousSiblings
                // (style_engine.cc:1474-1480, 2312-2320).
                let previous_flags = previous_element(child)
                    .map_or(0, |previous| selectors.SiblingsAffectedByHasFlags(previous));
                if previous_flags != 0 {
                    selectors.SetSiblingsAffectedByHasFlags(child, previous_flags);
                    descendants_affect |= previous_flags & SIBLING_DESCENDANT != 0;
                }
                if parent_affects {
                    selectors.SetElementInvalidationFlag(
                        child,
                        F::AncestorsOrAncestorSiblingsAffectedByHas,
                    );
                    descendants_affect = true;
                }
                previous_flags != 0 || parent_affects || any_child_sibling_flags
            } else {
                parent_affects || any_child_sibling_flags
            };
            if !child_affects {
                continue;
            }
            possibly_affecting = true;
            // An insertion tests the inserted element, and its descendants
            // only when they may affect :has() states; a removal tests the
            // inclusive descendants (style_engine.cc:2342-2359, 2404-2414).
            // ElementTraversal does not enter shadow trees.
            let traverse_descendants = !inserted || descendants_affect;
            let mut stack = vec![child];
            while let Some(element) = stack.pop() {
                if document.Node(element).Type() != DOMNodeType::kElement {
                    continue;
                }
                if element != child && inserted {
                    // style_engine.cc:2348-2359: every inserted descendant
                    // carries the flag; the walk does not stop early.
                    selectors.SetElementInvalidationFlag(
                        element,
                        F::AncestorsOrAncestorSiblingsAffectedByHas,
                    );
                }
                if !needs_full
                    && (direct_adjacent
                        || Self::NeedsHasInvalidationForInsertedOrRemovedElement(
                            document, element, rule_sets,
                        ))
                {
                    needs_full = true;
                }
                if needs_full && !inserted {
                    break;
                }
                if traverse_descendants {
                    stack.extend(document.Node(element).Children().iter().copied());
                }
            }
        }
        if !possibly_affecting {
            return None;
        }
        if needs_full {
            return Some(false);
        }
        // NeedsHasInvalidationForPseudoStateChange (style_engine.cc:2368-2373,
        // 2416-2422).
        rule_sets
            .iter()
            .any(|rules| !rules.Features().has_argument_pseudos.is_empty())
            .then_some(true)
    }

    // cpp: StyleEngine::InvalidateElementAffectedByHas (style_engine.cc:
    // 1511-1543). Non-subject Has schedules the compiled kPseudoHas
    // descendant and sibling sets on the affected anchor, rather than
    // promoting the complete document to style recalc.
    pub(super) fn InvalidateNonSubjectHas(
        &self,
        document: &Document,
        anchor: usize,
        candidates: &mut HashSet<usize>,
    ) {
        self.InvalidateNonSubjectHasInto(document, anchor, candidates, None);
    }

    /// InvalidateNonSubjectHas with the document-wide fallback written to
    /// allback when given (else to candidates).
    pub(super) fn InvalidateNonSubjectHasInto(
        &self,
        document: &Document,
        anchor: usize,
        candidates: &mut HashSet<usize>,
        fallback: Option<&mut HashSet<usize>>,
    ) {
        use crate::invalidation::{
            invalidation_set::InvalidationLists,
        };
        use dom::persistent_document::StyleChangeType;
        let mut descendants = Vec::new();
        let mut siblings = Vec::new();
        for (sheet_index, (sheet, _)) in self.active_sheets.iter().enumerate() {
            let Some(rules) = self
                .translated_rule_sets
                .get(&(sheet.Identity(), sheet.Revision()))
            else {
                browser_tracing::instant(
                    "style_invalidation",
                    "StyleHasInvalidationFallback",
                    &[
                        ("anchor_id", document.Node(anchor).Id() as f64),
                        ("sheet", sheet_index as f64),
                        ("reason", 1.0),
                    ],
                );
                AddSubtree(document, document.Root(), fallback.unwrap_or(candidates));
                return;
            };
            let features = rules.Features();
            if features.non_descendant_has_invalidation
                || features
                    .scope_pseudo_states
                    .contains(&PseudoType::kPseudoHas)
            {
                browser_tracing::instant(
                    "style_invalidation",
                    "StyleHasInvalidationFallback",
                    &[
                        ("anchor_id", document.Node(anchor).Id() as f64),
                        ("sheet", sheet_index as f64),
                        (
                            "reason",
                            if features.non_descendant_has_invalidation {
                                2.0
                            } else {
                                3.0
                            },
                        ),
                    ],
                );
                AddSubtree(document, document.Root(), fallback.unwrap_or(candidates));
                return;
            }
            if let Some(set) = features
                .pseudo_state_invalidation
                .get(&PseudoType::kPseudoHas)
            {
                descendants.push(set.clone());
            }
            // RuleFeatureSet::CollectInvalidationSetsForPseudoClass
            // (kPseudoHas) also yields the sibling set of a :has() compound
            // followed by `+` / `~`; the invalidator applies it to the
            // anchor's following siblings.
            if let Some(set) = &features.has_sibling_invalidation {
                siblings.push(set.clone());
            }
        }
        if descendants.is_empty() && siblings.is_empty() {
            return;
        }
        let mut pending =
            crate::invalidation::pending_invalidations::PendingInvalidations::default();
        pending.ScheduleInvalidationSetsForNode(
            &InvalidationLists {
                descendants,
                siblings,
            },
            anchor,
            document,
        );
        crate::invalidation::style_invalidator::StyleInvalidator::new(
            pending.GetPendingInvalidationMap(),
        )
        .Invalidate(document, document.DocumentElement());
        // The Node style bits the pass set on dom become candidates;
        // taking them clears the bits.
        document.TakeStyleChanges(|index, change| {
            if change == StyleChangeType::SubtreeStyleChange {
                AddSubtree(document, index, candidates);
            } else {
                candidates.insert(index);
            }
        });
    }

    pub(super) fn BuildRuleCandidateIndex(
        &mut self,
        document: &Document,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
    ) -> RuleCandidateIndex {
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.BuildRuleCandidateIndex");
        trace.set("sheets", sheets.len() as f64);
        let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
        let mut index = RuleCandidateIndex {
            targets: std::array::from_fn(|_| RuleCandidateBuckets::default()),
            locations: Vec::new(),
            matching_may_report_diagnostics: false,
        };
        let mut order = 0;
        let mut indexed_rules = 0usize;
        let mut indexed_selectors = 0usize;
        for (sheet_index, &(sheet, _)) in sheets.iter().enumerate() {
            for (rule_index, rule) in sheet.rules.iter().enumerate() {
                order += 1;
                // locations stays aligned with document source order. Retained
                // signatures and cascade ordering use the same rule identity.
                index.locations.push((sheet_index, rule_index));
                indexed_rules += 1;
                index.matching_may_report_diagnostics |=
                    !rule.scope_conditions.is_empty() || !rule.container_conditions.is_empty();
                let variant = (quirks, !rule.scope_conditions.is_empty());
                self.EnsureCompiledSelectors(&rule.selector_text, &rule.scope_conditions, quirks);
                if let Some(selectors) = self
                    .style_selectors
                    .get(rule.selector_text.as_str())
                    .and_then(|variants| variants.get(&variant))
                {
                    indexed_selectors += selectors.len();
                    for selector in selectors {
                        index.targets[RuleCandidateIndex::Target(selector.pseudo)]
                            .Add(order, &selector.bucket);
                    }
                }
            }
        }
        trace.set("rules", order as f64);
        trace.set("indexed_rules", indexed_rules as f64);
        trace.set("indexed_selectors", indexed_selectors as f64);
        index
    }

    // Kept for the retained-signature tests; InvalidateStyle sends every
    // candidate straight to recalc (see StyleEngine.InvalidateCandidates).
    #[cfg(test)]
    pub(super) fn CandidateRequiresRecalc(
        &mut self,
        document: &Document,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        context_unchanged: bool,
        non_rule_context_unchanged: bool,
        ordinary_complete: bool,
    ) -> bool {
        if document.ResolvedStyleFor(index).is_none_or(|resolved| {
            unsafe { resolved.computed_style_owner.Get().as_ref() }
                .is_some_and(|style| style.IsEnsuredInDisplayNone())
        }) {
            return true;
        }
        // ApplyRuleSetChanges already invalidated this candidate. If its old
        // rule signature cannot be compared in the new context, no matching
        // prepass can prove reuse: normal style resolution is required. Keep
        // the empty/empty exception below, but do not match and discard rules
        // merely to discover the context mismatch a second time.
        let Some(old) = self.matches.get(&index) else {
            return true;
        };
        if !context_unchanged && !(non_rule_context_unchanged && old.values.is_empty()) {
            return true;
        }
        if context_unchanged
            && environment_variables.is_none()
            && OrdinarySignatureElement(document, index)
            && self.matches.get(&index).is_none_or(|old| !old.complete)
            && self
                .rule_candidate_index
                .as_ref()
                .is_some_and(|index| !index.matching_may_report_diagnostics)
        {
            // Full resolution is already required without a complete retained
            // signature. Do not build and discard a prepass result; the computed style
            // resolver still runs.
            return true;
        }
        let current = self.MatchingRules(
            document,
            index,
            media,
            sheets,
            None,
            None,
            environment_variables,
        );
        let current = RetainedRuleSignature::new(
            current,
            ordinary_complete && OrdinarySignatureElement(document, index),
        );
        self.matches.get(&index).is_none_or(|old| {
            // Rule identities never compare across a reparsed revision. The
            // only safe exception is no matched rules in either certified flat
            // sheet; there are then neither rule values nor global inputs.
            let comparable = context_unchanged
                || (non_rule_context_unchanged
                    && old.values.is_empty()
                    && current.values.is_empty());
            !comparable || !old.Equivalent(&current)
        })
    }

    pub(super) fn MatchingRules(
        &mut self,
        document: &Document,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        computed_style: Option<&NodeComputedStyleMap>,
        custom: Option<&NodeCustomPropertiesMap>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) -> Vec<(
        crate::resolver::style_resolver::MatchedRuleIdentity,
        u32,
        u32,
    )> {
        let selector_session = self.selectors.borrow_mut().BindDocument(document);
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(&values);
        let mut matches = vec![];
        let document_scope = document.TreeScopeRoot(index) == document.Root();
        if document_scope && self.rule_candidate_index.is_none() {
            self.rule_candidate_index = Some(self.BuildRuleCandidateIndex(document, sheets));
        }
        let had_index = document_scope && self.rule_candidate_index.is_some();
        let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
        let work = if had_index {
            let candidate_index = self.rule_candidate_index.as_ref().unwrap();
            candidate_index
                .CandidatesForElement(document, index, quirks)
                .into_iter()
                .map(|order| {
                    let (sheet, rule) = candidate_index.locations[order - 1];
                    (order, sheet, rule)
                })
                .collect::<Vec<_>>()
        } else {
            let mut work = Vec::new();
            let mut order = 0;
            for (sheet_index, &(sheet, _)) in sheets.iter().enumerate() {
                for rule_index in 0..sheet.rules.len() {
                    order += 1;
                    work.push((order, sheet_index, rule_index));
                }
            }
            work
        };
        for (order, sheet_index, rule_index) in work {
            let (sheet, origin) = sheets[sheet_index];
            let rule_identity = sheet
                .ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
                .and_then(|typed| typed.ProjectedRuleIdentity(rule_index))
                .unwrap_or(order);
            let rule_identity =
                crate::resolver::style_resolver::MatchedRuleIdentity {
                    sheet_identity: sheet.Identity(),
                    sheet_revision: sheet.Revision(),
                    rule_identity,
                };
            if origin == CascadeOrigin::kUserAgent
                && !UserAgentSheetAppliesToDocument(
                    sheet,
                    document,
                    media,
                    document.Node(index).Namespace(),
                )
            {
                continue;
            }
            let rule = &sheet.rules[rule_index];
            if !ContainerConditionsMatch(
                document,
                index,
                media,
                &rule.container_conditions,
                &self.container_states,
                Some(&self.property_registry),
                &self.custom_properties,
                computed_style,
                custom,
                environment_variables,
                &mut self.diagnostics,
            ) {
                continue;
            }
            let media_matches = rule.media_conditions.iter().all(|condition| {
                // Probe before inserting: a hit must not clone the source
                // text key for every candidate rule.
                let query = match self.media_query_cache.get(condition) {
                    Some(query) => query.clone(),
                    None => self
                        .media_query_cache
                        .entry(condition.clone())
                        .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                        .clone(),
                };
                evaluator.Eval(query.as_ref())
            });
            if media_matches {
                // One compiled-selector lookup per rule, then every pseudo
                // target reads the same list (RuleData holds its compiled
                // selector; ElementRuleCollector never re-resolves it per
                // pseudo request).
                self.EnsureCompiledSelectors(&rule.selector_text, &rule.scope_conditions, quirks);
                let variant = (quirks, !rule.scope_conditions.is_empty());
                let Some(selectors) = self
                    .style_selectors
                    .get(rule.selector_text.as_str())
                    .and_then(|variants| variants.get(&variant))
                else {
                    continue;
                };
                for (target, pseudo) in std::iter::once(None)
                    .chain(PseudoStyleKind::MATCH_TARGETS.into_iter().map(Some))
                    .enumerate()
                {
                    if !selectors.iter().any(|selector| {
                        selector.pseudo == pseudo
                            && selector.bucket.Matches(document, index, quirks)
                    }) {
                        continue;
                    }
                    if let Some((specificity, proximity)) = BestSelectorSpecificity(
                        &self.selectors,
                        document,
                        index,
                        selectors,
                        pseudo,
                        &rule.scope_conditions,
                        sheet.owner_node_id,
                        Some(&selector_session),
                    ) {
                        matches.push((
                            rule_identity,
                            specificity | ((target as u32) << 24),
                            proximity,
                        ));
                    }
                }
            }
        }
        matches
    }

    // cpp: RuleSet::AddRuleToRuleSet. Selector compilation and bucketing are
    // independent of whether the rule's media/container condition matches the
    // current frame. Otherwise inactive responsive rules become universal
    // candidates and are reconsidered for every element on large documents.
    pub(super) fn EnsureCompiledSelectors(
        &mut self,
        text: &str,
        scopes: &[cssom::CSSStyleScope],
        quirks: bool,
    ) {
        let variant = (quirks, !scopes.is_empty());
        if self
            .style_selectors
            .get(text)
            .is_some_and(|variants| variants.contains_key(&variant))
        {
            return;
        }
        let selectors =
            CSSSelectorList::AdoptSelectorVector(CSSSelectorParser::ParseSelectorWithOptions(
                &foundation::String::from(text),
                &SelectorParserContext { html: true, quirks },
                if scopes.is_empty() {
                    crate::parser::css_nesting_type::CSSNestingType::kNone
                } else {
                    crate::parser::css_nesting_type::CSSNestingType::kScope
                },
                &Default::default(),
            ));
        let mut compiled = vec![];
        for complex in selectors.ComplexSelectors() {
            let mut simple: Vec<_> = complex.SimpleSelectors().cloned().collect();
            let positions: Vec<_> = simple
                .iter()
                .enumerate()
                .filter(|(_, selector)| selector.Match() == MatchType::kPseudoElement)
                .map(|(index, _)| index)
                .collect();
            let kind = if positions.is_empty() {
                None
            } else {
                let compound_end = simple
                    .iter()
                    .position(|selector| selector.Relation() != RelationType::kSubSelector)
                    .unwrap_or(simple.len() - 1);
                let kind = match positions.as_slice() {
                    [position] if *position == compound_end => {
                        match simple[*position].GetPseudoType() {
                            PseudoType::kPseudoBefore => Some(PseudoStyleKind::Before),
                            PseudoType::kPseudoAfter => Some(PseudoStyleKind::After),
                            PseudoType::kPseudoFirstLetter => Some(PseudoStyleKind::FirstLetter),
                            PseudoType::kPseudoPlaceholder => Some(PseudoStyleKind::Placeholder),
                            PseudoType::kPseudoMarker => Some(PseudoStyleKind::Marker),
                            PseudoType::kPseudoBackdrop => Some(PseudoStyleKind::Backdrop),
                            PseudoType::kPseudoScrollMarker => Some(PseudoStyleKind::ScrollMarker),
                            // ::scroll-marker-group styles both owners
                            // (GetPseudoIdForStyling); the After entry is
                            // compiled below.
                            PseudoType::kPseudoScrollMarkerGroup => {
                                Some(PseudoStyleKind::ScrollMarkerGroupBefore)
                            }
                            _ => None,
                        }
                    }
                    [originating, marker]
                        if *marker == compound_end
                            && *marker == *originating + 1
                            && simple[*marker].GetPseudoType() == PseudoType::kPseudoMarker =>
                    {
                        match simple[*originating].GetPseudoType() {
                            PseudoType::kPseudoBefore => Some(PseudoStyleKind::BeforeMarker),
                            PseudoType::kPseudoAfter => Some(PseudoStyleKind::AfterMarker),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if kind.is_none() {
                    continue;
                }
                // Remove from the tail inward. Transferring each removed
                // selector's relation preserves the combinator that connected
                // the original subject compound to its left-hand complex.
                for &position in positions.iter().rev() {
                    let removed = simple.remove(position);
                    if position > 0 {
                        simple[position - 1].SetRelation(removed.Relation());
                    }
                }
                kind
            };
            if simple.is_empty() {
                simple = CSSSelectorParser::ParseSelector(
                    &foundation::String::from("*"),
                    &SelectorParserContext { html: true, quirks },
                );
            }
            for selector in &mut simple {
                selector.SetLastInComplexSelector(false);
                selector.SetLastInSelectorList(false);
            }
            simple.last_mut().unwrap().SetLastInComplexSelector(true);
            let group_after_subject = (kind == Some(PseudoStyleKind::ScrollMarkerGroupBefore))
                .then(|| CSSSelectorList::AdoptSelectorVector(simple.clone()));
            let compiled_subject = CSSSelectorList::AdoptSelectorVector(simple);
            if crate::rule_set_invalidation::UnsupportedParsedFeature(
                &compiled_subject.CopySelectors(),
            )
            .is_some()
            {
                continue;
            }
            let bucket = SelectorBucketForSubject(compiled_subject.as_ref());
            compiled.push(StyleSelector {
                compiled_subject,
                pseudo: kind,
                specificity: complex.Specificity(),
                bucket,
            });
            if let Some(compiled_subject) = group_after_subject {
                let bucket = SelectorBucketForSubject(compiled_subject.as_ref());
                compiled.push(StyleSelector {
                    compiled_subject,
                    pseudo: Some(PseudoStyleKind::ScrollMarkerGroupAfter),
                    specificity: complex.Specificity(),
                    bucket,
                });
            }
        }
        self.style_selectors
            .entry(text.to_owned())
            .or_default()
            .insert(variant, compiled);
    }
}

/// The best (specificity, proximity) among `selectors` compiled for `pseudo`
/// that match `index`: SelectorChecker::Match per complex selector of one
/// RuleData list (element_rule_collector.cc CollectMatchingRulesForList).
#[allow(clippy::too_many_arguments)]
pub(super) fn BestSelectorSpecificity(
    selector_state: &RefCell<SelectorDocumentState>,
    document: &Document,
    index: usize,
    selectors: &[StyleSelector],
    pseudo: Option<PseudoStyleKind>,
    scopes: &[cssom::CSSStyleScope],
    owner_node_id: u64,
    session: Option<&Rc<SelectorDocument<'_>>>,
) -> Option<(u32, u32)> {
    let mut specificity = None;
    for selector in selectors.iter().filter(|s| s.pseudo == pseudo) {
        let matched = if scopes.is_empty() {
            Ok(session
                .map(|session| {
                    session.MatchingCompiledSpecificity(index, &selector.compiled_subject)
                })
                .unwrap_or_else(|| {
                    selector_state.borrow_mut().MatchingCompiledSpecificity(
                        document,
                        index,
                        &selector.compiled_subject,
                    )
                })
                .map(|_| u32::MAX))
        } else {
            selector_state
                .borrow_mut()
                .MatchingScopedSpecificity(
                    document,
                    index,
                    &selector.compiled_subject,
                    scopes,
                    owner_node_id,
                )
                .map(|m| m.map(|m| m.proximity))
        };
        match matched {
            Ok(Some(proximity)) => {
                let candidate = (selector.specificity, proximity);
                if specificity.is_none_or(|old: (u32, u32)| {
                    (candidate.0, std::cmp::Reverse(candidate.1))
                        > (old.0, std::cmp::Reverse(old.1))
                }) {
                    specificity = Some(candidate);
                }
            }
            // This is an invalidation signature probe. Unsupported selector
            // state already keeps the retained signature incomplete; it is
            // not a second style-resolution diagnostic channel.
            Err(_) => {}
            _ => {}
        }
    }
    specificity
}
