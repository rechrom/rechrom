// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Select the active sheets for a tree scope and collect their matching rules.
use super::*;

/// StyleSheetCollection / ScopedStyleResolver (style_engine.cc:290-316).
/// StyleSheetRequest owns the common UA prefix. Every subsequent occurrence
/// belongs to one TreeScope, including repeated adoptions of the same sheet.
/// Store positions only. A scope without author rules needs no entry.
#[derive(Default)]
pub(super) struct ScopedSheetIndex {
    ua_count: usize,
    authors: TrustedIdentityHashMap<usize, Vec<usize>>,
}

impl ScopedSheetIndex {
    pub(super) fn new(scopes: &[Option<usize>]) -> Self {
        let mut index = Self::default();
        for (position, &scope) in scopes.iter().enumerate() {
            if let Some(root) = scope {
                index.authors.entry(root).or_default().push(position);
            } else {
                debug_assert_eq!(position, index.ua_count);
                index.ua_count += 1;
            }
        }
        index
    }

    pub(super) fn DocumentOnly(&self, root: usize) -> bool {
        self.authors.is_empty() || (self.authors.len() == 1 && self.authors.contains_key(&root))
    }

    pub(super) fn ForScope<'a>(&'a self, active: &'a SheetList, root: usize) -> ScopedSheets<'a> {
        ScopedSheets {
            active,
            index: self,
            authors: self.authors.get(&root).map_or(&[], Vec::as_slice),
        }
    }

    // Compare each scope in local cascade order. Inserting a sheet in one
    // shadow root may shift every subsequent position in the flat list.
    pub(super) fn ChangedScopes(
        &self,
        active: &SheetList,
        old: &Self,
        previous: &SheetList,
    ) -> HashSet<usize> {
        let mut changed = HashSet::new();
        for (&root, positions) in &self.authors {
            let same = old.authors.get(&root).is_some_and(|before| {
                before.len() == positions.len()
                    && before.iter().zip(positions).all(|(&a, &b)| previous[a] == active[b])
            });
            if !same {
                changed.insert(root);
            }
        }
        if !std::ptr::eq(self, old) {
            for &root in old.authors.keys() {
                if !self.authors.contains_key(&root) {
                    changed.insert(root);
                }
            }
        }
        changed
    }
}

/// RuleSetInput indices are local to the UA prefix followed by this scope's
/// author sheets. Resolve a match against the same occurrence that supplied it.
#[derive(Clone, Copy)]
pub(super) struct ScopedSheets<'a> {
    active: &'a SheetList,
    index: &'a ScopedSheetIndex,
    authors: &'a [usize],
}

impl<'a> ScopedSheets<'a> {
    fn len(self) -> usize {
        self.index.ua_count + self.authors.len()
    }

    fn at(self, index: usize) -> (&'a CSSStyleSheet, CascadeOrigin) {
        let position = if index < self.index.ua_count {
            index
        } else {
            self.authors[index - self.index.ua_count]
        };
        let (sheet, origin) = &self.active[position];
        (sheet.as_ref(), *origin)
    }
}

/// The retained parsed MediaQuerySet of an owner media condition (Blink
/// keeps it on the owner's MediaQuerySet). Looked up by borrow first: a
/// per-element request allocates no key for a condition already parsed.
pub(super) fn CachedMediaQuerySet<V>(
    cache: &mut HashMap<std::string::String, Rc<V>>,
    condition: &str,
    parse: impl FnOnce() -> V,
) -> Rc<V> {
    if let Some(query) = cache.get(condition) {
        return query.clone();
    }
    cache
        .entry(condition.to_owned())
        .or_insert_with(|| Rc::new(parse()))
        .clone()
}

pub(super) struct MatchedRule {
    /// DefaultPseudoElementStyle is admitted only for an actual pseudo style
    /// request; its defaults do not advertise author pseudos on the origin.
    pub(super) user_agent_pseudo_sheet: bool,
    pub(super) specificity: u32,
    pub(super) proximity: u32,
    pub(super) rule_identity: crate::resolver::style_resolver::MatchedRuleIdentity,
    /// Exact entry emitted by SortAndTransferMatchedRules.
    pub(super) transferred: Option<crate::resolver::match_result::MatchedProperties>,
}

pub(super) struct CollectedRules {
    pub(super) serialization_declarations:
        Vec<crate::serialization_style_query::SerializationDeclaration>,
    pub(super) rules: Vec<MatchedRule>,
}

pub(super) fn ConsumeMatchedRuleCollection(
    stats: &mut TranslatedRuleShadowStats,
    sheets: ScopedSheets<'_>,
    rule_sets_consulted: usize,
    _tree_scope_root: Option<usize>,
    collection: matching::element_rule_collector::RuleMatchCollection,
    direct_rules: &mut Vec<MatchedRule>,
    serialization_declarations: &mut Vec<
        crate::serialization_style_query::SerializationDeclaration,
    >,
) {
    serialization_declarations.extend(collection.serialization_declarations);
    let report = collection.report;
    stats.rule_sets_consulted += rule_sets_consulted;
    stats.translated_collector_calls += report.collector_invocations;
    stats.translated_property_sets_transferred += report.transferred_property_sets;
    stats.translated_property_sets_consumed += collection.rules.len();
    stats.candidates_considered += report.candidates_considered;
    stats.selector_matches += report.selector_matches;
    for transferred in collection.rules {
        stats.typed_declarations_used += 1;
        let sheet = sheets.at(transferred.sheet_index).0;
        direct_rules.push(MatchedRule {
            user_agent_pseudo_sheet: transferred.matched.data_.origin == CascadeOrigin::kUserAgent
                && sheet.UserAgentStyleSheetRole()
                    == Some(CSSUserAgentStyleSheetRole::kMarker),
            specificity: transferred.specificity,
            proximity: transferred.proximity,
            rule_identity: crate::resolver::style_resolver::MatchedRuleIdentity {
                sheet_identity: sheet.Identity(),
                sheet_revision: sheet.Revision(),
                rule_identity: transferred.rule_identity,
            },
            transferred: Some(transferred.matched),
        });
    }
}

/// `StyleResolver::ForEachUARulesForElement` selects exactly one namespace
/// default sheet before matching. Preserve that owner boundary so MathML's
/// universal rules do not leak into HTML/SVG and SVG tag rules cannot match
/// same-named elements outside the SVG namespace.
pub(super) fn UserAgentSheetAppliesToDocument(
    sheet: &CSSStyleSheet,
    document: &StyleDocument,
    media: &MediaValuesCachedData,
    namespace: DOMNamespace,
) -> bool {
    match sheet.UserAgentStyleSheetRole() {
        Some(CSSUserAgentStyleSheetRole::kHTML) => namespace == DOMNamespace::kHTML,
        Some(CSSUserAgentStyleSheetRole::kHTMLQuirks) => {
            namespace == DOMNamespace::kHTML
                && document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks
        }
        Some(CSSUserAgentStyleSheetRole::kForcedColors) => {
            namespace == DOMNamespace::kHTML
                && media.forced_colors == crate::media_queries::forced_colors::ForcedColors::kActive
        }
        // CSSDefaultStyleSheets::marker_style_sheet_ is selected by pseudo
        // request rather than originating-element namespace. Its selectors
        // restrict the sheet to ::marker (including nested marker forms).
        Some(CSSUserAgentStyleSheetRole::kMarker | CSSUserAgentStyleSheetRole::kOverscroll) => true,
        Some(CSSUserAgentStyleSheetRole::kFullscreen) => document.Query(document.Root()).DocumentInfo().has_fullscreen_elements,
        Some(CSSUserAgentStyleSheetRole::kMediaControls) => namespace == DOMNamespace::kHTML,
        Some(CSSUserAgentStyleSheetRole::kSVG) => namespace == DOMNamespace::kSVG,
        Some(CSSUserAgentStyleSheetRole::kMathML) => namespace == DOMNamespace::kMathML,
        // Untyped UA input is the HTML default supplied by standalone callers.
        // Browser-owned sheets always carry an explicit role.
        None => true,
    }
}

/// The slot of CollectRules' per-origin RuleSet input lists for `origin`:
/// StyleResolver::MatchUARules, MatchUserRules and MatchAuthorRules
/// (style_resolver.cc:715-879) each match one origin's sheets.
fn CollectRulesOriginSlot(origin: CascadeOrigin) -> Option<usize> {
    match origin {
        CascadeOrigin::kUserAgent => Some(0),
        CascadeOrigin::kUser => Some(1),
        CascadeOrigin::kAuthor => Some(2),
        _ => None,
    }
}

/// cpp: ScopedStyleResolver::ForEachImplicitScopeTrigger
/// (scoped_style_resolver.cc:453-485) / ImplicitScopeTrigger. Blink reaches a
/// sheet's owner parent (or the adopting TreeScope's host) only from
/// StyleScopeData::TriggersScope, i.e. only for a RuleSet holding an implicit
/// @scope. ImplicitScopeRoots ignores the trigger of every other RuleSet, so
/// it is not computed for them: no owner-node lookup or
/// ParentOrShadowHostElement walk per sheet per request.
fn ImplicitScopeTriggerForRuleSet(
    document: &StyleDocument,
    sheet: &CSSStyleSheet,
    rule_set: &crate::rule_set::RuleSet,
    scope_root: usize,
) -> Option<usize> {
    let has_implicit_scope = rule_set.ScopeIntervals().iter().any(|interval| {
        let mut scope = interval.value.as_deref();
        while let Some(current) = scope {
            if current.IsImplicit() {
                return true;
            }
            scope = current.Parent();
        }
        false
    });
    if !has_implicit_scope {
        return None;
    }
    if document.StyleSheets().IsAdopted(sheet.Identity(), scope_root) {
        document.Traverse(scope_root, style_contracts::style_document::StyleRelation::ShadowHost).First()
    } else {
        document
            .FindNodeById(sheet.owner_node_id)
            .and_then(|owner| document.ParentOrShadowHostElement(owner))
    }
}

impl DocumentStyleEngine {
    pub(super) fn CollectRules(
        &mut self,
        document: &StyleDocument,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: ScopedSheets<'_>,
        pseudo: Option<PseudoStyleKind>,
        computed_style: Option<&NodeComputedStyleMap>,
        custom: Option<&NodeCustomPropertiesMap>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        serialization_scope: Option<crate::serialization_style_query::SerializationRuleScope>,
    ) -> Result<CollectedRules, DocumentStyleError> {
        // The ordinary cascade shares this collector with EditingStyle.
        let serialization_scope = if crate::editing_style::ENABLED {
            serialization_scope
        } else {
            None
        };
        let for_serialization = serialization_scope.is_some();
        let mut trace = trace_event::span("style_match", "StyleEngine.CollectRules");
        trace.set("node_id", document.Query(index).node.Id() as f64);
        trace.set("pseudo", pseudo.map_or(0, |kind| kind.Id().value()) as f64);
        trace.set("sheets", sheets.len() as f64);
        let node = document.Query(index).node;
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(&values);
        // cpp: StyleResolver::MatchAllRules (style_resolver.cc:715-879) walks
        // the TreeScope's retained ScopedStyleResolver sheets for each origin;
        // it builds no per-element set of rejected sheets. The owner media of
        // each sheet is evaluated where the sheet is visited below, and the
        // element's TreeScope root is read once, not once per sheet.
        let element_scope_root = document.TreeScopeRoot(index);
        // cpp: ElementRuleCollector / MatchResult keep their candidate vectors
        // as reused members. The per-origin RuleSet inputs are the engine's
        // retained buffers, emptied (keeping capacity) on every request and
        // returned to the engine below.
        let mut origin_inputs = std::mem::take(&mut self.collect_rules_origin_inputs);
        for inputs in origin_inputs.iter_mut() {
            inputs.clear();
        }
        let mut cascade_result = MatchResult::default();
        let mut direct_rules = Vec::new();
        let mut serialization_declarations = Vec::new();
        {
            let container_runtime = ContainerQueryEvaluator {
                engine: self.container_query.as_ref(),
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: computed_style,
                current_custom: custom,
                environment: environment_variables,
                registered: Some(&self.property_registry),
            };
            self.translated_rule_shadow_stats.elements_probed += 1;
            let pseudo_request = match pseudo {
                None => matching::element_rule_collector::StyleRequest::Element(),
                Some(PseudoStyleKind::BeforeMarker) => {
                    matching::element_rule_collector::StyleRequest::NestedPseudo(
                        PseudoId::kPseudoIdBefore,
                        PseudoId::kPseudoIdMarker,
                    )
                }
                Some(PseudoStyleKind::AfterMarker) => {
                    matching::element_rule_collector::StyleRequest::NestedPseudo(
                        PseudoId::kPseudoIdAfter,
                        PseudoId::kPseudoIdMarker,
                    )
                }
                // PseudoElement::CustomStyleForLayoutObject requests
                // GetPseudoIdForStyling (pseudo_element.cc:380-397).
                Some(pseudo) => matching::element_rule_collector::StyleRequest::Pseudo(
                    pseudo.StylingId(),
                    None,
                ),
            };
            // style_resolver.cc:1043-1048. Generated pseudo-elements use
            // the same host, slot, element and part scopes as their origin.
            // ::placeholder is a retained UA element, matched as such.
            let placeholder = pseudo_request.id == PseudoId::kPseudoIdPlaceholder;
            // Only placeholder styles need author sheets here. The other
            // author passes below visit their own TreeScope directly.
            let count = if placeholder { sheets.len() } else { sheets.index.ua_count };
            for sheet_index in 0..count {
                let (sheet, origin) = sheets.at(sheet_index);
                if serialization_scope.is_some_and(|scope| !scope.Includes(origin)) {
                    continue;
                }
                let key = (sheet.Identity(), sheet.Revision());
                let Some(typed) = self.typed_sheets.get(&key) else {
                    continue;
                };
                let expected_mode = if for_serialization && origin == CascadeOrigin::kUser {
                    Some(typed.contents.ParserContext().Mode())
                } else {
                    ExpectedSheetParserMode(document, origin)
                };
                let Some(expected_mode) = expected_mode else {
                    continue;
                };
                let Some(rule_set) = self.rule_set_cache.ActiveRules().RuleSetForSheet(sheet) else {
                    continue;
                };
                if typed.contents.ParserContext().Mode() != expected_mode {
                    continue;
                }
                if !sheet.owner_media_conditions.iter().all(|condition| {
                    let query = CachedMediaQuerySet(&mut self.media_query_cache, condition, || {
                        ParseMediaQuerySet(condition)
                    });
                    evaluator.Eval(query.as_ref())
                }) {
                    self.translated_rule_shadow_stats.skipped_owner_media += 1;
                    continue;
                }
                if origin == CascadeOrigin::kUserAgent
                    && !UserAgentSheetAppliesToDocument(sheet, document, media, node.Namespace())
                {
                    continue;
                }
                let Some(slot) = CollectRulesOriginSlot(origin) else {
                    continue;
                };
                origin_inputs[slot].push(matching::element_rule_collector::RuleSetInput {
                    sheet_index,
                    rule_set: rule_set.clone(),
                    implicit_scope_trigger: ImplicitScopeTriggerForRuleSet(
                        document,
                        sheet,
                        rule_set,
                        element_scope_root,
                    ),
                });
            }
            for origin in [CascadeOrigin::kUserAgent, CascadeOrigin::kUser] {
                if (origin == CascadeOrigin::kUser && !for_serialization)
                    || serialization_scope.is_some_and(|scope| !scope.Includes(origin))
                {
                    continue;
                }
                let inputs = &origin_inputs[CollectRulesOriginSlot(origin)
                    .expect("UA, user and author origins have input lists")];
                let collection =
                    matching::element_rule_collector::CollectRuleMatchesInto(
                        self.matching.as_ref(),
                        inputs,
                        document,
                        index,
                        &mut self.selectors.borrow_mut(),
                        origin,
                        &pseudo_request,
                        Some(&container_runtime),
                        &mut cascade_result,
                        for_serialization,
                        Some(&self.rule_set_input_preparations),
                    );
                ConsumeMatchedRuleCollection(
                    &mut self.translated_rule_shadow_stats,
                    sheets,
                    inputs.len(),
                    None,
                    collection,
                    &mut direct_rules,
                    &mut serialization_declarations,
                );
            }

            let element_request = matching::element_rule_collector::StyleRequest::Element();
            let (shadow_matching_index, shadow_request) = if placeholder {
                (document.Traverse(index, StyleRelation::InputPlaceholder).First(), &element_request)
            } else {
                (Some(index), &pseudo_request)
            };
            if let Some(shadow_matching_index) = shadow_matching_index.filter(|_| {
                serialization_scope.is_none_or(|scope| scope.Includes(CascadeOrigin::kAuthor))
            }) {
                // cpp: style_resolver.cc:946-955,969-1030. Part names are
                // retained across every OwnerShadowHost boundary. Each host's
                // exportparts map is applied before entering the next outer
                // TreeScope; absent maps terminate exposure.
                let part_rule_scopes = (!placeholder).then(|| {
                    matching::element_rule_collector::PartRuleScopes(document, index)
                });
                let current_part_names = part_rule_scopes
                    .as_ref()
                    .and_then(|scopes| scopes.first())
                    .map(|(_, names)| names.clone());

                let mut collect_scope = |
                    scope_root: usize,
                    pass: matching::element_rule_collector::ShadowRulePass,
                | {
                    let scope_sheets = sheets.index.ForScope(sheets.active, scope_root);
                    let mut inputs =
                        Vec::<matching::element_rule_collector::RuleSetInput>::new();
                    for sheet_index in scope_sheets.index.ua_count..scope_sheets.len() {
                        let (sheet, origin) = scope_sheets.at(sheet_index);
                        if origin != CascadeOrigin::kAuthor
                            || !sheet.owner_media_conditions.iter().all(|condition| {
                                let query = CachedMediaQuerySet(
                                    &mut self.media_query_cache,
                                    condition,
                                    || ParseMediaQuerySet(condition),
                                );
                                evaluator.Eval(query.as_ref())
                            })
                        {
                            continue;
                        }
                        let key = (sheet.Identity(), sheet.Revision());
                        let (Some(typed), Some(rule_set)) = (
                            self.typed_sheets.get(&key),
                            self.rule_set_cache.ActiveRules().RuleSetForSheet(sheet),
                        ) else {
                            continue;
                        };
                        if typed.contents.ParserContext().Mode() != DocumentParserMode(document) {
                            continue;
                        }
                        inputs.push(matching::element_rule_collector::RuleSetInput {
                            sheet_index,
                            rule_set: rule_set.clone(),
                            implicit_scope_trigger: ImplicitScopeTriggerForRuleSet(
                                document,
                                sheet,
                                rule_set,
                                scope_root,
                            ),
                        });
                    }
                    let collection =
                        matching::element_rule_collector::CollectShadowRuleMatchesInto(
                            self.matching.as_ref(),
                            &inputs,
                            document,
                            shadow_matching_index,
                            &mut self.selectors.borrow_mut(),
                            scope_root,
                            &pass,
                            shadow_request,
                            Some(&container_runtime),
                            &mut cascade_result,
                            for_serialization,
                            Some(&self.rule_set_input_preparations),
                        );
                    ConsumeMatchedRuleCollection(
                        &mut self.translated_rule_shadow_stats,
                        scope_sheets,
                        inputs.len(),
                        Some(if matches!(pass, matching::element_rule_collector::ShadowRulePass::ElementScope(_)) {
                            document.TreeScopeRoot(shadow_matching_index)
                        } else {
                            scope_root
                        }),
                        collection,
                        &mut direct_rules,
                        &mut serialization_declarations,
                    );
                };

                // cpp: style_resolver.cc:715-802,862-879,929-1031.
                if !placeholder {
                    if let Some(shadow_root) = document.Traverse(index, StyleRelation::ShadowRoot).First() {
                        collect_scope(
                            shadow_root,
                            matching::element_rule_collector::ShadowRulePass::Host,
                        );
                    }
                }

                // cpp: style_resolver.cc:737-802. For a retained UA shadow
                // pseudo (notably ::placeholder), resolver selection starts
                // from its originating host while selector matching remains
                // on the internal pseudo element.
                let mut slot_scopes = Vec::new();
                let mut seen_slots = HashSet::new();
                let mut slot = document.Traverse(index, StyleRelation::AssignedSlot).First();
                while let Some(current) = slot {
                    if !seen_slots.insert(current) {
                        break;
                    }
                    slot_scopes.push(document.TreeScopeRoot(current));
                    slot = document.Traverse(current, StyleRelation::AssignedSlot).First();
                }
                for scope_root in slot_scopes.into_iter().rev() {
                    collect_scope(
                        scope_root,
                        matching::element_rule_collector::ShadowRulePass::Slotted,
                    );
                }

                if !placeholder {
                    let element_scope = document
                        .TreeScopeRoot(document.Traverse(index, StyleRelation::CorrespondingSVGElement).First().unwrap_or(index));
                    collect_scope(
                        element_scope,
                        matching::element_rule_collector::ShadowRulePass::ElementScope(
                            document
                                .IsInShadowTree(index)
                                .then(|| current_part_names.clone())
                                .flatten(),
                        ),
                    );

                    for (scope_root, names) in part_rule_scopes.into_iter().flatten() {
                        collect_scope(
                            scope_root,
                            matching::element_rule_collector::ShadowRulePass::Part(names),
                        );
                    }
                }

                if placeholder {
                    let inputs = &origin_inputs[CollectRulesOriginSlot(CascadeOrigin::kAuthor)
                        .expect("author origin has an input list")];
                    let collection =
                        matching::element_rule_collector::CollectRuleMatchesInto(
                            self.matching.as_ref(),
                            inputs,
                            document,
                            index,
                            &mut self.selectors.borrow_mut(),
                            CascadeOrigin::kAuthor,
                            &pseudo_request,
                            Some(&container_runtime),
                            &mut cascade_result,
                            for_serialization,
                            Some(&self.rule_set_input_preparations),
                        );
                    ConsumeMatchedRuleCollection(
                        &mut self.translated_rule_shadow_stats,
                        sheets,
                        inputs.len(),
                        Some(document.TreeScopeRoot(index)),
                        collection,
                        &mut direct_rules,
                        &mut serialization_declarations,
                    );
                }
            }
        }
        // Return the emptied buffers (their capacity, not their RuleSet
        // references) to the engine for the next request.
        for inputs in origin_inputs.iter_mut() {
            inputs.clear();
        }
        self.collect_rules_origin_inputs = origin_inputs;
        debug_assert!(
            for_serialization || pseudo.is_some(),
            "CollectRules is the generated-pseudo inventory path"
        );
        if direct_rules.len() > u16::MAX as usize {
            return Err(DocumentStyleError::CascadeIndexOverflow);
        }
        debug_assert_eq!(
            direct_rules.len(),
            cascade_result.GetMatchedProperties().len()
        );
        Ok(CollectedRules {
            rules: direct_rules,
            serialization_declarations,
        })
    }

}

#[cfg(test)]
mod scope_tests {
    use super::*;

    #[test]
    fn scope_index_preserves_local_positions_and_diffs_only_changed_owners() {
        let ua = (Rc::new(CSSStyleSheet::default()), CascadeOrigin::kUserAgent);
        let shared = (Rc::new(CSSStyleSheet::default()), CascadeOrigin::kAuthor);
        let extra = (Rc::new(CSSStyleSheet::default()), CascadeOrigin::kAuthor);
        let before = Arc::new(vec![ua.clone(), shared.clone(), shared.clone()]);
        let after = Arc::new(vec![
            ua.clone(), extra, shared.clone(), shared.clone(), shared.clone(),
        ]);
        let old = ScopedSheetIndex::new(&[None, Some(1), Some(2)]);
        let new = ScopedSheetIndex::new(&[None, Some(1), Some(2), Some(1), Some(3)]);
        let empty = new.ForScope(&after, 4);
        assert_eq!(empty.len(), 1);
        assert!(std::ptr::eq(empty.at(0).0, ua.0.as_ref()));
        let first = new.ForScope(&after, 1);
        assert_eq!(first.len(), 3);
        assert!(std::ptr::eq(first.at(1).0, after[1].0.as_ref()));
        assert!(std::ptr::eq(first.at(2).0, shared.0.as_ref()));
        assert!(std::ptr::eq(new.ForScope(&after, 2).at(1).0, shared.0.as_ref()));
        assert_eq!(new.ChangedScopes(&after, &old, &before), HashSet::from([1, 3]));
        assert_eq!(old.ChangedScopes(&before, &new, &after), HashSet::from([1, 3]));
    }
}
