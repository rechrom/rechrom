// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::UpdateActiveStyle (style_engine.cc:829-836): synchronize the
//! active style sheets and their RuleSets, collect the document-global
//! @font-feature-values / @function / @property inputs, and decide which
//! RuleSet changes (ApplyRuleSetChanges) the following InvalidateStyle and
//! RecalcStyle must observe.
#![allow(non_snake_case)]
use super::*;

/// What UpdateActiveStyle decided for one update: the new active-sheet
/// owners (committed by the caller once recalc finished) and the RuleSet,
/// feature and environment changes InvalidateStyle and RecalcStyle read.
pub(super) struct ActiveStyleUpdate {
    pub(super) active_sheets: Arc<Vec<(Rc<CSSStyleSheet>, CascadeOrigin)>>,
    pub(super) active_sheet_scopes: Arc<Vec<Option<usize>>>,
    pub(super) ua_unchanged: bool,
    pub(super) revision: u64,
    pub(super) compatibility_mode: CompatibilityMode,
    pub(super) resource_changed: bool,
    pub(super) viewport_only_environment_change: bool,
    pub(super) old_rule_sets: Option<Vec<Option<Rc<crate::rule_set::RuleSet>>>>,
    pub(super) function_registry_owner: Rc<crate::parsed_style_sheet::ScopedFunctionRuleMap>,
    pub(super) font_features_changed: bool,
    pub(super) registry_changed: bool,
    pub(super) conservative_scope_invalidation: bool,
    pub(super) environment_changed: bool,
    pub(super) all_dirty: bool,
    pub(super) sheet_changes: Vec<usize>,
    pub(super) media_rule_sets_changed: bool,
    pub(super) rule_sets_changed: bool,
    pub(super) changed_tree_scopes: HashSet<usize>,
    pub(super) document_sheets_changed: bool,
    pub(super) rule_set_invalidation_context_unchanged: bool,
    pub(super) signature_non_rule_context_unchanged: bool,
    pub(super) signature_context_unchanged: bool,
    pub(super) ordinary_signature_complete: bool,
    pub(super) rule_sets_built: usize,
    pub(super) sheet_dependencies: Vec<SelectorDependencies>,
    pub(super) dependencies: SelectorDependencies,
}

impl DocumentStyleEngine {
    /// cpp: style_engine.cc:829-836 StyleEngine::UpdateActiveStyle ->
    /// UpdateActiveStyleSheets (673-734) / ApplyRuleSetChanges (3081-3236). Returns the decisions
    /// with the open `StyleEngine.Invalidate` and
    /// `StyleEngine.InvalidateGlobalInputs` trace spans, which the caller
    /// closes after building the per-TreeScope sheet lists.
    pub(super) fn UpdateActiveStyle(
        &mut self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
        ua: UserAgentStyleSheetInput<'_>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) -> Result<
        (ActiveStyleUpdate, browser_tracing::Span, browser_tracing::Span),
        DocumentStyleError,
    > {
        let sheets_trace =
            browser_tracing::span("style_rules", "StyleEngine.UpdateActiveStyleSheets");
        self.diagnostics.clear();
        self.translated_rule_shadow_stats = Default::default();
        self.EnsureAttached()?;
        if document_owner.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        self.vtt_style_sheets.Prune();
        let state = document_owner.StyleState();
        // Chromium's StyleFetchedImage retains identity while its
        // ImageResourceContent changes underneath it, so a matched-properties
        // cache hit observes the completed or failed resource. Rechrom publishes an
        // immutable StyleFetchedImage snapshot across the style boundary.
        // Resource invalidation must therefore reject cached snapshots before
        // rebuilding the affected paint clients.
        let resource_changed = state
            .changes
            .iter()
            .any(|change| matches!(change, StyleChange::Resource(_)));
        let document = &*document_owner;
        if document.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let (link_color, visited_link_color, active_link_color) = DocumentBodyLinkColors(document);
        self.text_link_colors.link_color = link_color;
        self.text_link_colors.visited_link_color = visited_link_color;
        self.text_link_colors.active_link_color = active_link_color;
        // Blink's ApplyRuleSetChanges invalidates against old and new rule sets.
        // Retain exact source snapshots: removals and source-order/layer changes
        // are observable even when the DOM and declaration text are unchanged.
        let (active_sheets, active_sheet_scopes, ua_unchanged) =
            self.ActiveStyleSheetsForRequest(document_owner, ua);
        // cpp: StyleEngine::UpdateViewportStyle (core/css/style_engine.cc,
        // Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) keeps
        // StyleResolver::StyleForViewport on the Document for every document
        // type; LayoutView takes it (Document::Initialize, document.cc:3298).
        // SetViewportStyle keeps an equal style's identity.
        document_owner.SetViewportStyle(
            crate::resolver::style_resolver::ViewportStyleForDocument(
                media,
                self.color_scheme_settings,
            ),
        );
        let document = &*document_owner;
        let revision = document.StyleState().sheet_revision;
        // Preserve old RuleSet identities across synchronization/pruning for
        // Blink's active-sheet comparison below.
        let viewport_only_environment_change = self
            .translated_rule_set_environment
            .as_ref()
            .is_some_and(|previous| MediaDiffersOnlyByViewport(previous, media));
        let old_rule_sets = (!Arc::ptr_eq(&self.active_sheets, &active_sheets)
            || viewport_only_environment_change)
            .then(|| {
                self.active_sheets
                    .iter()
                    .map(|(sheet, _)| {
                        self.translated_rule_sets
                            .get(&(sheet.Identity(), sheet.Revision()))
                            .cloned()
                    })
                    .collect::<Vec<_>>()
            });
        // cpp: StyleEngine::UpdateActiveStyle (style_engine.cc:829-836) skips
        // UpdateActiveStyleSheets when no style sheet collection is dirty, and
        // a RuleSet is rebuilt only when its media query results change. The
        // typed sheets and RuleSets synchronized for these exact active-sheet
        // owners, parser mode and media environment are therefore current.
        let compatibility_mode = document.GetCompatibilityMode();
        let sheets_synchronized =
            self.synchronized_style_sheets
                .as_ref()
                .is_some_and(|(sheets, scopes, mode)| {
                    Arc::ptr_eq(sheets, &active_sheets)
                        && Arc::ptr_eq(scopes, &active_sheet_scopes)
                        && *mode == compatibility_mode
                })
                && self.translated_rule_set_environment.as_ref() == Some(media);
        let retained_viewport_environment = if sheets_synchronized {
            // An unchanged environment is never a viewport-only change, which
            // is the only case SynchronizeTranslatedRuleSets reports as retained.
            false
        } else {
            self.SynchronizeTypedSheets(document, &active_sheets);
            // Ordinary standards-mode author and UA-mode user-agent matching
            // consume these retained RuleSets below. Rebuild only when the sheet
            // revision or media environment changes; advanced recalc contexts
            // remain explicit compatibility-collector fallbacks.
            let retained = self.SynchronizeTranslatedRuleSets(&active_sheets, media);
            self.synchronized_style_sheets = Some((
                active_sheets.clone(),
                active_sheet_scopes.clone(),
                compatibility_mode,
            ));
            retained
        };
        drop(sheets_trace);
        let invalidation_trace =
            browser_tracing::span("style_invalidation", "StyleEngine.Invalidate");
        let global_invalidation =
            browser_tracing::span("style_invalidation", "StyleEngine.InvalidateGlobalInputs");
        // cpp: StyleEngine::UpdateActiveStyle (style_engine.cc:829-836) collects the
        // @font-feature-values, @function and @property rules of the active
        // sheets only when the active style sheets or the media query results
        // they were collected under changed (ApplyRuleSetChanges). The retained
        // active-sheet owners are reused exactly when nothing changed.
        let global_inputs_current = !document.StyleState().all_dirty
            && self.global_style_inputs.as_ref().is_some_and(|inputs| {
                Arc::ptr_eq(&inputs.sheets, &active_sheets)
                    && Arc::ptr_eq(&inputs.scopes, &active_sheet_scopes)
                    && inputs.media == *media
            });
        let (font_features_changed, function_registry_owner, registry_changed, has_scope_rules) =
            if global_inputs_current {
                let inputs = self.global_style_inputs.as_ref().unwrap();
                (
                    false,
                    inputs.function_registry.clone(),
                    false,
                    inputs.has_scope_rules,
                )
            } else {
                let font_features_changed = self.SynchronizeFontFeatureValues(
                    document,
                    media,
                    &active_sheets,
                    active_sheet_scopes.as_slice(),
                );
                let function_registry = Rc::new({
                    let rule_sets = active_sheets
                        .iter()
                        .filter_map(|(sheet, _)| {
                            self.translated_rule_sets
                                .get(&(sheet.Identity(), sheet.Revision()))
                                .cloned()
                        })
                        .collect::<Vec<_>>();
                    crate::parsed_style_sheet::ScopedFunctionRuleMap::FromRuleSets(
                        &rule_sets,
                    )
                });
                let registry_changed = self.property_registry.UpdateDeclaredProperties(
                    &active_sheets,
                    &DocumentMediaValues::new(document, media),
                );
                let has_scope_rules = active_sheets.iter().any(|(sheet, _)| {
                    sheet
                        .rules
                        .iter()
                        .any(|rule| !rule.scope_conditions.is_empty())
                });
                self.global_style_inputs = Some(GlobalStyleInputs {
                    sheets: active_sheets.clone(),
                    scopes: active_sheet_scopes.clone(),
                    media: media.clone(),
                    function_registry: function_registry.clone(),
                    has_scope_rules,
                });
                (
                    font_features_changed,
                    function_registry,
                    registry_changed,
                    has_scope_rules,
                )
            };
        // cpp: StyleEngine::MediaQueryAffectingValueChanged /
        // CompatibilityModeChanged are change notifications; an unchanged
        // environment is compared in place, not copied on every update.
        let environment_unchanged = self
            .environment
            .as_ref()
            .is_some_and(|(previous, mode)| *mode == compatibility_mode && previous == media);
        // Scope activation can change when its triggering context changes.
        // Container rules carry their dependency flags on ComputedStyle,
        // including when the previous query result was false.
        let conservative_scope_invalidation = has_scope_rules
            && (!document.StyleState().changes.is_empty()
                || !self.invalidated_container_nodes.is_empty());
        let environment_changed = !environment_unchanged;
        let all_dirty = font_features_changed
            || registry_changed
            || document.StyleState().all_dirty
            || (environment_changed && !viewport_only_environment_change)
            || conservative_scope_invalidation;
        let sheet_changes = ChangedSheets(&self.active_sheets, &active_sheets);
        let media_rule_sets_changed =
            viewport_only_environment_change && !retained_viewport_environment;
        let rule_sets_changed = !sheet_changes.is_empty() || media_rule_sets_changed;
        if font_features_changed
            || registry_changed
            || (environment_changed && !viewport_only_environment_change)
            // cpp: StyleEngine::ApplyRuleSetChanges. MatchResult keys own
            // property-set identity, order and cascade metadata. Appending
            // ordinary document or shadow rules does not invalidate unrelated
            // entries. Global at-rule/environment/resource inputs still do.
            || sheet_changes.iter().any(|&i| {
                [&self.active_sheets, &active_sheets].into_iter()
                    .any(|sheets| sheets.get(i).is_some_and(|(sheet, _)| {
                        !sheet.layer_order.is_empty() || !sheet.font_faces.is_empty()
                            || !sheet.property_rules.is_empty()
                            || sheet.ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
                                .is_none_or(|typed| !typed.functions.is_empty() || !typed.mixins.is_empty())
                    }))
            })
            || environment_variables.is_some()
            || resource_changed
        {
            self.matched_properties_cache.borrow_mut().Clear();
        } else if viewport_only_environment_change {
            self.matched_properties_cache.borrow_mut().ClearViewportDependent();
        }
        // cpp: matched_properties_cache.cc:392-431. Blink performs this from
        // the Oilpan weak callback. Sheet RuleSet owners are released only
        // when the active sheets change; other dead entries (replaced inline
        // declarations) are bounded by the cache limit and rejected by Find.
        self.matched_properties_cache.borrow_mut().CleanAtWeakProcessingPoint(
            !Arc::ptr_eq(&self.active_sheets, &active_sheets)
                || !sheets_synchronized
                || document.StyleState().all_dirty,
        );
        // cpp: StyleEngine::ApplyRuleSetChanges(TreeScope&, old, new, diffs).
        // Sheet order is local to a TreeScope. Inserting a shadow sheet can
        // shift every later slot in the flattened host projection without
        // changing any of those scopes' sheets.
        let same_active_sheets = Arc::ptr_eq(&self.active_sheets, &active_sheets)
            && Arc::ptr_eq(&self.active_sheet_scopes, &active_sheet_scopes);
        let changed_tree_scopes = if same_active_sheets {
            HashSet::default()
        } else {
            self.active_sheet_scopes
                .iter()
                .chain(active_sheet_scopes.iter())
                .flatten()
                .copied()
                .collect::<HashSet<_>>()
                .into_iter()
                .filter(|scope| {
                    let old = self
                        .active_sheets
                        .iter()
                        .zip(self.active_sheet_scopes.iter())
                        .filter(|(_, candidate)| **candidate == Some(*scope))
                        .map(|(sheet, _)| sheet);
                    let new = active_sheets
                        .iter()
                        .zip(active_sheet_scopes.iter())
                        .filter(|(_, candidate)| **candidate == Some(*scope))
                        .map(|(sheet, _)| sheet);
                    !old.eq(new)
                })
                .collect::<HashSet<_>>()
        };
        let document_sheets_changed = changed_tree_scopes.contains(&document.Root())
            || !ua_unchanged
            || media_rule_sets_changed;
        let quirks_changed = self
            .environment
            .as_ref()
            .is_none_or(|(_, mode)| *mode != compatibility_mode);
        if quirks_changed
            || rule_sets_changed
            || self.active_sheet_scopes.as_slice() != active_sheet_scopes.as_slice()
        {
            self.rule_candidate_index = None;
        }
        // A document stylesheet may be inserted/removed without changing its
        // TreeScope owner. Shadow scopes never use the cross-revision empty case.
        // ApplyRuleSetChanges is scoped to the changed RuleSets. An unrelated
        // shadow TreeScope does not make document RuleSet invalidation
        // inexact; only inputs shared by selector/cascade evaluation do.
        let rule_set_invalidation_context_unchanged = (environment_unchanged
            || viewport_only_environment_change)
            && !font_features_changed
            && !registry_changed
            && environment_variables.is_none();
        let signature_non_rule_context_unchanged = self
            .active_sheet_scopes
            .iter()
            .flatten()
            .chain(active_sheet_scopes.iter().flatten())
            .all(|scope| *scope == document.Root())
            && rule_set_invalidation_context_unchanged;
        let signature_context_unchanged = signature_non_rule_context_unchanged
            && self.active_sheet_scopes.as_slice() == active_sheet_scopes.as_slice()
            && !rule_sets_changed;
        // A property of the synchronized typed sheets and RuleSets alone, like
        // RuleSet feature data in Blink: computed once per synchronization
        // instead of rescanning every active rule on every style update.
        let ordinary_sheets_complete = match self.ordinary_signature_sheets_complete {
            Some(complete) => complete,
            None => {
                let complete = active_sheet_scopes
                    .iter()
                    .flatten()
                    .all(|scope| *scope == document.Root())
                    && active_sheets.iter().all(|(sheet, _)| {
                        let key = (sheet.Identity(), sheet.Revision());
                        self.typed_sheets
                            .get(&key)
                            .zip(self.translated_rule_sets.get(&key))
                            .is_some_and(|(typed, rule_set)| {
                                OrdinaryMatchedRuleSignaturesAreComplete(typed, rule_set)
                                    && rule_set
                                        .AllRuleData()
                                        .iter()
                                        .map(|data| Rc::as_ptr(data.Rule()) as usize)
                                        .collect::<HashSet<_>>()
                                        .len()
                                        == sheet.rules.len()
                            })
                    });
                self.ordinary_signature_sheets_complete = Some(complete);
                complete
            }
        };
        let ordinary_signature_complete =
            environment_variables.is_none() && ordinary_sheets_complete;
        let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
        // This compatibility counter counts dependency scans, not computed style
        // RuleSet compilation. The latter is owned by shared_rule_sets above.
        let mut rule_sets_built = 0;
        let mut dependency_trace =
            browser_tracing::span("style_rules", "StyleEngine.SelectorDependencies");
        let mut retained_hits = 0;
        let mut contents_hits = 0;
        let mut legacy_parses = 0;
        // The same active-sheet owners keep the feature data they were
        // collected with; there is nothing to look up per sheet.
        let sheet_dependencies: Vec<_> = if !quirks_changed
            && Arc::ptr_eq(&self.active_sheets, &active_sheets)
            && self.sheet_dependencies.len() == active_sheets.len()
        {
            retained_hits = active_sheets.len();
            self.sheet_dependencies.clone()
        } else {
            self.shared_selector_dependencies
                .retain(|_, (contents, _)| contents.strong_count() != 0);
            let retained = self
                .active_sheets
                .iter()
                .zip(&self.sheet_dependencies)
                .map(|((sheet, origin), dependencies)| {
                    (
                        (Rc::as_ptr(sheet) as usize, *origin as u8),
                        dependencies.clone(),
                    )
                })
                .collect::<HashMap<_, _>>();
            active_sheets
                .iter()
                .map(|(sheet, origin)| {
                    if !quirks_changed {
                        if let Some(dependencies) =
                            retained.get(&(Rc::as_ptr(sheet) as usize, *origin as u8))
                        {
                            retained_hits += 1;
                            return dependencies.clone();
                        }
                    }
                    // CSSOM edits without a canonical backing keep their existing
                    // parser/diagnostic route. Standards-mode retained contents carry
                    // the exact selectors which produced this projection.
                    let parsed = (!quirks && sheet.HasCurrentSource())
                        .then(|| {
                            self.typed_sheets
                                .get(&(sheet.Identity(), sheet.Revision()))
                                .cloned()
                        })
                        .flatten();
                    if let Some(parsed) = parsed {
                        let key = Rc::as_ptr(&parsed) as usize;
                        if let Some((_, dependencies)) = self.shared_selector_dependencies.get(&key)
                        {
                            contents_hits += 1;
                            return dependencies.clone();
                        }
                        rule_sets_built += 1;
                        let dependencies = SelectorDependencies::ForParsedSheet(&parsed);
                        self.shared_selector_dependencies
                            .insert(key, (Rc::downgrade(&parsed), dependencies.clone()));
                        dependencies
                    } else {
                        rule_sets_built += 1;
                        legacy_parses += 1;
                        SelectorDependencies::ForSheets(document, &[(sheet.clone(), *origin)])
                    }
                })
                .collect()
        };
        dependency_trace.set("retained_hits", retained_hits as f64);
        dependency_trace.set("contents_hits", contents_hits as f64);
        dependency_trace.set("dependency_sets_built", rule_sets_built as f64);
        dependency_trace.set("legacy_parses", legacy_parses as f64);
        drop(dependency_trace);
        let mut dependencies = SelectorDependencies::default();
        for sheet in &sheet_dependencies {
            dependencies.Merge(sheet);
        }
        Ok((
            ActiveStyleUpdate {
                active_sheets,
                active_sheet_scopes,
                ua_unchanged,
                revision,
                compatibility_mode,
                resource_changed,
                viewport_only_environment_change,
                old_rule_sets,
                function_registry_owner,
                font_features_changed,
                registry_changed,
                conservative_scope_invalidation,
                environment_changed,
                all_dirty,
                sheet_changes,
                media_rule_sets_changed,
                rule_sets_changed,
                changed_tree_scopes,
                document_sheets_changed,
                rule_set_invalidation_context_unchanged,
                signature_non_rule_context_unchanged,
                signature_context_unchanged,
                ordinary_signature_complete,
                rule_sets_built,
                sheet_dependencies,
                dependencies,
            },
            invalidation_trace,
            global_invalidation,
        ))
    }
}
