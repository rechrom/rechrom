// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Select the active sheets for a tree scope and collect their matching rules.
use super::*;

/// cpp: style_engine.cc:290-316. The retained equivalent of one
/// StyleSheetCollection / ScopedStyleResolver per active TreeScope: UA sheets
/// are document-wide, author sheets stay in their owner scope. One pass over
/// the active sheets groups the author sheets by scope, so a style request
/// costs O(sheets + scopes x UA sheets) instead of rescanning every active
/// sheet for every TreeScope (each UA shadow root is one).
pub(super) fn ScopedSheetLists<'s>(
    document: &Document,
    active_sheets: &'s [(Rc<CSSStyleSheet>, CascadeOrigin)],
    active_sheet_scopes: &[Option<usize>],
) -> HashMap<usize, Vec<(&'s CSSStyleSheet, CascadeOrigin)>> {
    let tree_scopes = document.ActiveTreeScopes();
    let mut user_agent = Vec::new();
    let mut owned_by_scope = HashMap::<usize, Vec<(&'s CSSStyleSheet, CascadeOrigin)>>::new();
    let mut user_agent_follows_other = false;
    let mut seen_other = false;
    for ((sheet, origin), scope) in active_sheets.iter().zip(active_sheet_scopes.iter()) {
        if *origin == CascadeOrigin::kUserAgent {
            user_agent_follows_other |= seen_other;
            user_agent.push((sheet.as_ref(), *origin));
        } else {
            seen_other = true;
            if let Some(scope) = scope {
                owned_by_scope
                    .entry(*scope)
                    .or_default()
                    .push((sheet.as_ref(), *origin));
            }
        }
    }
    if user_agent_follows_other {
        // Keep the active-sheet order exactly when UA sheets are interleaved.
        return tree_scopes
            .into_iter()
            .map(|scope| {
                let owned = active_sheets
                    .iter()
                    .zip(active_sheet_scopes.iter())
                    .filter(|((_, origin), candidate)| {
                        *origin == CascadeOrigin::kUserAgent || **candidate == Some(scope)
                    })
                    .map(|((sheet, origin), _)| (sheet.as_ref(), *origin))
                    .collect::<Vec<_>>();
                (scope, owned)
            })
            .collect();
    }
    tree_scopes
        .into_iter()
        .map(|scope| {
            let authored = owned_by_scope.get(&scope).map_or(&[][..], Vec::as_slice);
            let mut owned = Vec::with_capacity(user_agent.len() + authored.len());
            owned.extend_from_slice(&user_agent);
            owned.extend_from_slice(authored);
            (scope, owned)
        })
        .collect()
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
    sheets: &[(&CSSStyleSheet, CascadeOrigin)],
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
        direct_rules.push(MatchedRule {
            user_agent_pseudo_sheet: transferred.matched.data_.origin == CascadeOrigin::kUserAgent
                && sheets[transferred.sheet_index].0.UserAgentStyleSheetRole()
                    == Some(CSSUserAgentStyleSheetRole::kMarker),
            specificity: transferred.specificity,
            proximity: transferred.proximity,
            rule_identity: crate::resolver::style_resolver::MatchedRuleIdentity {
                sheet_identity: sheets[transferred.sheet_index].0.Identity(),
                sheet_revision: sheets[transferred.sheet_index].0.Revision(),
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
    document: &Document,
    media: &MediaValuesCachedData,
    namespace: DOMNamespace,
) -> bool {
    match sheet.UserAgentStyleSheetRole() {
        Some(CSSUserAgentStyleSheetRole::kHTML) => namespace == DOMNamespace::kHTML,
        Some(CSSUserAgentStyleSheetRole::kHTMLQuirks) => {
            namespace == DOMNamespace::kHTML
                && document.GetCompatibilityMode() == CompatibilityMode::kQuirks
        }
        Some(CSSUserAgentStyleSheetRole::kForcedColors) => {
            namespace == DOMNamespace::kHTML
                && media.forced_colors == crate::media_queries::forced_colors::ForcedColors::kActive
        }
        // CSSDefaultStyleSheets::marker_style_sheet_ is selected by pseudo
        // request rather than originating-element namespace. Its selectors
        // restrict the sheet to ::marker (including nested marker forms).
        Some(CSSUserAgentStyleSheetRole::kMarker | CSSUserAgentStyleSheetRole::kOverscroll) => true,
        Some(CSSUserAgentStyleSheetRole::kFullscreen) => document.HasFullscreenElements(),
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
    document: &Document,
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
    if document.IsStyleSheetAdoptedByTreeScope(sheet.Identity(), scope_root) {
        document.AdoptedStyleSheetImplicitScopeTrigger(sheet.Identity(), scope_root)
    } else {
        document
            .FindNodeById(sheet.owner_node_id)
            .and_then(|owner| document.ParentOrShadowHostElement(owner))
    }
}

impl DocumentStyleEngine {
    pub(super) fn CollectRules(
        &mut self,
        document: &Document,
        index: usize,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        scoped_sheets: &HashMap<usize, Vec<(&CSSStyleSheet, CascadeOrigin)>>,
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
        let mut trace = browser_tracing::span("style_match", "StyleEngine.CollectRules");
        trace.set("node_id", document.Node(index).Id() as f64);
        trace.set("pseudo", pseudo.map_or(0, |kind| kind.Id().value()) as f64);
        trace.set("sheets", sheets.len() as f64);
        let node = document.Node(index);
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
            let container_runtime =
                crate::container_query_evaluator::ContainerQueryEvaluator {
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
            let defer_author_until_after_slotted = pseudo.is_some_and(|kind| {
                kind.Id()
                    == layout_style::style::computed_style_constants::PseudoId::kPseudoIdPlaceholder
            });
            // One pass over the active sheets sorts each applicable RuleSet
            // into its origin's input list (UA, user, author), in active-sheet
            // order, as the ScopedStyleResolver / CSSDefaultStyleSheets lists
            // StyleResolver::MatchUARules / MatchUserRules / MatchAuthorRules
            // iterate already are.
            for (sheet_index, &(sheet, origin)) in sheets.iter().enumerate() {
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
            for origin in [
                CascadeOrigin::kUserAgent,
                CascadeOrigin::kUser,
                CascadeOrigin::kAuthor,
            ] {
                if (origin == CascadeOrigin::kUser && !for_serialization)
                    || serialization_scope.is_some_and(|scope| !scope.Includes(origin))
                {
                    continue;
                }
                if origin == CascadeOrigin::kAuthor
                    && (pseudo.is_none() || defer_author_until_after_slotted)
                {
                    // Element author rules are scheduled with the shadow
                    // special buckets below. For ordinary elements this lets
                    // :host::part share the same transfer batch. For a
                    // retained ::placeholder implementation element, Blink
                    // matches slotted scopes first and the originating host's
                    // outer author scope second (style_resolver.cc:1043-1048).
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
                    (origin == CascadeOrigin::kAuthor).then(|| document.TreeScopeRoot(index)),
                    collection,
                    &mut direct_rules,
                    &mut serialization_declarations,
                );
            }

            let shadow_matching_index = if pseudo.is_none() {
                Some(index)
            } else if pseudo.is_some_and(|kind| {
                kind.Id() == layout_style::style::computed_style_constants::PseudoId::kPseudoIdPlaceholder
            }) {
                document.UAShadowPseudoElement(index, "-webkit-input-placeholder")
            } else {
                None
            };
            if let Some(shadow_matching_index) = shadow_matching_index.filter(|_| {
                serialization_scope.is_none_or(|scope| scope.Includes(CascadeOrigin::kAuthor))
            }) {
                // cpp: style_resolver.cc:946-955,969-1030. Part names are
                // retained across every OwnerShadowHost boundary. Each host's
                // exportparts map is applied before entering the next outer
                // TreeScope; absent maps terminate exposure.
                let part_rule_scopes = pseudo.is_none().then(|| {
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
                    let scope_sheets = scoped_sheets
                        .get(&scope_root)
                        .map_or(&[][..], Vec::as_slice);
                    let mut inputs =
                        Vec::<matching::element_rule_collector::RuleSetInput>::new();
                    for (sheet_index, &(sheet, origin)) in scope_sheets.iter().enumerate() {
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
                if pseudo.is_none() {
                    if let Some(shadow_root) = document.ShadowRoot(index) {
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
                let mut slot = document.AssignedSlot(index);
                while let Some(current) = slot {
                    if !seen_slots.insert(current) {
                        break;
                    }
                    slot_scopes.push(document.TreeScopeRoot(current));
                    slot = document.AssignedSlot(current);
                }
                for scope_root in slot_scopes.into_iter().rev() {
                    collect_scope(
                        scope_root,
                        matching::element_rule_collector::ShadowRulePass::Slotted,
                    );
                }

                if pseudo.is_none() {
                    let element_scope = document
                        .TreeScopeRoot(document.CorrespondingSVGElement(index).unwrap_or(index));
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

                if defer_author_until_after_slotted {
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
