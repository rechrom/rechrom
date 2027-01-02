// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document-owned rule candidates, signature reuse and variable dependencies.
#![allow(non_snake_case)]
use style_model::css_selector_list::CSSSelectorListRef;
use foundation::StableSort;
use super::*;

pub(super) struct StyleSelector {
    pub(super) compiled_subject: CSSSelectorListRef,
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

pub(super) struct RuleCandidateIndex {
    pub(super) targets: [RuleCandidateBuckets; 1 + PseudoStyleKind::MATCH_TARGETS.len()],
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
        document: &StyleDocument,
        index: usize,
        quirks: bool,
    ) -> Vec<usize> {
        let node = document.Query(index).node;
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
        result.stable_sort();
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
            Some(PseudoStyleKind::FirstLine) => 12,
        }
    }
}

/// Proves that the retained RuleSet identities are a complete ordinary-element
/// match signature. This does not classify selector support or alter matching;
/// it only decides whether a prior signature may be reused after a rule change.
pub(super) fn OrdinaryMatchedRuleSignaturesAreComplete(
    sheet: &crate::parsed_style_sheet::ParsedStyleSheet,
    rule_set: &crate::rule_set::RuleSet,
    expected_rules: usize,
) -> bool {
    // AllRuleData includes every entry of these four buckets. A nonempty
    // bucket therefore always disqualifies the ordinary signature.
    if !rule_set.CuePseudoRules().is_empty()
        || !rule_set.ScrollbarRules().is_empty()
        || !rule_set.ActiveViewTransitionRules().is_empty()
        || !rule_set.UnboundedPseudoClassRules().is_empty()
    {
        return false;
    }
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

    // Count distinct rules during the completeness walk. A rule can occur
    // in multiple buckets, so counting RuleData entries would be incorrect.
    let mut seen = HashSet::new();
    rule_set.AllRuleData().all(|data| {
        seen.insert(Rc::as_ptr(data.Rule()) as usize);
        sheet.ProjectedRuleIndexForRetainedStyleRule(data.Rule())
            == Some(data.GetPosition() as usize)
            && data.Rule().Selectors().ComplexSelectors().count() == 1
            && !data.IsStartingStyle()
            && rule_set.ScopeForRule(data).is_none()
            && rule_set.ContainerQueriesForRule(data).is_none()
            && data.Rule().GetMixinParameterBindings().is_none()
            && data.Selector().SimpleSelectors().all(|selector| {
                selector.Match() != MatchType::kPseudoElement
                    && selector.SelectorList().is_none()
                    && !matches!(
                        selector.GetPseudoType(),
                        PseudoType::kPseudoHost | PseudoType::kPseudoHostContext
                    )
            })
    }) && seen.len() == expected_rules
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
    old.values.for_each_difference_by(
        &new.values,
        crate::resolver::style_builder::custom_properties::ComputedVariablesEquivalent,
        |name| {
            changed.insert(name.clone());
        },
    );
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
    document: &StyleDocument,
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
            let mut ancestor = document.Traverse(subject, StyleRelation::Parent).First();
            let mut matched = KleeneValue::kFalse;
            while let Some(index) = ancestor {
                let node = document.Query(index).node;
                ancestor = document.Traverse(index, StyleRelation::Parent).First();
                if node.Type() != DOMNodeType::kElement {
                    continue;
                }
                let style = computed_style
                    .and_then(|n| n.get(&index))
                    .and_then(|s| unsafe { s.Get().as_ref() })
                    .or_else(|| {
                        document
                            .Query(index).style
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
                let mut parent = ancestor;
                while let Some(index) = parent {
                    parent = document.Traverse(index, StyleRelation::Parent).First();
                    if document.Query(index).node.Type() == DOMNodeType::kElement {
                        root_index = index;
                    }
                }
                let root = computed_style
                    .and_then(|n| n.get(&root_index))
                    .and_then(|s| unsafe { s.Get().as_ref() })
                    .or_else(|| {
                        document
                            .Query(root_index).style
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
                let parent_custom = ancestor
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
    pub(super) fn BuildRuleCandidateIndex(
        &mut self,
        document: &StyleDocument,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
    ) -> RuleCandidateIndex {
        let mut trace = trace_event::span("style_rules", "StyleEngine.BuildRuleCandidateIndex");
        trace.set("sheets", sheets.len() as f64);
        let quirks = document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks;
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
        document: &StyleDocument,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        context_unchanged: bool,
        non_rule_context_unchanged: bool,
        ordinary_complete: bool,
    ) -> bool {
        if document.Query(index).style.is_none_or(|resolved| {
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
        document: &StyleDocument,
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
        let quirks = document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks;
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
                    document.Query(index).node.Namespace(),
                )
            {
                continue;
            }
            let rule = &sheet.rules[rule_index];
            if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) && !ContainerConditionsMatch(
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
                let query = CachedMediaQuerySet(&mut self.media_query_cache, self.style_sheets.as_ref(), condition);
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
                            PseudoType::kPseudoFirstLine => Some(PseudoStyleKind::FirstLine),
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
            if matching::selector_bucket::UnsupportedParsedFeature(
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
    document: &StyleDocument,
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
