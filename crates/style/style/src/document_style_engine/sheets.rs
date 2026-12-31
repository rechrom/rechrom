// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Active stylesheet collection, typed sheet and RuleSet synchronization and
//! media evaluation (Blink StyleEngine::UpdateActiveStyle,
//! StyleSheetCollection, ScopedStyleResolver::AppendActiveStyleSheets).
#![allow(non_snake_case)]
use super::*;

pub(super) type FunctionRegistryOwner = style_model::css_module_storage!(
    Functions, Rc<crate::parsed_style_sheet::ScopedFunctionRuleMap>
);

/// Inputs of the active-sheet global rule registries, and the @function
/// registry built from them.
pub(super) struct GlobalStyleInputs {
    pub(super) sheets: Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
    pub(super) scopes: Arc<Vec<Option<usize>>>,
    pub(super) media: MediaValuesCachedData,
    pub(super) function_registry: FunctionRegistryOwner,
    /// Whether any active rule carries @scope conditions.
    pub(super) has_scope_rules: bool,
    /// Whether a <scope-start> or <scope-end> selector of an active @scope
    /// rule depends on sibling or child structure (see
    /// StyleScopeHasStructuralFeatures).
    pub(super) structural_scope_rules: bool,
}

/// cpp: RuleInvalidationDataVisitor::UpdateFeaturesFromStyleScope
/// (rule_invalidation_data_visitor.cc:643-666). The features a scope's
/// <scope-start>/<scope-end> selectors contribute to the sibling, nth and
/// :has() invalidation that a child-list change schedules
/// (ContainerNode::CheckForSiblingStyleChanges, Element::CheckForEmptyStyleChange,
/// ScheduleInvalidationsForHasPseudoAffectedByInsertionOrRemoval): a sibling
/// combinator, a child-indexed pseudo-class, :empty or :has(), in the scope
/// or any enclosing scope, including inside nested selector lists.
pub(super) fn StyleScopeHasStructuralFeatures(scope: &crate::style_scope::StyleScope) -> bool {
    fn list_is_structural(list: &CSSSelectorList) -> bool {
        list.ComplexSelectors().any(|complex| {
            complex.SimpleSelectors().any(|simple| {
                matches!(
                    simple.Relation(),
                    RelationType::kDirectAdjacent | RelationType::kIndirectAdjacent
                ) || simple.IsChildIndexedSelector()
                    || matches!(
                        simple.GetPseudoType(),
                        PseudoType::kPseudoEmpty | PseudoType::kPseudoHas
                    )
                    || simple
                        .SelectorList()
                        .is_some_and(|nested| list_is_structural(&nested))
            })
        })
    }
    let mut current = Some(scope);
    while let Some(scope) = current {
        if scope.From().is_some_and(list_is_structural)
            || scope.To().is_some_and(list_is_structural)
        {
            return true;
        }
        current = scope.Parent();
    }
    false
}

/// RuleSet owners supplied to the translated StyleResolver entry. Chromium's
/// DefaultStyleSheets exposes distinct HTML, HTML-quirks, SVG and MathML UA
/// RuleSets and the scoped resolver supplies the active author RuleSets. CSSOM
/// retains the role on each UA sheet so this assembly can preserve those
/// owners without widening StyleEngine's public update boundary.
pub(super) struct ResolverRuleSets {
    pub(super) html_user_agent:
        crate::resolver::style_resolver::ActiveStyleSheetRuleSet,
    pub(super) html_quirks_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) forced_colors_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) overscroll_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) marker_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) fullscreen_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) svg_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) mathml_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) media_controls_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) forced_media_controls_user_agent:
        Option<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>,
    pub(super) author:
        Rc<Vec<crate::resolver::style_resolver::ActiveStyleSheetRuleSet>>,
}

/// cpp: StyleEngine::UpdateActiveStyle (style_engine.cc:829-836) rebuilds the
/// ScopedStyleResolver RuleSet owners only from
/// UpdateActiveStyleSheetsInShadow / UpdateActiveStyleSheetsInDocument, and
/// ScopedStyleResolver::AppendActiveStyleSheets keeps them until the active
/// sheets change. The assembled resolver bundle is retained the same way: it
/// is valid for exactly these active-sheet owners, this media environment and
/// this DOM structure (the implicit @scope triggers are the sheets' owner
/// parents). Any typed-sheet or RuleSet synchronization releases it.
pub(super) struct RetainedResolverRuleSets {
    pub(super) sheets: Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
    pub(super) scopes: Arc<Vec<Option<usize>>>,
    pub(super) media: MediaValuesCachedData,
    // Document::CollectionMembershipKey changes on every child-list,
    // shadow-root or ordinary attribute change, but not on a CSSOM inline
    // style write, so a per-frame `element.style` mutation keeps the bundle.
    pub(super) structure: (dom::Node, u64),
    pub(super) rule_sets: Rc<ResolverRuleSets>,
    // The one DOM-dependent input of the bundle: each assembled sheet's
    // implicit @scope trigger (ScopedStyleResolver::ImplicitScopeTrigger), as
    // (index into the active sheets, tree scope, trigger). A structure change
    // that leaves every trigger in place keeps the bundle, as Blink's
    // ScopedStyleResolver survives DOM mutations that do not change its
    // active sheets.
    pub(super) triggers: Vec<(usize, Option<usize>, Option<usize>)>,
    // Diagnostic counters the assembly would have reported, replayed on reuse.
    pub(super) rule_sets_consulted: usize,
    pub(super) skipped_owner_media: usize,
}

/// cpp: ScopedStyleResolver::ImplicitScopeTrigger (scoped_style_resolver.cc):
/// an adopted sheet's trigger is its adopting shadow host; otherwise the
/// owner node's parent (or shadow host) element.
pub(super) fn ActiveSheetImplicitScopeTrigger(
    document: &Document,
    sheet: &CSSStyleSheet,
    tree_scope_root: Option<usize>,
) -> Option<usize> {
    tree_scope_root
        .and_then(|scope| document.AdoptedStyleSheetImplicitScopeTrigger(sheet.Identity(), scope))
        .or_else(|| {
            document
                .FindNodeById(sheet.owner_node_id)
                .and_then(|owner| document.ParentOrShadowHostElement(owner))
        })
}

// Layout owns the renderer input projection. Style passes the same immutable
// Chromium ComputedStyle owner across this boundary and retains no separate
// conversion algorithm.
pub(super) fn DocumentParserMode(document: &Document) -> CSSParserMode {
    if document.GetCompatibilityMode() == dom::persistent_document::CompatibilityMode::kQuirks {
        CSSParserMode::kHTMLQuirksMode
    } else {
        CSSParserMode::kHTMLStandardMode
    }
}

pub(super) fn ExpectedSheetParserMode(
    document: &Document,
    origin: CascadeOrigin,
) -> Option<CSSParserMode> {
    match origin {
        CascadeOrigin::kUserAgent => Some(CSSParserMode::kUASheetMode),
        CascadeOrigin::kAuthor => Some(DocumentParserMode(document)),
        _ => None,
    }
}

pub(super) fn MediaDiffersOnlyByViewport(
    previous: &MediaValuesCachedData,
    current: &MediaValuesCachedData,
) -> bool {
    if previous == current {
        return false;
    }
    let mut normalized = previous.clone();
    normalized.viewport_width = current.viewport_width;
    normalized.viewport_height = current.viewport_height;
    normalized.small_viewport_width = current.small_viewport_width;
    normalized.small_viewport_height = current.small_viewport_height;
    normalized.large_viewport_width = current.large_viewport_width;
    normalized.large_viewport_height = current.large_viewport_height;
    normalized.dynamic_viewport_width = current.dynamic_viewport_width;
    normalized.dynamic_viewport_height = current.dynamic_viewport_height;
    normalized == *current
}

use crate::active_style_sheets::SheetQueryMetadata;

pub(super) type RetainedRuleSet =
    Rc<crate::rule_set::RuleSet>;

pub(super) fn RuleSetDifference(
    old: &RetainedRuleSet,
    new: &RetainedRuleSet,
) -> RetainedRuleSet {
    use crate::rule_set::{RuleSet, StyleRuleIdentitySet};

    let old_identities = old
        .AllRuleData()
        .map(|data| Rc::as_ptr(data.Rule()) as usize)
        .collect::<foundation::TrustedIdentityHashSet<_>>();
    let new_identities = new
        .AllRuleData()
        .map(|data| Rc::as_ptr(data.Rule()) as usize)
        .collect::<foundation::TrustedIdentityHashSet<_>>();
    let old_only = old
        .AllRuleData()
        .filter(|data| !new_identities.contains(&(Rc::as_ptr(data.Rule()) as usize)))
        .map(|data| data.Rule().clone())
        .collect::<StyleRuleIdentitySet>();
    let new_only = new
        .AllRuleData()
        .filter(|data| !old_identities.contains(&(Rc::as_ptr(data.Rule()) as usize)))
        .map(|data| data.Rule().clone())
        .collect::<StyleRuleIdentitySet>();
    let mut difference = RuleSet::new();
    difference.AddFilteredRulesFromOtherSet(old, &old_only);
    difference.AddFilteredRulesFromOtherSet(new, &new_only);
    // cpp: RuleSetDiff::CreateDiffRuleset. RuleMap's insertion indices are
    // bucket numbers until compaction; both the invalidation inventory and
    // ElementRuleCollector require contiguous, indexed selector buckets.
    difference.CompactRulesIfNeeded();
    Rc::new(difference)
}

fn LayerOrderChanged(
    old: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    new: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
) -> bool {
    fn layers(
        sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    ) -> impl Iterator<Item = (&CascadeOrigin, &std::string::String)> {
        sheets.iter().flat_map(|(s, o)| s.layer_order.iter().map(move |n| (o, n)))
    }
    layers(old).ne(layers(new))
}

pub(super) fn ChangedRuleSetSheetIdentities(
    old: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    new: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    old_rules: &[Option<RetainedRuleSet>],
    current_rules: &TrustedIdentityHashMap<(u64, u64), RetainedRuleSet>,
) -> Option<HashSet<(u64, u64)>> {
    use crate::active_style_sheets::{ActiveStyleSheet, ChangedRuleSets, CompareActiveStyleSheets};
    // Layer reordering retains the existing full invalidation boundary.
    if LayerOrderChanged(old, new) {
        return None;
    }
    if old_rules.len() != old.len() {
        return None;
    }
    let mut owners = HashMap::<(u64, u64, u8), (&CSSStyleSheet, Rc<SheetQueryMetadata>)>::new();
    let mut old_entries = Vec::with_capacity(old.len());
    let mut new_entries = Vec::with_capacity(new.len());
    // The two lists share an owner only for equal sheets at the same origin.
    // Borrow the input sheets and retain each RuleSet just once per entry.
    for (sheets, entries, previous) in [
        (old, &mut old_entries, true),
        (new, &mut new_entries, false),
    ] {
        for (index, (sheet, origin)) in sheets.iter().enumerate() {
            let id = (sheet.Identity(), sheet.Revision());
            let rules = if previous {
                old_rules.get(index)?.as_ref()?
            } else {
                current_rules.get(&id)?
            };
            let key = (id.0, id.1, *origin as u8);
            let owner = match owners.get(&key) {
                Some((old, owner)) if *old == sheet.as_ref() => owner.clone(),
                _ => {
                    let metadata = Rc::new(SheetQueryMetadata {
                        queries: !sheet.owner_media_conditions.is_empty()
                            || sheet.rules.iter().any(|r| !r.media_conditions.is_empty()),
                        unit_flags: rules.Features().media_query_result_flags.unit_flags,
                    });
                    owners.insert(key, (sheet, metadata.clone()));
                    metadata
                }
            };
            entries.push(ActiveStyleSheet::new(owner, Some(rules.clone())));
        }
    }
    let mut changed = ChangedRuleSets::default();
    CompareActiveStyleSheets(&old_entries, &new_entries, &mut changed);
    let mut identities = HashSet::new();
    for (sheets, entries) in [(old, old_entries), (new, new_entries)] {
        for ((sheet, _), entry) in sheets.iter().zip(entries) {
            if entry.rule_set.as_ref().is_some_and(|rules| changed.Contains(rules)) {
                identities.insert((sheet.Identity(), sheet.Revision()));
            }
        }
    }
    Some(identities)
}

pub(super) fn InlineSheetContentsKey(source: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hash);
    hash.finish()
}

pub(super) fn ChangedSheets(
    old: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    new: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
) -> Vec<usize> {
    if std::ptr::eq(old, new) {
        return vec![];
    }
    let layers_changed = LayerOrderChanged(old, new);
    (0..old.len().max(new.len()))
        .filter(|&i| layers_changed || old.get(i) != new.get(i))
        .collect()
}

impl DocumentStyleEngine {
    // Forget the owners derived from the synchronized typed sheets and
    // RuleSets. Every synchronization, including a scrollbar request for a
    // different active-sheet list, starts a new synchronized state.
    pub(super) fn InvalidateSynchronizedStyleSheets(&mut self) {
        self.synchronized_style_sheets = None;
        self.ordinary_signature_sheets_complete = None;
        self.retained_rule_collections = None;
        self.retained_resolver_batch = None;
        self.retained_resolver_rule_sets = None;
        self.rule_set_input_preparations.Clear();
    }

    pub(super) fn SynchronizeTypedSheets(
        &mut self,
        document: &Document,
        sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    ) {
        self.InvalidateSynchronizedStyleSheets();
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.SynchronizeTypedSheets");
        let mut inline_hits = 0;
        let active_keys = sheets
            .iter()
            .map(|(sheet, _)| (sheet.Identity(), sheet.Revision()))
            .filter(|(identity, _)| *identity != 0)
            .collect::<HashSet<_>>();
        // Old canonical contents must stay alive until new attachments have
        // consulted the weak text cache, including replacing all old owners.
        for (sheet, origin) in sheets {
            let key = (sheet.Identity(), sheet.Revision());
            let Some(expected_mode) = ExpectedSheetParserMode(document, *origin) else {
                continue;
            };
            if key.0 == 0
                || self
                    .typed_sheets
                    .get(&key)
                    .is_some_and(|typed| typed.contents.ParserContext().Mode() == expected_mode)
            {
                continue;
            }
            // owner_media_conditions is attachment metadata, outside the
            // parsed StyleSheetContents just as LinkStyle's media owner is in
            // Blink. RuleSet consumers must continue evaluating that outer
            // condition from CSSOM rather than treating this owner as merged.
            let transferred = sheet
                .ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
                .filter(|parsed| {
                    parsed.source.Utf8() == sheet.SourceText()
                        && parsed.contents.ParserContext().Mode() == expected_mode
                });
            let parsed = if let Some(transferred) = transferred {
                transferred
            } else {
                // A directly edited CSSOM projection deliberately invalidates
                // its source provenance. Do not build a typed owner from stale
                // text. The update fails at the required typed RuleSet boundary
                // until the CSSOM mutation API supplies a newly parsed revision.
                if !sheet.HasCurrentSource() {
                    continue;
                }
                self.typed_sheet_source_parses += 1;
                let owners = document.StyleSheetAllocators();
                let source = foundation::String::FromUtf8In(sheet.SourceText().as_bytes(), &owners.strings);
                Rc::new(crate::parsed_style_sheet::ParseStyleSheetIn(
                    &source, expected_mode, owners,
                ))
            };
            let parsed = if document
                .FindNodeById(sheet.owner_node_id)
                .is_some_and(|index| document.Node(index).IsStyleElement())
            {
                // Parser-delivered sheets already carry a typed backing and
                // bypass SynchronizeStyleSheets. They must consume the same
                // document-owned contents cache as DOM text replacements.
                let (parsed, hit) = self.InternInlineSheetContents(parsed);
                inline_hits += usize::from(hit);
                parsed
            } else {
                parsed
            };
            if parsed.diagnostics.iter().any(|diagnostic| {
                diagnostic.kind == crate::parsed_style_sheet::DiagnosticKind::Unsupported
            }) {
                self.diagnostics.push(DocumentStyleError::Unsupported(
                    "typed stylesheet contains unsupported syntax",
                ));
            }
            self.typed_sheets.insert(key, parsed);
        }
        self.typed_sheets.retain(|key, _| active_keys.contains(key));
        trace.set("inline_hits", inline_hits as f64);
    }

    // cpp: StyleEngine::FindStyleSheetContents / AddStyleSheetContents. CSSOM
    // attachment identity stays distinct; only immutable parse contents share.
    pub(super) fn InternInlineSheetContents(
        &mut self,
        parsed: Rc<crate::parsed_style_sheet::ParsedStyleSheet>,
    ) -> (
        Rc<crate::parsed_style_sheet::ParsedStyleSheet>,
        bool,
    ) {
        if !parsed.contents.IsCacheableForStyleElement() {
            return (parsed, false);
        }
        let source = parsed.source.Utf8();
        let key = InlineSheetContentsKey(&source);
        if let Some(cached) = self
            .inline_sheet_contents
            .get(&key)
            .and_then(std::rc::Weak::upgrade)
            .filter(|cached| {
                cached.contents.IsCacheableForStyleElement()
                    && cached.source.Utf8() == source
                    && cached.contents.ParserContext() == parsed.contents.ParserContext()
            })
        {
            return (cached, true);
        }
        self.inline_sheet_contents
            .insert(key, Rc::downgrade(&parsed));
        (parsed, false)
    }

    pub(super) fn SynchronizeTranslatedRuleSets(
        &mut self,
        sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
        media: &MediaValuesCachedData,
        owners: &cssom::StyleSheetAllocators,
    ) -> bool {
        self.InvalidateSynchronizedStyleSheets();
        let environment_changed = self.translated_rule_set_environment.as_ref() != Some(media);
        let viewport_only_change = self
            .translated_rule_set_environment
            .as_ref()
            .is_some_and(|previous| MediaDiffersOnlyByViewport(previous, media));
        let evaluator =
            crate::parsed_style_sheet::CachedMediaQueryEvaluator::FromCachedData(media);
        let forced_colors_evaluator =
            crate::parsed_style_sheet::CachedMediaQueryEvaluator::ForMediaType(
                "ua-forced-colors",
                media,
            );
        let owner_media_unchanged = viewport_only_change
            && self
                .translated_rule_set_environment
                .as_ref()
                .is_some_and(|previous| {
                    let previous_evaluator = crate::parsed_style_sheet::
                        CachedMediaQueryEvaluator::FromCachedData(previous);
                    sheets.iter().all(|(sheet, _)| {
                        sheet.owner_media_conditions.iter().all(|condition| {
                            let queries = self
                                .media_query_cache
                                .entry(condition.clone())
                                .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                                .clone();
                            previous_evaluator.EvalSet(queries.as_ref())
                                == evaluator.EvalSet(queries.as_ref())
                        })
                    })
                });
        let retained_viewport_environment = viewport_only_change
            && owner_media_unchanged
            && sheets.iter().all(|(sheet, _)| {
                let key = (sheet.Identity(), sheet.Revision());
                let Some(rules) = self.translated_rule_sets.get(&key) else {
                    return false;
                };
                let medium = if sheet.UserAgentStyleSheetRole()
                    == Some(CSSUserAgentStyleSheetRole::kForcedColors)
                {
                    &forced_colors_evaluator
                } else {
                    &evaluator
                };
                !rules.DidMediaQueryResultsChange(medium)
            })
            && self
                .translated_forced_media_rule_sets
                .values()
                .all(|rules| !rules.DidMediaQueryResultsChange(&forced_colors_evaluator));
        if environment_changed && !retained_viewport_environment {
            if viewport_only_change && owner_media_unchanged {
                // cpp: StyleSheetContents::EnsureRuleSet. A viewport change
                // rebuilds only RuleSets whose cached media-query result
                // changed. Other sheets retain both RuleSet and routing
                // identity, so ApplyRuleSetChanges can invalidate against the
                // exact old/new pair instead of treating the document as new.
                let changed = sheets
                    .iter()
                    .filter_map(|(sheet, _)| {
                        let key = (sheet.Identity(), sheet.Revision());
                        let rules = self.translated_rule_sets.get(&key)?;
                        let medium = if sheet.UserAgentStyleSheetRole()
                            == Some(CSSUserAgentStyleSheetRole::kForcedColors)
                        {
                            &forced_colors_evaluator
                        } else {
                            &evaluator
                        };
                        rules.DidMediaQueryResultsChange(medium).then_some(key)
                    })
                    .collect::<Vec<_>>();
                for key in changed {
                    self.translated_rule_sets.remove(&key);
                }
                // Entries for the rebuilt sheets are environment-specific.
                // Retained translated RuleSets above remain authoritative;
                // lazily repopulate the shared lookup from this environment.
                self.shared_rule_sets.clear();
            } else {
                self.translated_rule_sets.clear();
                self.shared_rule_sets.clear();
            }
        }
        if environment_changed {
            self.translated_rule_set_environment = Some(media.clone());
        }
        let active_keys = sheets
            .iter()
            .map(|(sheet, _)| (sheet.Identity(), sheet.Revision()))
            .filter(|(identity, _)| *identity != 0)
            .collect::<HashSet<_>>();
        self.translated_rule_sets
            .retain(|key, _| active_keys.contains(key));
        self.shared_rule_sets.retain(|_, (contents, rules)| {
            contents.strong_count() != 0 && rules.strong_count() != 0
        });
        self.translated_forced_media_rule_sets
            .retain(|key, _| active_keys.contains(key));
        for (sheet, _) in sheets.iter().filter(|(sheet, _)| {
            sheet.UserAgentStyleSheetRole() == Some(CSSUserAgentStyleSheetRole::kMediaControls)
        }) {
            let key = (sheet.Identity(), sheet.Revision());
            let changed = self
                .translated_forced_media_rule_sets
                .get(&key)
                .is_none_or(|rules| rules.DidMediaQueryResultsChange(&forced_colors_evaluator));
            if changed {
                if let Some(typed) = self.typed_sheets.get(&key) {
                    self.translated_forced_media_rule_sets
                        .insert(key, Rc::new(typed.BuildRuleSetIn(&forced_colors_evaluator, owners)));
                    self.translated_rule_shadow_stats.rule_sets_built += 1;
                }
            }
        }
        for (sheet, _) in sheets {
            let key = (sheet.Identity(), sheet.Revision());
            if key.0 == 0 || self.translated_rule_sets.contains_key(&key) {
                continue;
            }
            // A directly edited CSSOM clone intentionally drops its typed
            // provenance. Do not build a RuleSet from stale source. The
            // required typed resolver rejects that update.
            let Some(typed) = self.typed_sheets.get(&key) else {
                continue;
            };
            let contents_key = (
                Rc::as_ptr(typed) as usize,
                sheet.UserAgentStyleSheetRole() == Some(CSSUserAgentStyleSheetRole::kForcedColors),
            );
            if let Some(rules) = self.shared_rule_sets.get(&contents_key)
                .and_then(|(_, rules)| rules.upgrade())
            {
                self.translated_rule_sets.insert(key, rules);
                continue;
            }
            let medium = if sheet.UserAgentStyleSheetRole()
                == Some(CSSUserAgentStyleSheetRole::kForcedColors)
            {
                &forced_colors_evaluator
            } else {
                &evaluator
            };
            let rule_set = Rc::new(typed.BuildRuleSetIn(medium, owners));
            self.shared_rule_sets
                .insert(contents_key, (Rc::downgrade(typed), Rc::downgrade(&rule_set)));
            self.translated_rule_sets.insert(key, rule_set);
            self.translated_rule_shadow_stats.rule_sets_built += 1;
        }
        retained_viewport_environment
    }

    // cpp: ScopedStyleResolver::AddFontFeatureValuesRules, CSSFontSelector::
    // GetFontData, and StyleEngine::ApplyRuleSetChanges. At the pinned source
    // revision these aliases are document-author scoped; shadow/user-sheet
    // table fusion remains a source TODO. Owner media is outside RuleSet.
    pub(super) fn SynchronizeFontFeatureValues(
        &mut self,
        document: &Document,
        media: &MediaValuesCachedData,
        sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
        sheet_scopes: &[Option<usize>],
    ) -> bool {
        let Some(registry) = self.font_feature_values.first_mut() else {
            return false;
        };
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(&values);
        let mut active = Vec::new();
        for (index, (sheet, origin)) in sheets.iter().enumerate() {
            if *origin != CascadeOrigin::kAuthor
                || sheet_scopes.get(index).copied().flatten() != Some(document.Root())
            {
                continue;
            }
            if !sheet.owner_media_conditions.iter().all(|condition| {
                let query = self
                    .media_query_cache
                    .entry(condition.clone())
                    .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                    .clone();
                evaluator.Eval(query.as_ref())
            }) {
                continue;
            }
            // A CSSOM projection without authoritative backing cannot provide
            // feature-value rules. SynchronizeTypedSheets deliberately refuses
            // stale source; retain that boundary instead of reparsing it here.
            if let Some(rules) = self
                .translated_rule_sets
                .get(&(sheet.Identity(), sheet.Revision()))
            {
                active.push(crate::active_style_sheets::ActiveStyleSheet::new(
                    Rc::new(()),
                    Some(rules.clone()),
                ));
            }
        }
        let layers = crate::cascade_layer_map::CascadeLayerMap::new(&active);
        let mut next = crate::font_feature_values_registry::FontFeatureValuesRegistry::default();
        for sheet in &active {
            next.AddRules(
                sheet.rule_set.as_ref().unwrap().FontFeatureValuesRules(),
                Some(&layers),
            );
        }
        let changed = *registry != next;
        *registry = next;
        changed
    }

    /// cpp: StyleEngine::UpdateActiveStyle (style_engine.cc:829-836) and
    /// ScopedStyleResolver::AppendActiveStyleSheets (scoped_style_resolver.cc:115-154).
    /// Blink keeps one ScopedStyleResolver and its RuleSets per active
    /// TreeScope and touches them only when that scope's active sheets
    /// change; an ordinary style recalc reads the retained owners. Reuse the
    /// assembled bundle while its active sheets, media environment and DOM
    /// structure are unchanged. Typed-sheet/RuleSet synchronization clears it
    /// (InvalidateSynchronizedStyleSheets).
    pub(super) fn ActiveResolverRuleSets(
        &mut self,
        document: &Document,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        active_sheets: &Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
        active_sheet_scopes: &Arc<Vec<Option<usize>>>,
    ) -> Option<Rc<ResolverRuleSets>> {
        let structure = document.CollectionMembershipKey();
        if let Some(retained) = self.retained_resolver_rule_sets.as_mut() {
            if Arc::ptr_eq(&retained.sheets, active_sheets)
                && Arc::ptr_eq(&retained.scopes, active_sheet_scopes)
                && retained.media == *media
                && structure.is_some()
                && (structure == Some(retained.structure)
                    // A DOM mutation elsewhere (a script style request
                    // after any insertion or attribute change): only the
                    // owners' implicit @scope triggers can have moved.
                    || retained.triggers.iter().all(|&(sheet_index, scope, trigger)| {
                        sheets.get(sheet_index).is_some_and(|&(sheet, _)| {
                            ActiveSheetImplicitScopeTrigger(document, sheet, scope) == trigger
                        })
                    }))
            {
                retained.structure = structure.unwrap();
                self.translated_rule_shadow_stats.rule_sets_consulted +=
                    retained.rule_sets_consulted;
                self.translated_rule_shadow_stats.skipped_owner_media +=
                    retained.skipped_owner_media;
                return Some(retained.rule_sets.clone());
            }
        }
        let consulted_before = self.translated_rule_shadow_stats.rule_sets_consulted;
        let skipped_before = self.translated_rule_shadow_stats.skipped_owner_media;
        let mut triggers = Vec::new();
        let rule_sets = Rc::new(self.ResolverRuleSets(
            document,
            media,
            sheets,
            active_sheet_scopes.as_slice(),
            &mut triggers,
        )?);
        self.retained_resolver_rule_sets = structure.map(|structure| RetainedResolverRuleSets {
            sheets: active_sheets.clone(),
            scopes: active_sheet_scopes.clone(),
            media: media.clone(),
            structure,
            rule_sets: rule_sets.clone(),
            triggers,
            rule_sets_consulted: self.translated_rule_shadow_stats.rule_sets_consulted
                - consulted_before,
            skipped_owner_media: self.translated_rule_shadow_stats.skipped_owner_media
                - skipped_before,
        });
        Some(rule_sets)
    }

    /// Assemble the exact active RuleSet owners consumed by
    /// StyleResolver::MatchAllRules. Owner-level media is outside
    /// StyleSheetContents in Chromium, so it is filtered here before the
    /// retained RuleSet enters the resolver.
    pub(super) fn ResolverRuleSets(
        &mut self,
        document: &Document,
        media: &MediaValuesCachedData,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        sheet_scopes: &[Option<usize>],
        triggers: &mut Vec<(usize, Option<usize>, Option<usize>)>,
    ) -> Option<ResolverRuleSets> {
        let values = DocumentMediaValues::new(document, media);
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(&values);
        let mut html_user_agent = None;
        let mut html_quirks_user_agent = None;
        let mut forced_colors_user_agent = None;
        let mut marker_user_agent = None;
        let mut overscroll_user_agent = None;
        let mut fullscreen_user_agent = None;
        let mut svg_user_agent = None;
        let mut mathml_user_agent = None;
        let mut media_controls_user_agent = None;
        let mut forced_media_controls_user_agent = None;
        let mut author = Vec::new();
        for (sheet_index, &(sheet, origin)) in sheets.iter().enumerate() {
            let tree_scope_root = match origin {
                CascadeOrigin::kUserAgent => None,
                // ActiveStyleSheetsWithTreeScopes expands one constructed
                // sheet once per adopting TreeScope. Preserve that expanded
                // owner here; CSSStyleSheet's owner node cannot represent a
                // constructed sheet adopted by several scopes.
                CascadeOrigin::kAuthor => sheet_scopes.get(sheet_index).copied().flatten(),
                _ => None,
            };
            if !sheet.owner_media_conditions.iter().all(|condition| {
                // Every style update consults the owner media; look the
                // retained parsed set up by borrow before allocating a key.
                let query = match self.media_query_cache.get(condition) {
                    Some(query) => query.clone(),
                    None => self
                        .media_query_cache
                        .entry(condition.clone())
                        .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)))
                        .clone(),
                };
                evaluator.Eval(query.as_ref())
            }) {
                self.translated_rule_shadow_stats.skipped_owner_media += 1;
                continue;
            }
            let key = (sheet.Identity(), sheet.Revision());
            let typed = self.typed_sheets.get(&key)?;
            let rule_set = self.translated_rule_sets.get(&key).cloned()?;
            let expected_mode = ExpectedSheetParserMode(document, origin)?;
            if typed.contents.ParserContext().Mode() != expected_mode {
                return None;
            }
            self.translated_rule_shadow_stats.rule_sets_consulted += 1;
            let implicit_scope_trigger =
                ActiveSheetImplicitScopeTrigger(document, sheet, tree_scope_root);
            triggers.push((sheet_index, tree_scope_root, implicit_scope_trigger));
            let input =
                crate::resolver::style_resolver::ActiveStyleSheetRuleSet {
                    rule_set,
                    implicit_scope_trigger,
                    sheet_identity: sheet.Identity(),
                    sheet_revision: sheet.Revision(),
                    tree_scope_root,
                };
            if origin == CascadeOrigin::kUserAgent
                && sheet.UserAgentStyleSheetRole()
                    == Some(CSSUserAgentStyleSheetRole::kMediaControls)
            {
                let forced = self.translated_forced_media_rule_sets.get(&key)?.clone();
                let mut forced_input = input.clone();
                forced_input.rule_set = forced;
                if forced_media_controls_user_agent
                    .replace(forced_input)
                    .is_some()
                {
                    return None;
                }
            }
            match origin {
                CascadeOrigin::kUserAgent => {
                    let slot = match sheet
                        .UserAgentStyleSheetRole()
                        .unwrap_or(CSSUserAgentStyleSheetRole::kHTML)
                    {
                        CSSUserAgentStyleSheetRole::kHTML => &mut html_user_agent,
                        CSSUserAgentStyleSheetRole::kHTMLQuirks => &mut html_quirks_user_agent,
                        CSSUserAgentStyleSheetRole::kForcedColors => &mut forced_colors_user_agent,
                        CSSUserAgentStyleSheetRole::kMarker => &mut marker_user_agent,
                        CSSUserAgentStyleSheetRole::kOverscroll => &mut overscroll_user_agent,
                        CSSUserAgentStyleSheetRole::kFullscreen => &mut fullscreen_user_agent,
                        CSSUserAgentStyleSheetRole::kSVG => &mut svg_user_agent,
                        CSSUserAgentStyleSheetRole::kMathML => &mut mathml_user_agent,
                        CSSUserAgentStyleSheetRole::kMediaControls => {
                            &mut media_controls_user_agent
                        }
                    };
                    // Chromium owns one aggregate RuleSet for each of these
                    // roles. Duplicate role owners are an invalid bundle; do
                    // not publish a partially assembled translated cascade.
                    if slot.replace(input).is_some() {
                        return None;
                    }
                }
                CascadeOrigin::kAuthor => author.push(input),
                _ => unreachable!("origin was checked above"),
            }
        }
        // A document without an HTML UA sheet matches one empty RuleSet. Keep
        // its identity stable so retained UA RuleSetGroups and rule
        // collections built from it stay valid across style updates.
        let html_user_agent = html_user_agent.unwrap_or_else(|| {
            crate::resolver::style_resolver::ActiveStyleSheetRuleSet::plain(
                self.empty_user_agent_rules.clone(),
            )
        });
        Some(ResolverRuleSets {
            html_user_agent,
            html_quirks_user_agent,
            forced_colors_user_agent,
            marker_user_agent,
            overscroll_user_agent,
            fullscreen_user_agent,
            svg_user_agent,
            mathml_user_agent,
            media_controls_user_agent,
            forced_media_controls_user_agent,
            author: Rc::new(author),
        })
    }

    // cpp: StyleEngine::UpdateActiveStyle. Both normal recalc and an uncached
    // scrollbar request must observe the same current stylesheet owners.
    // Keep the previous published sheet baseline until normal invalidation.
    pub(super) fn ActiveStyleSheetsForRequest(
        &mut self,
        document_owner: &mut Document,
        ua: UserAgentStyleSheetInput<'_>,
    ) -> (
        Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
        Arc<Vec<Option<usize>>>,
        bool,
    ) {
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.UpdateActiveStyle");
        let state = document_owner.StyleState();
        if state.all_dirty
            || !state.dirty_style_elements.is_empty()
            || !state.inserted_style_subtrees.is_empty()
        {
            self.SynchronizeStyleSheets(document_owner);
        }
        let document = &*document_owner;
        let revision = document.StyleState().sheet_revision;
        let mut previous_ua = self
            .active_sheets
            .iter()
            .filter(|(_, origin)| *origin == CascadeOrigin::kUserAgent)
            .map(|(sheet, _)| sheet);
        let mut shared_checks = 0;
        let mut value_comparisons = 0;
        let ua_unchanged = (0..ua.len()).all(|index| {
            let Some(previous) = previous_ua.next() else {
                return false;
            };
            if let Some(shared) = ua.shared(index) {
                shared_checks += 1;
                Rc::ptr_eq(previous, shared)
            } else {
                value_comparisons += 1;
                previous.as_ref() == ua.sheet(index)
            }
        }) && previous_ua.next().is_none();
        trace.set("ua_shared_owner_checks", shared_checks as f64);
        trace.set("ua_value_comparisons", value_comparisons as f64);
        // cpp: StyleEngine::UpdateActiveStyleSheets / NeedsActiveStyleSheetUpdate.
        // The DOM version includes owner connectivity, order and adoption. Reuse
        // both retained outputs when none of those inputs changed.
        if self.sheet_revision == Some(revision) && ua_unchanged {
            (
                self.active_sheets.clone(),
                self.active_sheet_scopes.clone(),
                ua_unchanged,
            )
        } else {
            let active_scope_sheets = document.ActiveStyleSheetsWithTreeScopes();
            // ActiveStyleSheets holds stylesheet owners in Blink, not copies
            // of their rule/declaration projections. Reuse immutable snapshots
            // across list changes while retaining value checks for directly
            // edited CSSOM projections and owner metadata.
            let mut trace =
                browser_tracing::span("style_rules", "StyleEngine.SnapshotActiveSheets");
            let previous = self
                .active_sheets
                .iter()
                .map(|(sheet, origin)| ((sheet.Identity(), sheet.Revision(), *origin as u8), sheet))
                .collect::<HashMap<_, _>>();
            let mut reused = 0;
            let mut copied = 0;
            let mut retain = |sheet: &CSSStyleSheet, origin: CascadeOrigin| {
                let key = (sheet.Identity(), sheet.Revision(), origin as u8);
                if let Some(previous) = previous.get(&key).filter(|previous| {
                    previous.HasCurrentSource() == sheet.HasCurrentSource()
                        && previous.as_ref() == sheet
                }) {
                    reused += 1;
                    (*previous).clone()
                } else {
                    copied += 1;
                    Rc::new(sheet.clone())
                }
            };
            let mut sheets = Vec::with_capacity(ua.len() + active_scope_sheets.len());
            let mut shared_ua = 0;
            for index in 0..ua.len() {
                let sheet = if let Some(shared) = ua.shared(index) {
                    shared_ua += 1;
                    shared.clone()
                } else {
                    retain(ua.sheet(index), CascadeOrigin::kUserAgent)
                };
                sheets.push((sheet, CascadeOrigin::kUserAgent));
            }
            for (_, sheet) in &active_scope_sheets {
                sheets.push((
                    retain(sheet, CascadeOrigin::kAuthor),
                    CascadeOrigin::kAuthor,
                ));
            }
            trace.set("reused", reused as f64);
            trace.set("copied", copied as f64);
            trace.set("shared_ua", shared_ua as f64);
            let scopes = std::iter::repeat_n(None, ua.len())
                .chain(active_scope_sheets.iter().map(|(scope, _)| Some(*scope)))
                .collect::<Vec<_>>();
            (Arc::new(sheets), Arc::new(scopes), ua_unchanged)
        }
    }

    // cpp: HTMLStyleElement::ProcessStyleSheet; StyleEngine::UpdateActiveStyleSheets.
    // CSSOM owns the parsed sheets; owner-node replacement preserves source order.
    pub(super) fn SynchronizeStyleSheets(&mut self, document_owner: &mut Document) {
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.SynchronizeStyleSheets");
        self.inline_sheet_contents
            .retain(|_, contents| contents.strong_count() != 0);
        let document = &*document_owner;
        let parser_context = crate::parsed_style_sheet::InlineStyleSheetParserContext();
        // StyleElement::Process and StyleSheetCandidateNode changes are already
        // recorded by DOM. Discover new candidates only in inserted subtrees;
        // text/media/type edits revisit their existing style owner directly.
        let state = document.StyleState();
        let mut stack = if state.all_dirty {
            vec![document.Root()]
        } else {
            state
                .inserted_style_subtrees
                .iter()
                .copied()
                .chain(
                    state
                        .dirty_style_elements
                        .iter()
                        .filter_map(|&id| document.FindNodeById(id)),
                )
                .filter(|&index| document.IsConnectedToDocument(index))
                .collect()
        };
        let mut visited = HashSet::new();
        let mut sheets = vec![];
        while let Some(index) = stack.pop() {
            if !visited.insert(index) {
                continue;
            }
            let node = document.Node(index);
            if node.IsStyleElement() && document.NeedsStyleSheetParsing(node.Id()) {
                fn text(document: &Document, index: usize, result: &mut String) {
                    let node = document.Node(index);
                    if node.Type() == DOMNodeType::kText {
                        result.push_str(node.Data())
                    }
                    for &child in node.Children() {
                        text(document, child, result)
                    }
                }
                let mut css = String::new();
                text(document, index, &mut css);
                let valid_type = node
                    .FindAttribute("type")
                    .is_none_or(|a| a.value.is_empty() || a.value.eq_ignore_ascii_case("text/css"));
                let source = if valid_type { css.as_str() } else { "" };
                let key = InlineSheetContentsKey(source);
                let cached = self
                    .inline_sheet_contents
                    .get(&key)
                    .and_then(std::rc::Weak::upgrade)
                    .filter(|contents| {
                        contents.contents.IsCacheableForStyleElement()
                            && contents.source.Utf8() == source
                            && contents.contents.ParserContext() == &parser_context
                    });
                let mut sheet = if document.IsForMarkupSanitization() {
                    // serialization.cc:783-824's staging Document must retain its parser
                    // profile: CSSParserImpl rejects @import in this context.
                    // The ordinary inline-sheet cache has a different context.
                    fn collect_utf16(document: &Document, index: usize, result: &mut Vec<u16>) {
                        if document.Node(index).Type() == DOMNodeType::kText {
                            result.extend_from_slice(document.CharacterDataUTF16Slice(index));
                        }
                        for &child in document.Node(index).Children() {
                            collect_utf16(document, child, result);
                        }
                    }
                    let mut source_utf16 = Vec::new();
                    collect_utf16(document, index, &mut source_utf16);
                    self.ParseStyleElementSheet(document, index, &source_utf16)
                        .unwrap_or_else(|| crate::ParseCSSIn("", document.StyleSheetAllocators()))
                } else if let Some(contents) = cached {
                    let mut projection =
                        crate::style_sheet_projection::ProjectStyleSheet(&contents);
                    projection.AttachParsedBacking(source, contents);
                    projection
                } else {
                    let sheet = crate::ParseCSSIn(source, document.StyleSheetAllocators());
                    if let Some(contents) =
                        sheet.ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
                    {
                        self.InternInlineSheetContents(contents);
                    }
                    sheet
                };
                sheet.owner_node_id = node.Id();
                if let Some(media) = node.FindAttribute("media") {
                    if !media.value.is_empty() {
                        // The media attribute belongs to the stylesheet owner,
                        // outside its retained StyleSheetContents/RuleSet.
                        // Keep that boundary explicit so the typed collector evaluates it exactly once.
                        sheet.owner_media_conditions.push(media.value.clone());
                    }
                }
                sheets.push(sheet);
            }
            for &child in node.Children().iter().rev() {
                stack.push(child)
            }
            // cpp: style_engine.cc:290-316,648-725. Shadow-root candidate
            // nodes feed that root's own StyleSheetCollection; the root is
            // not an ordinary child of its host.
            if let Some(shadow_root) = document.ShadowRoot(index) {
                stack.push(shadow_root);
            }
        }
        trace.set("visited_nodes", visited.len() as f64);
        trace.set("parsed_sheets", sheets.len() as f64);
        for sheet in sheets {
            document_owner.AppendStyleSheet(sheet)
        }
    }
}
