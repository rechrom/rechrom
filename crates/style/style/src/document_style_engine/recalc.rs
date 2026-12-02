// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The style recalc walk (Blink StyleEngine::RecalcStyle, Element::RecalcStyle,
//! StyleRecalcContext and container-query re-entry).
#![allow(non_snake_case)]
use super::*;

/// The recalc traversal's ChildNeedsStyleRecalc / NeedsStyleRecalc marks.
///
/// cpp: node.h ChildNeedsStyleRecalc and
/// element.cc Element::RecalcDescendantStyles. Blink keeps one flag bit on
/// each Node and tests it for every child of a visited parent. The traversal
/// here tests every child of every visited node too, so the marks are a
/// node-indexed bit vector rather than a SipHash set: membership is one load,
/// as in Blink, instead of a hash per child of every ancestor of a dirty node.
/// Nodes created after the marks were taken (generated pseudo owners) are
/// unmarked, exactly as they were absent from the former set.
pub(super) struct DirtyPathVisitSet {
    pub(super) marks: Vec<bool>,
    pub(super) len: usize,
}

impl DirtyPathVisitSet {
    pub(super) fn new(node_count: usize) -> Self {
        Self {
            marks: vec![false; node_count],
            len: 0,
        }
    }
    /// Marks `index`; returns false when it was already marked.
    pub(super) fn insert(&mut self, index: usize) -> bool {
        if index >= self.marks.len() {
            self.marks.resize(index + 1, false);
        }
        let mark = &mut self.marks[index];
        if *mark {
            return false;
        }
        *mark = true;
        self.len += 1;
        true
    }
    pub(super) fn contains(&self, index: &usize) -> bool {
        self.marks.get(*index).copied().unwrap_or(false)
    }
    pub(super) fn len(&self) -> usize {
        self.len
    }
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }
}

// cpp: StyleRecalcChange::RecalcContainerQueryDependentStyle and
// Element::RecalcStyle. Match flags, including false queries and cached
// pseudos, stay owned by the canonical style; this is only their subject set.
pub(super) fn ContainerQueryDependent(style: &ComputedStyle) -> bool {
    let change =
        crate::style_recalc_change::StyleRecalcChange::default().ForceRecalcDescendantContainers();
    change.RecalcContainerQueryDependentStyle(style)
        || style.FirstLineDependsOnSizeContainerQueries()
        || style.HighlightsDependOnSizeContainerQueries()
        || PseudoStyleKind::DIRECT.into_iter().any(|kind| {
            unsafe {
                style
                    .GetCachedPseudoElementStyleWithoutArgument(kind.Id())
                    .as_ref()
            }
            .is_some_and(|pseudo| change.RecalcContainerQueryDependentStyle(pseudo))
        })
}

pub(super) fn PatchInheritedCustomProperties(
    old: &Rc<CustomProperties>,
    parent: &Rc<CustomProperties>,
    changed: &HashSet<std::string::String>,
    local: &HashSet<std::string::String>,
) -> Rc<CustomProperties> {
    let inherited_changes = changed
        .iter()
        .filter(|name| !local.contains(*name))
        .collect::<Vec<_>>();
    if inherited_changes.is_empty() {
        return old.clone();
    }
    let mut patched = old.as_ref().clone();
    for name in inherited_changes {
        match parent.values.get(name).cloned() {
            Some(value) => patched.SetData(name.clone(), value),
            None => patched.RemoveData(name),
        }
    }
    Rc::new(patched)
}

impl DocumentStyleEngine {
    // S2: UpdateForStyleRequest still mixes sheet synchronization, invalidation,
    // the recalc walk and commit; cut it along those owners.
    pub(super) fn UpdateForStyleRequest(
        &mut self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
        ua: UserAgentStyleSheetInput<'_>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        ensure_target: Option<usize>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        let mut update_trace = browser_tracing::span("style", "StyleEngine.Update");
        let sheets_trace =
            browser_tracing::span("style_rules", "StyleEngine.UpdateActiveStyleSheets");
        self.diagnostics.clear();
        self.translated_rule_shadow_stats = Default::default();
        self.EnsureAttached()?;
        if document_owner.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        self.vtt_style_sheets.Prune();
        let vtt_media_changed = self.translated_rule_set_environment.as_ref() != Some(media);
        let vtt_media_roots = if vtt_media_changed {
            self.InvalidateTextTrackMediaQueries(document_owner)
        } else {
            HashSet::new()
        };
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
        self.resolver_dependencies.link_color = link_color;
        self.resolver_dependencies.visited_link_color = visited_link_color;
        self.resolver_dependencies.active_link_color = active_link_color;
        // Blink's ApplyRuleSetChanges invalidates against old and new rule sets.
        // Retain exact source snapshots: removals and source-order/layer changes
        // are observable even when the DOM and declaration text are unchanged.
        let (active_sheets, active_sheet_scopes, ua_unchanged) =
            self.ActiveStyleSheetsForRequest(document_owner, ua);
        if document_owner.DocumentType(document_owner.Root())
            == dom::persistent_document::DOMDocumentType::kSVG
        {
            document_owner.SetViewportStyle(
                crate::resolver::production_style_resolver::ViewportStyleForDocument(
                    media,
                    self.color_scheme_settings,
                ),
            );
        }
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
        // cpp: StyleEngine::UpdateActiveStyle (style_engine.cc) skips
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
        // DOM invalidations were recorded while the previous active RuleSets
        // still owned their feature data. Keep those owners through this
        // batch, just as mutation-time PendingInvalidations do in Blink; sheet
        // synchronization may already have pruned their old revision keys.
        // New rules participate too when sheet and DOM changes are batched.
        // Only attribute/inline-style invalidation consults them, so collect
        // them when such a change is scheduled rather than on every update.
        let attribute_invalidation_rules = std::cell::OnceCell::new();
        drop(sheets_trace);
        let invalidation_trace =
            browser_tracing::span("style_invalidation", "StyleEngine.Invalidate");
        let global_invalidation =
            browser_tracing::span("style_invalidation", "StyleEngine.InvalidateGlobalInputs");
        // cpp: StyleEngine::UpdateActiveStyle (style_engine.cc) collects the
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
                    crate::production_style_sheet::ProductionFunctionRegistry::FromRuleSets(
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
        let function_registry = &*function_registry_owner;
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
                            || sheet.ParsedBacking::<crate::production_style_sheet::ProductionStyleSheet>()
                                .is_none_or(|typed| !typed.functions.is_empty() || !typed.mixins.is_empty())
                    }))
            })
            || environment_variables.is_some()
            || resource_changed
        {
            self.matched_properties_cache.Clear();
        } else if viewport_only_environment_change {
            self.matched_properties_cache.ClearViewportDependent();
        }
        // cpp: matched_properties_cache.cc:392-431. Blink performs this from
        // the Oilpan weak callback. Sheet RuleSet owners are released only
        // when the active sheets change; other dead entries (replaced inline
        // declarations) are bounded by the cache limit and rejected by Find.
        self.matched_properties_cache.CleanAtWeakProcessingPoint(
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
        let sheets: Vec<_> = active_sheets
            .iter()
            .map(|(s, o)| (s.as_ref(), *o))
            .collect();
        // cpp: style_engine.cc:290-316. This is the retained equivalent of one
        // StyleSheetCollection/ScopedStyleResolver per active TreeScope. UA
        // sheets are document-wide; author sheets remain in their owner scope.
        let scoped_sheets = document
            .ActiveTreeScopes()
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
            .collect::<HashMap<_, _>>();
        drop(global_invalidation);
        let mut dirty = HashSet::new();
        let mut inline_dirty = HashSet::new();
        let mut candidates = HashSet::new();
        let mut candidate_checks = 0;
        let mut incomplete_candidates = 0;
        if all_dirty {
            AddSubtree(document, document.Root(), &mut dirty);
        } else {
            for &root in &vtt_media_roots {
                AddSubtree(document, root, &mut dirty);
            }
            if viewport_only_environment_change {
                // LocalFrameView::ViewportSizeChanged marks only styles which
                // consumed viewport units. Media queries whose truth value did
                // not change keep their RuleSet and unrelated ComputedStyles.
                // Layout still receives the new containing-block constraint.
                self.viewport_dependent_elements
                    .retain(|&index| ConnectedElement(document, index));
                dirty.extend(self.viewport_dependent_elements.iter().copied());
            }
            let state = document.StyleState();
            dirty.extend(state.detach_parent_recalc_roots.iter().copied());
            for &root in &state.subtree_style_recalc_roots {
                AddSubtree(document, root, &mut dirty);
            }
            let dom_invalidation =
                browser_tracing::span("style_invalidation", "StyleEngine.InvalidateDOMChanges");
            for change in &state.changes {
                let index = match *change {
                    StyleChange::PlaceholderShown(index)
                    | StyleChange::EmptyState(index)
                    | StyleChange::Directionality(index)
                    | StyleChange::PseudoSelection(index)
                    | StyleChange::Defined(index)
                    | StyleChange::Node(index)
                    | StyleChange::AttributeValue(index)
                    | StyleChange::ControlPseudo(index, _)
                    | StyleChange::UserAction(index, _)
                    | StyleChange::Dragged(index, _)
                    | StyleChange::ExportParts(index)
                    | StyleChange::InlineStyle(index)
                    | StyleChange::Animation(index)
                    | StyleChange::Resource(index)
                    | StyleChange::Children(index) => index,
                };
                // cpp: StyleEngine::ShouldSkipInvalidationFor. Removed nodes
                // cannot affect the active tree; their former parent's child
                // change remains independently recorded. Reinsertion supplies
                // its own inserted subtree invalidation.
                if !document.IsConnectedToDocument(index) {
                    continue;
                }
                let candidates_before = candidates.len();
                let dirty_before = dirty.len();
                if {
                    static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    *ENV_SWITCH
                        .get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some())
                } {
                    let index = match *change {
                        StyleChange::PlaceholderShown(index)
                        | StyleChange::EmptyState(index)
                        | StyleChange::Directionality(index)
                        | StyleChange::PseudoSelection(index)
                        | StyleChange::Defined(index)
                        | StyleChange::Node(index)
                        | StyleChange::AttributeValue(index)
                        | StyleChange::ControlPseudo(index, _)
                        | StyleChange::UserAction(index, _)
                        | StyleChange::Dragged(index, _)
                        | StyleChange::ExportParts(index)
                        | StyleChange::InlineStyle(index)
                        | StyleChange::Animation(index)
                        | StyleChange::Resource(index)
                        | StyleChange::Children(index) => index,
                    };
                    let node = document.Node(index);
                    eprintln!(
                        "style invalidation {change:?} node_id={} tag={} id={} class={} connected={}",
                        node.Id(),
                        node.Name(),
                        node.FindAttribute("id").map_or("", |a| &a.value),
                        node.FindAttribute("class").map_or("", |a| &a.value),
                        document.IsConnectedToDocument(index)
                    );
                }
                match *change {
                    StyleChange::PseudoSelection(index) => {
                        // LayoutSelection requests a local recalc as well as
                        // Element::PseudoStateChanged(kPseudoSelection). Keep
                        // all compiled descendant/sibling/relational feature
                        // data on the existing pseudo-invalidation path below.
                        dirty.insert(index);
                        self.PseudoStateChangedForElement(
                            document,
                            document.Node(index).Id(),
                            PseudoType::kPseudoSelection,
                        );
                    }
                    StyleChange::Directionality(index) => {
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos
                            .insert(PseudoType::kPseudoDir);
                        self.interaction_invalidation_roots
                            .entry(PseudoType::kPseudoDir)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::Defined(index) => {
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos
                            .insert(PseudoType::kPseudoDefined);
                        self.interaction_invalidation_roots
                            .entry(PseudoType::kPseudoDefined)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::Dragged(index, has_layout) => {
                        // Element::SetDragged cc:8660-8674: when :-webkit-drag
                        // removed layout, clearing the flag must still restore
                        // style. Setting it on an already unlaid-out node does
                        // not force attachment.
                        if !has_layout {
                            if document.IsNodeDragged(index) {
                                continue;
                            }
                            let relational = self.selectors.borrow().ElementHasInvalidationFlag(
                                index, crate::selector_checker::ElementInvalidationFlag::ChildrenOrSiblingsAffectedByDrag,
                            );
                            if !relational {
                                self.interaction_changed_nodes
                                    .insert(document.Node(index).Id());
                                continue;
                            }
                        }
                        self.RecordUserActionChange(
                            document,
                            document.Node(index).Id(),
                            PseudoType::kPseudoDrag,
                        );
                    }
                    StyleChange::UserAction(index, state) => {
                        let pseudo = match state {
                            dom::style_state::UserActionPseudoState::Hover => {
                                PseudoType::kPseudoHover
                            }
                            dom::style_state::UserActionPseudoState::Active => {
                                PseudoType::kPseudoActive
                            }
                            dom::style_state::UserActionPseudoState::Focus => {
                                PseudoType::kPseudoFocus
                            }
                            dom::style_state::UserActionPseudoState::FocusVisible => {
                                PseudoType::kPseudoFocusVisible
                            }
                            dom::style_state::UserActionPseudoState::FocusWithin => {
                                PseudoType::kPseudoFocusWithin
                            }
                        };
                        self.RecordUserActionChange(document, document.Node(index).Id(), pseudo);
                    }
                    StyleChange::ControlPseudo(index, state) => {
                        use dom::style_state::ControlPseudoState;
                        let pseudo = match state {
                            ControlPseudoState::State => PseudoType::kPseudoState,
                            ControlPseudoState::Valid => PseudoType::kPseudoValid,
                            ControlPseudoState::Invalid => PseudoType::kPseudoInvalid,
                            ControlPseudoState::UserValid => PseudoType::kPseudoUserValid,
                            ControlPseudoState::UserInvalid => PseudoType::kPseudoUserInvalid,
                            ControlPseudoState::Paused => PseudoType::kPseudoPaused,
                            ControlPseudoState::Playing => PseudoType::kPseudoPlaying,
                            ControlPseudoState::Buffering => PseudoType::kPseudoBuffering,
                            ControlPseudoState::Stalled => PseudoType::kPseudoStalled,
                            ControlPseudoState::Muted => PseudoType::kPseudoMuted,
                            ControlPseudoState::Seeking => PseudoType::kPseudoSeeking,
                            ControlPseudoState::Default => PseudoType::kPseudoDefault,
                            ControlPseudoState::Open => PseudoType::kPseudoOpen,
                            ControlPseudoState::ActiveOption => PseudoType::kPseudoActiveOption,
                            ControlPseudoState::Filtered => PseudoType::kPseudoFiltered,
                            ControlPseudoState::HasDatalist => PseudoType::kPseudoHasDatalist,
                            ControlPseudoState::Indeterminate => PseudoType::kPseudoIndeterminate,
                        };
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos.insert(pseudo);
                        self.interaction_invalidation_roots
                            .entry(pseudo)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::PlaceholderShown(index) => {
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos
                            .insert(PseudoType::kPseudoPlaceholderShown);
                        self.interaction_invalidation_roots
                            .entry(PseudoType::kPseudoPlaceholderShown)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::EmptyState(parent) => {
                        use crate::selector_checker::ElementInvalidationFlag as E;
                        let empty = self
                            .selectors
                            .borrow()
                            .ElementHasInvalidationFlag(parent, E::StyleAffectedByEmpty);
                        if empty {
                            candidates.insert(parent);
                            // cpp: Element::PseudoStateChanged(kPseudoEmpty).
                            // Character data never changes element sibling
                            // indices, so nth and adjacent-child invalidation do
                            // not participate in this mutation.
                            if dependencies.sibling {
                                if let Some(grandparent) = document.Node(parent).Parent() {
                                    let siblings = document.Node(grandparent).Children();
                                    if let Some(position) =
                                        siblings.iter().position(|&index| index == parent)
                                    {
                                        for &sibling in &siblings[position + 1..] {
                                            AddSubtree(document, sibling, &mut candidates);
                                        }
                                    }
                                }
                            }
                            if dependencies.has {
                                self.InvalidateHasAncestors(document, parent, &mut candidates);
                            }
                        }
                    }
                    StyleChange::AttributeValue(index) => {
                        dirty.insert(index);
                        if document.Node(index).IsHTMLElement("body")
                            && document
                                .StyleState()
                                .attribute_changes
                                .get(&index)
                                .is_some_and(|change| {
                                    change.names.iter().any(|name| {
                                        matches!(name.as_str(), "link" | "vlink" | "alink")
                                    })
                                })
                        {
                            // HTMLBodyElement::ParseAttribute updates the
                            // document TextLinkColors owner and schedules a
                            // subtree recalc because every anchor may change.
                            AddSubtree(document, index, &mut dirty);
                        }
                        if document.Node(index).IsHTMLElement("table")
                            && document
                                .StyleState()
                                .attribute_changes
                                .get(&index)
                                .is_some_and(|change| {
                                    change.names.iter().any(|name| {
                                        matches!(
                                            name.as_str(),
                                            "cellpadding"
                                                | "border"
                                                | "bordercolor"
                                                | "rules"
                                                | "frame"
                                        )
                                    })
                                })
                        {
                            // HTMLTableElement::SetNeedsTableStyleRecalc:
                            // shared cell presentation style changed.
                            AddSubtree(document, index, &mut dirty);
                        }
                        InvalidateSlotAssignmentForNode(document, index, &mut dirty);
                        // HTML href changes also change link pseudo states,
                        // independently of CSS [href] attribute dependencies.
                        if document
                            .StyleState()
                            .attribute_changes
                            .get(&index)
                            .is_some_and(|change| change.names.contains("href"))
                            && matches!(document.Node(index).Name(), "a" | "area" | "link")
                        {
                            self.interaction_changed_nodes
                                .insert(document.Node(index).Id());
                            for pseudo in [
                                PseudoType::kPseudoAnyLink,
                                PseudoType::kPseudoWebkitAnyLink,
                                PseudoType::kPseudoLink,
                                PseudoType::kPseudoVisited,
                            ] {
                                self.interaction_changed_pseudos.insert(pseudo);
                                self.interaction_invalidation_roots
                                    .entry(pseudo)
                                    .or_default()
                                    .insert(index);
                            }
                        }
                        if !self.InvalidateAttributeRelations(
                            document,
                            index,
                            attribute_invalidation_rules
                                .get_or_init(|| {
                                    AttributeInvalidationRuleSets(
                                        &self.translated_rule_sets,
                                        &active_sheets,
                                        old_rule_sets.as_deref(),
                                    )
                                })
                                .as_deref(),
                            &mut candidates,
                        ) {
                            self.InvalidateRelations(
                                document,
                                index,
                                &dependencies,
                                &mut candidates,
                            );
                        } else if dependencies.has {
                            self.InvalidateHasForAttribute(document, index, &mut candidates);
                        }
                    }
                    StyleChange::Node(index) => {
                        dirty.insert(index);
                        InvalidateSlotAssignmentForNode(document, index, &mut dirty);
                        self.InvalidateRelations(document, index, &dependencies, &mut candidates);
                    }
                    StyleChange::ExportParts(index) => {
                        dirty.insert(index);
                        self.InvalidateRelations(document, index, &dependencies, &mut candidates);
                        // cpp: style_engine.cc:2041-2056. Blink schedules the
                        // global part invalidation set on the host. In this
                        // retained owner, that is the attached shadow subtree
                        // whose elements can be forwarded through this map.
                        if dependencies.part {
                            if let Some(shadow_root) = document.ShadowRoot(index) {
                                AddSubtree(document, shadow_root, &mut dirty);
                            }
                        }
                    }
                    StyleChange::InlineStyle(index) => {
                        if state.independent_inline_styles.contains(&index) {
                            inline_dirty.insert(index);
                        } else {
                            dirty.insert(index);
                        }
                        if dependencies.inline_selector {
                            // Attribute selectors can upgrade this subject to a
                            // full recalc; compare their retained signature too.
                            candidates.insert(index);
                            if !self.InvalidateAttributeRelations(
                                document,
                                index,
                                attribute_invalidation_rules
                                    .get_or_init(|| {
                                        AttributeInvalidationRuleSets(
                                            &self.translated_rule_sets,
                                            &active_sheets,
                                            old_rule_sets.as_deref(),
                                        )
                                    })
                                    .as_deref(),
                                &mut candidates,
                            ) {
                                self.InvalidateRelations(
                                    document,
                                    index,
                                    &dependencies,
                                    &mut candidates,
                                );
                            }
                        }
                    }
                    StyleChange::Animation(index) => {
                        dirty.insert(index);
                    }
                    // Chromium's StyleFetchedImage observes its mutable
                    // ImageResourceContent in place. Rechrom publishes an
                    // immutable fetched-image snapshot across this package
                    // boundary, so replace only the affected paint client when
                    // the resource owner publishes its id, geometry or error.
                    StyleChange::Resource(index) => {
                        dirty.insert(index);
                    }
                    StyleChange::Children(parent) => {
                        use crate::selector_checker::{
                            ContainerInvalidationFlag as C, ElementInvalidationFlag as E,
                        };
                        let selectors = self.selectors.borrow();
                        let affected = |flag| selectors.ContainerHasInvalidationFlag(parent, flag);
                        let forward = affected(C::ChildrenAffectedByForwardPositionalRules);
                        let backward = affected(C::ChildrenAffectedByBackwardPositionalRules);
                        let first = affected(C::ChildrenAffectedByFirstChildRules);
                        let last = affected(C::ChildrenAffectedByLastChildRules);
                        let adjacent = affected(C::ChildrenAffectedByDirectAdjacentRules)
                            || affected(C::ChildrenAffectedByIndirectAdjacentRules);
                        let empty =
                            selectors.ElementHasInvalidationFlag(parent, E::StyleAffectedByEmpty);
                        drop(selectors);
                        candidates.insert(parent);
                        InvalidateSlotAssignmentForChildren(document, parent, &mut dirty);
                        // Child-state subjects such as :empty can be on the
                        // left side of a sibling combinator.
                        if dependencies.sibling && empty {
                            if let Some(grandparent) = document.Node(parent).Parent() {
                                let siblings = document.Node(grandparent).Children();
                                if let Some(position) = siblings.iter().position(|&i| i == parent) {
                                    for &sibling in &siblings[position + 1..] {
                                        AddSubtree(document, sibling, &mut candidates);
                                    }
                                }
                            }
                        }
                        // cpp: ContainerNode::CheckForSiblingStyleChanges.
                        // End insertion/removal has no succeeding sibling, so
                        // forward positional and adjacent rules cannot change
                        // existing siblings. Preserve that boundary fact.
                        if let Some(Some(boundaries)) = state.child_change_boundaries.get(&parent) {
                            for boundary in boundaries {
                                let siblings = document.Node(parent).Children();
                                // cpp: StyleEngine::ScheduleNthPseudoInvalidations.
                                // Visit only the sibling range whose index or
                                // reverse index changed. A positional ancestor
                                // may affect descendants, so each range root is
                                // traversed without widening to the parent.
                                if forward {
                                    if let Some(after) = boundary.after {
                                        if let Some(position) =
                                            siblings.iter().position(|&index| index == after)
                                        {
                                            for &sibling in &siblings[position..] {
                                                AddSubtree(document, sibling, &mut candidates);
                                            }
                                        }
                                    }
                                }
                                if backward {
                                    if let Some(before) = boundary.before {
                                        if let Some(position) =
                                            siblings.iter().position(|&index| index == before)
                                        {
                                            for &sibling in &siblings[..=position] {
                                                AddSubtree(document, sibling, &mut candidates);
                                            }
                                        }
                                    }
                                }
                                if first && boundary.before.is_none() {
                                    if let Some(after) = boundary.after {
                                        AddSubtree(document, after, &mut candidates);
                                    }
                                }
                                if last && boundary.after.is_none() {
                                    if let Some(before) = boundary.before {
                                        AddSubtree(document, before, &mut candidates);
                                    }
                                }
                                if adjacent {
                                    if let Some(after) = boundary.after {
                                        if let Some(position) =
                                            siblings.iter().position(|&i| i == after)
                                        {
                                            for &sibling in &siblings[position..] {
                                                AddSubtree(document, sibling, &mut candidates);
                                            }
                                        }
                                    }
                                }
                            }
                        } else if forward || backward || first || last || adjacent {
                            AddSubtree(document, parent, &mut candidates);
                        }
                        if browser_tracing::enabled() {
                            browser_tracing::instant(
                                "style_invalidation",
                                "StyleChildrenInvalidation",
                                &[
                                    ("parent_id", document.Node(parent).Id() as f64),
                                    ("forward", forward as u8 as f64),
                                    ("backward", backward as u8 as f64),
                                    ("first", first as u8 as f64),
                                    ("last", last as u8 as f64),
                                    ("adjacent", adjacent as u8 as f64),
                                    ("empty", empty as u8 as f64),
                                    ("candidates", candidates.len() as f64),
                                ],
                            );
                        }
                        if dependencies.has {
                            self.InvalidateHasAncestors(document, parent, &mut candidates);
                        }
                    }
                }
                if browser_tracing::enabled()
                    && (candidates.len() != candidates_before || dirty.len() != dirty_before)
                {
                    let index = match *change {
                        StyleChange::PlaceholderShown(index)
                        | StyleChange::EmptyState(index)
                        | StyleChange::Directionality(index)
                        | StyleChange::PseudoSelection(index)
                        | StyleChange::Defined(index)
                        | StyleChange::Node(index)
                        | StyleChange::AttributeValue(index)
                        | StyleChange::ControlPseudo(index, _)
                        | StyleChange::UserAction(index, _)
                        | StyleChange::Dragged(index, _)
                        | StyleChange::ExportParts(index)
                        | StyleChange::InlineStyle(index)
                        | StyleChange::Animation(index)
                        | StyleChange::Resource(index)
                        | StyleChange::Children(index) => index,
                    };
                    let node = document.Node(index);
                    let attributes = state.attribute_changes.get(&index);
                    browser_tracing::instant_with_text(
                        "style_invalidation",
                        "StyleChangeInvalidation",
                        &format!(
                            "{change:?} tag={} id={} attrs={:?}",
                            node.Name(),
                            node.FindAttribute("id").map_or("", |a| &a.value),
                            attributes.map(|a| &a.names)
                        ),
                        &[
                            ("node_id", node.Id() as f64),
                            ("candidates_before", candidates_before as f64),
                            ("candidates_after", candidates.len() as f64),
                            (
                                "candidates_added",
                                candidates.len().saturating_sub(candidates_before) as f64,
                            ),
                            (
                                "dirty_added",
                                dirty.len().saturating_sub(dirty_before) as f64,
                            ),
                        ],
                    );
                }
            }
            for &index in &state.inserted_style_subtrees {
                AddSubtree(document, index, &mut dirty);
            }
            drop(dom_invalidation);
            // Rule-set invalidation checks both previously matched rules and
            // current matches. The former survives simultaneous DOM mutations.
            if rule_sets_changed && document_sheets_changed {
                let mut changed_sheets_trace = browser_tracing::span(
                    "style_invalidation",
                    "StyleEngine.InvalidateChangedSheets",
                );
                let precise_changes = old_rule_sets.as_ref().and_then(|old_rules| {
                    ChangedRuleSetSheetIdentities(
                        &self.active_sheets,
                        &active_sheets,
                        old_rules,
                        &self.translated_rule_sets,
                    )
                });
                changed_sheets_trace.set("old_rule_sets", old_rule_sets.is_some() as u8 as f64);
                changed_sheets_trace.set("precise_changes", precise_changes.is_some() as u8 as f64);
                changed_sheets_trace.set(
                    "changed_rule_sets",
                    precise_changes.as_ref().map_or(0, HashSet::len) as f64,
                );
                changed_sheets_trace.set(
                    "signature_context",
                    signature_non_rule_context_unchanged as u8 as f64,
                );
                changed_sheets_trace.set(
                    "rule_set_context",
                    rule_set_invalidation_context_unchanged as u8 as f64,
                );
                changed_sheets_trace.set("ua_unchanged", ua_unchanged as u8 as f64);
                let mut old_sheets_changed = false;
                let mut old_highlight_pseudos = HashSet::new();
                let changed_rules = precise_changes.as_ref().and_then(|changed| {
                    if !rule_set_invalidation_context_unchanged || !ua_unchanged {
                        return None;
                    }
                    let mut rules = Vec::new();
                    let mut media_diff_sheets = HashSet::new();
                    for (position, (sheet, _)) in self.active_sheets.iter().enumerate() {
                        if changed.contains(&(sheet.Identity(), sheet.Revision())) {
                            let scope = self
                                .active_sheet_scopes
                                .get(position)
                                .copied()
                                .flatten()
                                .unwrap_or_else(|| document.Root());
                            let typed = sheet
                                .ParsedBacking::<crate::production_style_sheet::ProductionStyleSheet>()
                                .or_else(|| {
                                    self.typed_sheets
                                        .get(&(sheet.Identity(), sheet.Revision()))
                                        .cloned()
                                })?;
                            if !typed.functions.is_empty() || !typed.mixins.is_empty() { return None; }
                            let old = old_rule_sets.as_ref()?.get(position)?.as_ref()?;
                            old_sheets_changed = true;
                            // Highlights contribute originating-style metadata,
                            // not ordinary transferred declarations/signatures.
                            // Preserve that positive old-match evidence too.
                            for data in old.AllRuleData() {
                                for selector in data.Selector().SimpleSelectors() {
                                    let pseudo = GetPseudoId(selector.GetPseudoType());
                                    if layout_style::style::computed_style_constants::IsHighlightPseudoElement(pseudo) {
                                        old_highlight_pseudos.insert(pseudo);
                                    }
                                }
                            }
                            let key = (sheet.Identity(), sheet.Revision());
                            if media_rule_sets_changed {
                                if let Some(current) = self.translated_rule_sets.get(&key) {
                                    // cpp: RuleSetDiff::CreateDiffRuleset. A
                                    // media change invalidates selectors that
                                    // entered or left the active RuleSet, not
                                    // every selector in the owning sheet.
                                    let difference = ProductionRuleSetDifference(old, current);
                                    // The media attribute on <style>/<link> is
                                    // owner metadata, outside StyleSheetContents.
                                    // Its truth-value can change while the
                                    // retained RuleSet remains byte-for-byte
                                    // identical. Chromium toggles that complete
                                    // ActiveStyleSheet entry; use the owning
                                    // RuleSet when the inner diff is empty.
                                    rules.push((
                                        scope,
                                        if difference.AllRuleData().is_empty() {
                                            old.clone()
                                        } else {
                                            difference
                                        },
                                    ));
                                    media_diff_sheets.insert(key);
                                    continue;
                                }
                            }
                            rules.push((scope, old.clone()));
                        }
                    }
                    for (position, (sheet, _)) in active_sheets.iter().enumerate() {
                        let key = (sheet.Identity(), sheet.Revision());
                        if changed.contains(&key) && !media_diff_sheets.contains(&key) {
                            let scope = active_sheet_scopes
                                .get(position)
                                .copied()
                                .flatten()
                                .unwrap_or_else(|| document.Root());
                            let typed = self.typed_sheets.get(&key)?;
                            if !typed.functions.is_empty() || !typed.mixins.is_empty() { return None; }
                            let ruleset = self.translated_rule_sets.get(&key)?;
                            if !rules.iter().any(|(old_scope, old)| {
                                *old_scope == scope && Rc::ptr_eq(old, ruleset)
                            }) {
                                rules.push((scope, ruleset.clone()));
                            }
                        }
                    }
                    Some(rules)
                });
                changed_sheets_trace.set("changed_rules", changed_rules.is_some() as u8 as f64);
                changed_sheets_trace.set(
                    "rule_sets",
                    changed_rules.as_ref().map_or(0, Vec::len) as f64,
                );
                let dirty_before_changed_sheets = dirty.len();
                let mut invalidated_count = 0usize;
                let mut missing_old_match_count = 0usize;
                // Blink runs ApplyRuleSetInvalidationForTreeScope in element
                // traversal order and keeps SelectorFilter's ancestor stack in
                // step with that walk. Preserve the same order here; iterating
                // a HashSet rebuilds the ancestor filter for almost every node.
                let elements = ConnectedElements(document).collect::<Vec<_>>();
                let invalidated = changed_rules.as_ref().and_then(|rules| {
                    // ApplyRuleSetChanges is scoped. A shadow sheet containing
                    // :host, ::slotted or another tree-scope selector cannot be
                    // checked by the document-scope invalidator, but it also
                    // cannot justify invalidating the entire document. Keep the
                    // precise production matcher for document rules and confine
                    // the compatibility fallback to each changed shadow scope.
                    let document_root = document.Root();
                    let document_rules = rules
                        .iter()
                        .filter(|(scope, _)| *scope == document_root)
                        .map(|(_, rules)| rules.clone())
                        .collect::<Vec<_>>();
                    let shadow_scopes = rules
                        .iter()
                        .filter_map(|(scope, _)| (*scope != document_root).then_some(*scope))
                        .collect::<HashSet<_>>();
                    changed_sheets_trace.set("shadow_fallback_scopes", shadow_scopes.len() as f64);
                    let mut invalidated = if document_rules.is_empty() {
                        HashSet::new()
                    } else {
                        crate::production_rule_matching::InvalidateProductionRuleSets(
                            &document_rules,
                            document,
                            &mut self.selectors.borrow_mut(),
                            &elements
                                .iter()
                                .copied()
                                .filter(|index| !dirty.contains(index))
                                .collect::<Vec<_>>(),
                        )?
                    };
                    InvalidateChangedTreeScopes(document, &shadow_scopes, &mut invalidated);
                    Some(invalidated)
                });
                if let Some(invalidated) = invalidated {
                    invalidated_count = invalidated.len();
                    dirty.extend(invalidated);
                    if old_sheets_changed {
                        for &index in &elements {
                            if dirty.contains(&index) {
                                continue;
                            }
                            // The DOM adapter batches mutation facts. Losing a
                            // current selector match cannot revoke a committed
                            // old match, as mutation-time pending invalidation
                            // already protects it in Blink. Missing provenance
                            // must conservatively recalc; stable node IDs alone
                            // never prove that an old rule did not apply.
                            // An element with no committed ComputedStyle has
                            // no old rule effects to retain. Chromium still
                            // tests the changed RuleSets on that element, but
                            // does not manufacture a recalc for missing style.
                            let old_style = document.ResolvedStyleFor(index);
                            // A pure viewport media change has no selector-state
                            // mutation to preserve. The diff RuleSet above
                            // tested both the entering and leaving rules against
                            // every connected element, matching Blink's
                            // ApplyRuleSetChanges path. A missing Rechrom
                            // equality sidecar is therefore not evidence for a
                            // recalc. Keep the conservative old-match fallback
                            // only when DOM changes were batched with the rule
                            // change and the current tree cannot prove the old
                            // selector state by itself.
                            let missing_old_match = (!media_rule_sets_changed
                                || !document.StyleState().changes.is_empty())
                                && old_style.is_some()
                                && !self.matches.contains_key(&index);
                            let old_highlight = old_style
                                .and_then(|style| unsafe {
                                    style.computed_style_owner.Get().as_ref()
                                })
                                .is_some_and(|style| {
                                    old_highlight_pseudos
                                        .iter()
                                        .any(|pseudo| style.HasPseudoElementStyle(*pseudo))
                                });
                            if missing_old_match || old_highlight {
                                missing_old_match_count += usize::from(dirty.insert(index));
                            }
                        }
                    }
                } else {
                    let mut fallback_trace = browser_tracing::span(
                        "style_invalidation",
                        "StyleEngine.InvalidateFallbackRules",
                    );
                    fallback_trace.set("elements", elements.len() as f64);
                    // Production RuleSet invalidation is the only retained
                    // selector-feature proof. If it cannot represent this
                    // sheet change, schedule one conservative scope recalc.
                    // A second complete old/new selector match before that
                    // recalc has no Chromium counterpart and doubles the hot
                    // path on late stylesheet arrival.
                    fallback_trace.set("full_scope", 1.0);
                    AddSubtree(document, document.Root(), &mut dirty);
                    self.matches.clear();
                }
                changed_sheets_trace.set(
                    "dirty_before_changed_sheets",
                    dirty_before_changed_sheets as f64,
                );
                changed_sheets_trace.set("invalidated", invalidated_count as f64);
                changed_sheets_trace.set(
                    "missing_old_match_invalidated",
                    missing_old_match_count as f64,
                );
                changed_sheets_trace.set("dirty_after_changed_sheets", dirty.len() as f64);
                browser_tracing::instant(
                    "style_invalidation",
                    "StyleChangedSheetInvalidationOutcome",
                    &[
                        ("dirty_before", dirty_before_changed_sheets as f64),
                        ("invalidated", invalidated_count as f64),
                        (
                            "missing_old_match_invalidated",
                            missing_old_match_count as f64,
                        ),
                        ("dirty_after", dirty.len() as f64),
                    ],
                );
            }
            // cpp: style_engine.cc:3225-3231. A ShadowRoot sheet collection
            // update invalidates its scoped subtree plus the exact elements
            // reached through :host and ::slotted. Outer-scope ::part rules
            // can reach into descendant shadow scopes, so a changed ancestor
            // scope also visits those scoped subtrees.
            InvalidateChangedTreeScopes(document, &changed_tree_scopes, &mut dirty);
            for id in &self.interaction_changed_subtrees {
                if let Some(node) = document
                    .FindNodeById(*id)
                    .filter(|&node| ConnectedElement(document, node))
                {
                    AddSubtree(document, node, &mut dirty);
                }
            }
            if !self.interaction_changed_nodes.is_empty() {
                // RuleSet's compiled features select relational subjects.
                // Local user-action state was compared through the production
                // selector backend above; unrelated elements keep their style
                // even when a sheet cannot certify a complete match signature.
                let mut buckets = Vec::new();
                let mut whole_scope = false;
                let mut pending =
                    crate::invalidation::pending_invalidations::PendingInvalidations::default();
                let mut invalidation_dom =
                    crate::persistent_invalidation::PersistentInvalidationDom::new(document);
                for (sheet, _) in active_sheets.iter() {
                    let Some(rules) = self
                        .translated_rule_sets
                        .get(&(sheet.Identity(), sheet.Revision()))
                    else {
                        whole_scope = true;
                        continue;
                    };
                    for pseudo in &self.interaction_changed_pseudos {
                        let Some(set) = rules.Features().pseudo_state_invalidation.get(pseudo)
                        else {
                            continue;
                        };
                        let unscoped_descendants =
                            !rules.Features().scope_pseudo_states.contains(pseudo)
                                && !rules
                                    .Features()
                                    .non_descendant_pseudo_states
                                    .contains(pseudo);
                        if unscoped_descendants {
                            assert!(
                                set.borrow().IsDescendantInvalidationSet()
                                    && !set.borrow().InvalidatesNth()
                            );
                            // cpp: StyleEngine::PseudoStateChangedForElement ->
                            // PendingInvalidations::ScheduleInvalidationSetsForNode.
                            // WholeSubtreeInvalid belongs to this changed element,
                            // never to the complete document.
                            if let Some(roots) = self.interaction_invalidation_roots.get(pseudo) {
                                for &root in roots {
                                    pending.ScheduleInvalidationSetsForNode(
                                        &crate::invalidation::invalidation_set::InvalidationLists {
                                            descendants: vec![set.clone()],
                                            siblings: Vec::new(),
                                        },
                                        &root,
                                        &mut invalidation_dom,
                                    );
                                }
                            }
                            continue;
                        }
                        let set = set.borrow();
                        whole_scope |= set.WholeSubtreeInvalid();
                        buckets.extend(set.Ids().into_iter().map(|s| SelectorBucket::Id(s.Utf8())));
                        buckets.extend(
                            set.Classes()
                                .into_iter()
                                .map(|s| SelectorBucket::Class(s.Utf8())),
                        );
                        buckets.extend(
                            set.Attributes()
                                .into_iter()
                                .map(|s| SelectorBucket::Attribute(s.Utf8())),
                        );
                        buckets.extend(
                            set.TagNames()
                                .into_iter()
                                .map(|s| SelectorBucket::Tag(s.Utf8())),
                        );
                        buckets.extend(
                            set.CustomPseudoNames()
                                .into_iter()
                                .map(|s| SelectorBucket::CustomPseudo(s.Utf8())),
                        );
                    }
                }
                {
                    use crate::invalidation::invalidation_dom::InvalidationDom;
                    let root = document.Root();
                    let element = invalidation_dom.document_element(&root);
                    crate::invalidation::style_invalidator::StyleInvalidator::new(
                        pending.GetPendingInvalidationMap(),
                    )
                    .Invalidate(&root, element, &mut invalidation_dom);
                    for (index, change) in invalidation_dom.changes {
                        if change == crate::invalidation::invalidation_dom::StyleChangeType::SubtreeStyleChange {
                            AddSubtree(document, index, &mut candidates);
                        } else {
                            candidates.insert(index);
                        }
                    }
                }
                browser_tracing::instant(
                    "style_invalidation",
                    "StyleInteractionInvalidation",
                    &[
                        ("whole_scope", whole_scope as u8 as f64),
                        ("buckets", buckets.len() as f64),
                        ("candidates", candidates.len() as f64),
                        (
                            "pseudo",
                            self.interaction_changed_pseudos
                                .iter()
                                .next()
                                .map_or(0.0, |p| *p as u16 as f64),
                        ),
                    ],
                );
                let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
                for index in ConnectedElements(document) {
                    if whole_scope
                        || buckets
                            .iter()
                            .any(|bucket| bucket.Matches(document, index, quirks))
                    {
                        candidates.insert(index);
                    }
                    // Element's own computed style/control state must be refreshed
                    // even when its ordinary matched-rule signature is equal.
                    if self
                        .interaction_changed_nodes
                        .contains(&document.Node(index).Id())
                    {
                        dirty.insert(index);
                    }
                }
            }
            let _trace =
                browser_tracing::span("style_invalidation", "StyleEngine.InvalidateCandidates");
            for index in candidates {
                if dirty.contains(&index) || !ConnectedElement(document, index) {
                    continue;
                }
                candidate_checks += 1;
                incomplete_candidates += usize::from(
                    self.matches
                        .get(&index)
                        .is_some_and(|signature| !signature.complete),
                );
                let element_scope = document
                    .TreeScopeRoot(document.CorrespondingSVGElement(index).unwrap_or(index));
                let element_sheets = scoped_sheets
                    .get(&element_scope)
                    .map_or(&[][..], Vec::as_slice);
                if self.CandidateRequiresRecalc(
                    document,
                    index,
                    media,
                    element_sheets,
                    environment_variables,
                    signature_context_unchanged,
                    signature_non_rule_context_unchanged,
                    ordinary_signature_complete,
                ) {
                    dirty.insert(index);
                }
            }
        }
        // cpp: StyleRecalcChange::RecalcContainerQueryDependent and
        // ShouldUpdatePseudoElement. Keep container-dependent subjects in the
        // retained traversal when DOM/style changes can affect container
        // selection or computed query values. Other elements are not dirtied
        // merely because a sheet contains @container. A size/state publication
        // starts at its owning container and reaches flat-tree descendants.
        let container_invalidation = browser_tracing::span(
            "style_invalidation",
            "StyleEngine.InvalidateContainerDependents",
        );
        let mut container_dependents = 0;
        let container_selection_changed = !document.StyleState().changes.is_empty();
        self.container_dependent_elements
            .retain(|&index| ConnectedElement(document, index));
        if !all_dirty
            && (container_selection_changed || !self.invalidated_container_nodes.is_empty())
        {
            for &index in &self.container_dependent_elements {
                if !ConnectedElement(document, index) {
                    continue;
                }
                let in_changed_container = container_selection_changed || {
                    let mut ancestor = Some(index);
                    let mut affected = false;
                    while let Some(node) = ancestor {
                        if self.invalidated_container_nodes.contains(&node) {
                            affected = true;
                            break;
                        }
                        ancestor = FlatTreeStyleParentElement(document, node);
                    }
                    affected
                };
                if in_changed_container {
                    dirty.insert(index);
                    container_dependents += 1;
                }
            }
        }
        // cpp: Node::SetNeedsStyleRecalc -> SVGElement::SetNeedsStyleRecalcForInstances.
        // Source dirtiness reaches its corresponding instances. Unrelated
        // lifecycle work must not dirty every <use> shadow tree. Host inheritance
        // propagates through the normal flat-tree traversal, and changed sheets
        // already invalidate their exposed TreeScopes above.
        let mut svg_instance_dependents = 0;
        if !all_dirty {
            for index in document.SVGInstanceElements() {
                if ConnectedElement(document, index)
                    && document
                        .CorrespondingSVGElement(index)
                        .is_some_and(|source| dirty.contains(&source))
                    && dirty.insert(index)
                {
                    svg_instance_dependents += 1;
                }
            }
        }
        // Keep independently modified declarations separate until every other
        // invalidation source has upgraded its subjects to ordinary recalc.
        let incremental_style_candidates = inline_dirty
            .difference(&dirty)
            .copied()
            .collect::<HashSet<_>>();
        dirty.extend(inline_dirty);
        dirty.retain(|&index| ConnectedElement(document, index));
        drop(container_invalidation);
        if browser_tracing::enabled() {
            let state = document.StyleState();
            browser_tracing::instant(
                "style_invalidation",
                "StyleRecalcInvalidation",
                &[
                    ("all_dirty", all_dirty as u8 as f64),
                    ("font_features_changed", font_features_changed as u8 as f64),
                    ("registry_changed", registry_changed as u8 as f64),
                    ("environment_changed", environment_changed as u8 as f64),
                    (
                        "conservative_scope_invalidation",
                        conservative_scope_invalidation as u8 as f64,
                    ),
                    (
                        "state_all_dirty",
                        document.StyleState().all_dirty as u8 as f64,
                    ),
                    ("container_dependents", container_dependents as f64),
                    ("svg_instance_dependents", svg_instance_dependents as f64),
                    ("candidate_checks", candidate_checks as f64),
                    ("incomplete_candidates", incomplete_candidates as f64),
                    (
                        "ordinary_signature_complete",
                        ordinary_signature_complete as u8 as f64,
                    ),
                    (
                        "signature_context_unchanged",
                        signature_context_unchanged as u8 as f64,
                    ),
                    ("dirty_elements", dirty.len() as f64),
                    (
                        "interaction_nodes",
                        self.interaction_changed_nodes.len() as f64,
                    ),
                    (
                        "interaction_pseudos",
                        self.interaction_changed_pseudos.len() as f64,
                    ),
                    ("changes", state.changes.len() as f64),
                    (
                        "animation_changes",
                        state
                            .changes
                            .iter()
                            .filter(|c| matches!(c, StyleChange::Animation(_)))
                            .count() as f64,
                    ),
                    (
                        "node_changes",
                        state
                            .changes
                            .iter()
                            .filter(|c| {
                                matches!(c, StyleChange::Node(_) | StyleChange::AttributeValue(_))
                            })
                            .count() as f64,
                    ),
                    ("sheet_changes", sheet_changes.len() as f64),
                ],
            );
        }
        let mut ensure_path = HashSet::new();
        if let Some(target) = ensure_target {
            let mut ancestor = Some(target);
            while let Some(index) = ancestor {
                if document.ResolvedStyleFor(index).is_some() {
                    break;
                }
                ensure_path.insert(index);
                ancestor = FlatTreeStyleParentElement(document, index);
            }
            dirty.clear();
            dirty.extend(ensure_path.iter().copied());
        }
        // ChildNeedsStyleRecalc equivalent: enter only paths to dirty elements;
        // inherited differences can extend traversal during style resolution.
        let mut visit = DirtyPathVisitSet::new(document.NodeCount());
        for &index in &dirty {
            let mut ancestor = Some(index);
            while let Some(index) = ancestor {
                if !visit.insert(index) {
                    break;
                }
                ancestor = FlatTreeStyleParentElement(document, index);
            }
            // Inactive fallback and unassigned light-DOM roots intentionally
            // have no flat-tree parent, but the single retained traversal must
            // still enter their DOM/shadow carrier path to resolve them from
            // initial style. Assigned nodes are reached through their slot.
            let mut carrier = Some(index);
            while let Some(index) = carrier {
                visit.insert(index);
                carrier = document
                    .AssignedSlot(index)
                    .or_else(|| document.ParentOrShadowHostElement(index));
            }
        }
        browser_tracing::instant(
            "style_invalidation",
            "StyleInvalidationOutcome",
            &[
                ("dirty_elements", dirty.len() as f64),
                ("visit_elements", visit.len() as f64),
            ],
        );
        if visit.is_empty() {
            self.invalidated_container_nodes.clear();
            self.interaction_changed_nodes.clear();
            self.interaction_changed_subtrees.clear();
            self.interaction_changed_pseudos.clear();
            self.interaction_invalidation_roots.clear();
            self.sheet_revision = Some(revision);
            self.active_sheets = active_sheets;
            self.active_sheet_scopes = active_sheet_scopes;
            if environment_changed {
                self.environment = Some((media.clone(), compatibility_mode));
            }
            self.sheet_dependencies = sheet_dependencies;
            FinishUpdate(
                document_owner,
                StyleUpdateStats {
                    rule_sets_built,
                    ..Default::default()
                },
                StyleUpdateImpact::default(),
            );
            return Ok(StyleUpdateImpact::default());
        }
        let production_resolver_rule_sets = self
            .RetainedProductionResolverRuleSets(
                document,
                media,
                &sheets,
                &active_sheets,
                &active_sheet_scopes,
            )
            .ok_or(DocumentStyleError::Unsupported(
                "production-resolver-rule-set-bundle",
            ))?;
        drop(invalidation_trace);
        let mut recalc_trace = browser_tracing::span("style", "StyleEngine.RecalcStyle");
        recalc_trace.set("visit_marks", visit.len() as f64);
        let recalc_setup_trace = browser_tracing::span("style", "StyleEngine.RecalcSetup");
        let mut recalc_visited_nodes = 0usize;
        let mut recalc_children_probed = 0usize;
        // The cache owns a bounded set of immutable preparation records, each
        // validated against the exact RuleSet inputs of a request. Like
        // StyleResolver::ua_rule_set_groups_ and ScopedStyleResolver's
        // CascadeLayerMap, both owners survive style updates and are released
        // whenever the active RuleSets are synchronized again. No DOM state
        // survives here.
        let rule_collections = self
            .retained_rule_collections
            .get_or_insert_with(|| {
                Rc::new(
                    crate::resolver::production_style_resolver::ProductionRuleCollectionCache::default(),
                )
            })
            .clone();
        let resolver_batch = self
            .retained_resolver_batch
            .get_or_insert_with(|| {
                Rc::new(
                    crate::resolver::production_style_resolver::ProductionResolverBatch::ForMediaControls(
                        production_resolver_rule_sets
                            .media_controls_user_agent
                            .clone(),
                        production_resolver_rule_sets
                            .forced_media_controls_user_agent
                            .clone(),
                    ),
                )
            })
            .clone();
        // MatchResult carries the exact highlight names which matched each
        // originating element. No document-wide selector inventory is needed.
        // Build and install each immutable style in traversal order. The
        // translated StyleResolver owns Blink's initial-style lifecycle; this
        // engine only supplies its immutable host environment.
        if !self
            .initial_style
            .as_ref()
            .is_some_and(|(initial_media, settings, _)| {
                initial_media == media && *settings == self.color_scheme_settings
            })
        {
            self.initial_style = Some((
                media.clone(),
                self.color_scheme_settings,
                crate::resolver::production_style_resolver::InitialStyleForDocument(
                    media,
                    self.color_scheme_settings,
                ),
            ));
        }
        let initial_root = self.initial_style.as_ref().unwrap().2.clone();
        let initial_root_ref = unsafe { &*initial_root.Get() };
        // Record only identities needed by the exceptional SVG resource pass.
        // Ordinary styles are installed on their element as soon as recalc for
        // that element finishes.
        let mut changed_style_nodes = HashSet::with_capacity(dirty.len());
        let mut pending_reattach = HashSet::new();
        let mut cleared = Vec::new();
        let mut computed_style = HashMap::<usize, Persistent<ComputedStyle>>::new();
        let mut stack = vec![(
            document.Root(),
            None,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
        )];
        let mut stats = StyleUpdateStats {
            rule_sets_built,
            ..Default::default()
        };
        let mut custom_pass_through_nodes = 0usize;
        let mut custom_pass_candidates = 0usize;
        let mut custom_pass_rejected_dirty = 0usize;
        let mut custom_pass_rejected_inherited = 0usize;
        let mut custom_pass_rejected_explicit = 0usize;
        let mut custom_pass_rejected_subtree = 0usize;
        let mut custom_pass_rejected_ensure = 0usize;
        let mut custom_pass_rejected_registry = 0usize;
        let mut custom_pass_rejected_parent = 0usize;
        let mut custom_pass_rejected_signature = 0usize;
        let mut custom_pass_rejected_old_custom = 0usize;
        let mut custom_pass_rejected_old_parent = 0usize;
        let mut custom_pass_rejected_dependencies = 0usize;
        let mut custom_pass_rejected_referenced_change = 0usize;
        let mut custom_pass_variable_free = 0usize;
        let mut custom_pass_exact_dependencies = 0usize;
        let mut custom_pass_suppressed = 0usize;
        let mut resolve_dirty = 0usize;
        let mut resolve_inherited = 0usize;
        let mut resolve_inherited_custom = 0usize;
        let mut resolve_explicit = 0usize;
        let mut resolve_subtree = 0usize;
        let mut resolve_missing = 0usize;
        let mut resolve_ensured = 0usize;
        let mut impact = StyleUpdateImpact::default();
        let mut pending_matches = HashMap::new();
        let mut pending_values = HashMap::new();
        let mut pending_custom_properties = HashMap::new();
        let mut retained_suppressed = HashSet::new();
        let mut pending_container_dependencies = Vec::new();
        let mut custom_properties = HashMap::<usize, Rc<CustomProperties>>::new();
        let mut custom_property_change_cache =
            HashMap::<(usize, usize), Rc<HashSet<std::string::String>>>::new();
        let mut root_font = media.em_size;
        drop(recalc_setup_trace);
        while let Some((
            index,
            parent_index,
            ancestor_none,
            inherited,
            inherited_custom,
            explicit,
            subtree,
            _at_shadow_boundary,
            has_scroller_ancestor_with_scroll_marker_group,
        )) = stack.pop()
        {
            recalc_visited_nodes += 1;
            let mut resolved_to_commit = None;
            let mut clear_current_style = false;
            let document = &*document_owner;
            let node = document.Node(index);
            let element = node.Type() == DOMNodeType::kElement;
            let element_scope =
                document.TreeScopeRoot(document.CorrespondingSVGElement(index).unwrap_or(index));
            let element_sheets = scoped_sheets
                .get(&element_scope)
                .map_or(&[][..], Vec::as_slice);
            let mut next_parent = parent_index;
            let mut none = ancestor_none;
            let mut child_inherited = inherited;
            let mut child_custom = inherited_custom;
            let mut child_explicit = explicit;
            let mut child_subtree = subtree;
            if element {
                let old = document.ResolvedStyleFor(index);
                // Element::RecalcOwnStyle only resolves with a stored parent
                // style. A display:none parent normally stores no style; its
                // descendants lose old/ensured styles without selector matching.
                if ensure_target.is_none()
                    && parent_index.is_some_and(|parent| !computed_style.contains_key(&parent))
                {
                    if let Some(old) = old {
                        if !unsafe { old.computed_style_owner.Get().as_ref() }
                            .is_some_and(|style| style.IsEnsuredInDisplayNone())
                        {
                            impact.Merge(StyleUpdateImpact::TREE);
                        }
                        stats.changed_nodes += 1;
                        child_subtree = true;
                    }
                    cleared.push(index);
                    clear_current_style = true;
                    if self
                        .matches
                        .get(&index)
                        .is_some_and(|signature| signature.style_complete)
                        && self.custom_properties.contains_key(&index)
                    {
                        retained_suppressed.insert(index);
                    }
                    next_parent = Some(index);
                    child_inherited = false;
                    child_custom = false;
                    child_explicit = false;
                } else {
                    let inherited_custom_properties = parent_index
                        .and_then(|parent| custom_properties.get(&parent))
                        .cloned();
                    let old_computed_style =
                        old.and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() });
                    let old_custom = self.custom_properties.get(&index).cloned();
                    let old_parent_custom =
                        parent_index.and_then(|parent| self.custom_properties.get(&parent));
                    let custom_pass_through_base = if !inherited_custom {
                        false
                    } else {
                        custom_pass_candidates += 1;
                        if dirty.contains(&index) {
                            custom_pass_rejected_dirty += 1;
                            false
                        } else if inherited {
                            custom_pass_rejected_inherited += 1;
                            false
                        } else if explicit {
                            custom_pass_rejected_explicit += 1;
                            false
                        } else if subtree {
                            custom_pass_rejected_subtree += 1;
                            false
                        } else if ensure_target.is_some() {
                            custom_pass_rejected_ensure += 1;
                            false
                        } else if !self.property_registry.IsEmpty() {
                            custom_pass_rejected_registry += 1;
                            false
                        } else if inherited_custom_properties.is_none() {
                            custom_pass_rejected_parent += 1;
                            false
                        } else if !self
                            .matches
                            .get(&index)
                            .is_some_and(|signature| signature.style_complete)
                        {
                            custom_pass_rejected_signature += 1;
                            false
                        } else {
                            true
                        }
                    };
                    // A variable-free node's computed map is exactly its
                    // parent's map. A variable-using node can also pass the
                    // update through when none of the changed parent names was
                    // read by its previous complete cascade. In that case keep
                    // local winning declarations and patch only inherited
                    // names, avoiding selector matching and the full cascade.
                    let pass_through_custom_properties = custom_pass_through_base
                        .then(|| {
                            let parent = inherited_custom_properties.as_ref()?;
                            if old_computed_style
                                .is_some_and(|style| !StyleHasVariableDependencies(style))
                            {
                                custom_pass_variable_free += 1;
                                return Some((parent.clone(), true));
                            }
                            let Some(old) = old_custom.as_ref() else {
                                custom_pass_rejected_old_custom += 1;
                                return None;
                            };
                            let Some(old_parent) = old_parent_custom else {
                                custom_pass_rejected_old_parent += 1;
                                return None;
                            };
                            let Some(dependencies) = self
                                .matches
                                .get(&index)
                                .and_then(|signature| signature.variable_dependencies.as_ref())
                            else {
                                custom_pass_rejected_dependencies += 1;
                                return None;
                            };
                            let key = (old_parent.values.root_id(), parent.values.root_id());
                            let changed = custom_property_change_cache
                                .entry(key)
                                .or_insert_with(|| {
                                    Rc::new(ChangedCustomPropertyNames(old_parent, parent))
                                })
                                .clone();
                            if changed
                                .iter()
                                .any(|name| dependencies.referenced.contains(name))
                            {
                                custom_pass_rejected_referenced_change += 1;
                                return None;
                            }
                            custom_pass_exact_dependencies += 1;
                            if old_computed_style.is_none() {
                                custom_pass_suppressed += 1;
                            }
                            let inherited_value_changed = changed
                                .iter()
                                .any(|name| !dependencies.local.contains(name));
                            Some((
                                PatchInheritedCustomProperties(
                                    old,
                                    parent,
                                    &changed,
                                    &dependencies.local,
                                ),
                                inherited_value_changed,
                            ))
                        })
                        .flatten();
                    let pass_through_custom = pass_through_custom_properties.is_some();
                    let reason_dirty = dirty.contains(&index);
                    let reason_inherited_custom = inherited_custom && !pass_through_custom;
                    let reason_missing = old.is_none() && !pass_through_custom;
                    let reason_ensured = old.is_some_and(|s| {
                        s.computed_style_owner.Get().is_null()
                            || unsafe { &*s.computed_style_owner.Get() }.IsEnsuredInDisplayNone()
                    });
                    let reason_explicit =
                        explicit && old.is_none_or(|s| s.has_explicit_inheritance != Some(false));
                    let must_resolve = if ensure_target.is_some() {
                        ensure_path.contains(&index)
                    } else {
                        reason_dirty
                            || inherited
                            || reason_inherited_custom
                            || subtree
                            || reason_missing
                            || reason_ensured
                            || reason_explicit
                    };
                    if !must_resolve {
                        let old_custom = old_custom.unwrap_or_default();
                        let (next_custom, next_custom_changed) = if pass_through_custom {
                            pass_through_custom_properties
                                .expect("custom pass-through computed a retained map")
                        } else {
                            (old_custom.clone(), false)
                        };
                        if pass_through_custom {
                            custom_pass_through_nodes += 1;
                            pending_custom_properties.insert(index, next_custom.clone());
                        }
                        custom_properties.insert(index, next_custom);
                        if let Some(old) = old {
                            computed_style.insert(index, old.computed_style_owner.clone());
                            let old_computed_style = unsafe { &*old.computed_style_owner.Get() };
                            none |= old_computed_style.Display() == EDisplay::kNone
                                && !UsesSVGHiddenContainer(document, index, old_computed_style);
                            if parent_index.is_none() {
                                root_font = old_computed_style.GetFontDescription().SpecifiedSize();
                            }
                            child_custom = next_custom_changed;
                        } else {
                            // A retained suppressed node has no DOM ComputedStyle
                            // or layout object. Its complete dependency sidecar
                            // proves this inherited change cannot alter display.
                            none = true;
                            child_custom = false;
                            retained_suppressed.insert(index);
                        }
                        next_parent = Some(index);
                        child_inherited = false;
                        child_explicit = false;
                    } else {
                        resolve_dirty += reason_dirty as usize;
                        resolve_inherited += inherited as usize;
                        resolve_inherited_custom += reason_inherited_custom as usize;
                        resolve_explicit += reason_explicit as usize;
                        resolve_subtree += subtree as usize;
                        resolve_missing += reason_missing as usize;
                        resolve_ensured += reason_ensured as usize;
                        stats.resolved_nodes += 1;
                        let prepare_trace =
                            browser_tracing::span("style", "StyleEngine.PrepareResolverInputs");
                        let incremental_style = incremental_style_candidates.contains(&index)
                            && ensure_target.is_none()
                            && !inherited
                            && !explicit
                            && !subtree
                            && !resource_changed
                            && environment_variables.is_none()
                            && self
                                .matches
                                .get(&index)
                                .is_some_and(|signature| signature.style_complete)
                            && old.is_some_and(|old| {
                                !unsafe { &*old.computed_style_owner.Get() }
                                    .IsEnsuredInDisplayNone()
                            });
                        if !incremental_style {
                            self.selectors.borrow().ResetSubjectMatchFlags(index);
                        }
                        let parent_handle =
                            parent_index.and_then(|p| computed_style.get(&p)).cloned();
                        let parent = parent_handle.as_ref().map(|style| unsafe { &*style.Get() });
                        let root_handle = document
                            .Node(document.Root())
                            .Children()
                            .iter()
                            .copied()
                            .find(|&candidate| {
                                document.Node(candidate).Type() == DOMNodeType::kElement
                            })
                            .and_then(|root_index| computed_style.get(&root_index))
                            .cloned();
                        let root_style = root_handle.as_ref().map(|style| unsafe { &*style.Get() });
                        let inherited_custom = parent_index
                            .and_then(|parent| custom_properties.get(&parent))
                            .cloned();
                        // cpp: StyleResolver::ApplyBaseStyleNoCache
                        // (style_resolver.cc:1736-1944). HTML, SVG and MathML
                        // each retain the namespace-specific default RuleSet that
                        // MatchUARules selects. This is the sole base-style path:
                        // its typed result owns computed style style and custom properties.
                        let rule_sets = &production_resolver_rule_sets;
                        self.translated_rule_shadow_stats.elements_probed += 1;
                        self.translated_rule_shadow_stats
                            .translated_style_resolver_attempts += 1;
                        let resolver_environment = CascadeEnvironment::new(environment_variables);
                        let resolver_attribute_source =
                            PersistentAttributeSource::new(document, index, true);
                        let resolver_attribute_state = CascadeAttributeState::new();
                        let resolver_attributes = AttributeResolver::new(
                            &resolver_attribute_source,
                            &resolver_attribute_state,
                            false,
                        );
                        let resolver_substitution = SubstitutionContext {
                            environment: Some(&resolver_environment),
                            attributes: Some(&resolver_attributes),
                        };
                        let resolver_images = DocumentURLImageResolver {
                            document,
                            originating_index: index,
                        };
                        let registered_container_properties = self
                            .registered_container_properties
                            .as_deref()
                            .unwrap_or(&self.property_registry);
                        let container_runtime = crate::resolver::production_container_runtime::ProductionContainerRuntime {
                                document,
                                media,
                                states: &self.container_states,
                snapped_dependencies:Some(&self.snapped_query_dependencies),
                                stored_custom: &self.custom_properties,
                                current_styles: Some(&computed_style),
                                current_custom: Some(&custom_properties),
                                environment: environment_variables,
                                registered: Some(registered_container_properties),
                            };
                        let mut collaborators = crate::resolver::production_style_resolver::ProductionBaseStyleCollaborators::ordinary(root_font);
                        let selector_backend = self
                            .selectors
                            .borrow_mut()
                            .StyleMatchSession(document)
                            .Backend();
                        collaborators.rule_collections = Some(rule_collections.clone());
                        collaborators.resolver_batch = Some(resolver_batch.clone());
                        collaborators.declarations = Some(self.declarations.clone());
                        collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
                        collaborators.html_quirks_user_agent_rules =
                            rule_sets.html_quirks_user_agent.clone();
                        collaborators.forced_colors_user_agent_rules =
                            rule_sets.forced_colors_user_agent.clone();
                        collaborators.pseudo_element_user_agent_rules =
                            rule_sets.marker_user_agent.clone();
                        collaborators.fullscreen_user_agent_rules =
                            rule_sets.fullscreen_user_agent.clone();
                        collaborators.root_style = root_handle.clone();
                        collaborators.color_scheme_settings = self.color_scheme_settings;
                        collaborators.text_link_text_color =
                            self.resolver_dependencies.text_link_text_color;
                        collaborators.link_color = self.resolver_dependencies.link_color;
                        collaborators.visited_link_color =
                            self.resolver_dependencies.visited_link_color;
                        collaborators.active_link_color =
                            self.resolver_dependencies.active_link_color;
                        collaborators.is_document_element = parent.is_none();
                        collaborators.subject_node = Some(index);
                        collaborators.is_ensuring_style = ensure_target.is_some();
                        if incremental_style {
                            let variable_dependencies =
                                self.matches[&index].variable_dependencies.as_deref();
                            collaborators.incremental_style = Some(
                                    crate::resolver::production_style_resolver::ProductionIncrementalStyle {
                                        custom_properties: self.custom_properties.get(&index).cloned().unwrap_or_default(),
                                        matched_signatures: &self.matches[&index].values[..self.matches[&index].base_len],
                                        referenced_custom_properties: variable_dependencies.map(|dependencies| &dependencies.referenced),
                                        local_custom_properties: variable_dependencies.map(|dependencies| &dependencies.local),
                                    });
                        }
                        collaborators.container_runtime = Some(&container_runtime);
                        collaborators.parent_custom_properties = inherited_custom.as_deref();
                        collaborators.substitution_context = resolver_substitution;
                        collaborators.image_resolver = Some(&resolver_images);
                        collaborators.property_registry = Some(&self.property_registry);
                        collaborators.function_registry = Some(function_registry);
                        collaborators.font_metrics = self.font_metrics.as_deref();
                        let animation_samples = document.AnimationStyles(document.Node(index).Id());
                        let animation_interpolations = if animation_samples.is_empty() {
                            Ok(None)
                        } else {
                            crate::resolver::production_style_cascade::ParseAnimationInterpolations(
                                animation_samples,
                                DocumentParserMode(document),
                            )
                            .map(Some)
                        };
                        let animation_interpolations = match animation_interpolations {
                            Ok(interpolations) => interpolations,
                            Err(failures) => {
                                self.translated_rule_shadow_stats
                                    .translated_style_resolver_failures += 1;
                                if {
                                    static ENV_SWITCH: std::sync::OnceLock<bool> =
                                        std::sync::OnceLock::new();
                                    *ENV_SWITCH.get_or_init(|| {
                                        std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()
                                    })
                                } {
                                    eprintln!(
                                        "translated StyleResolver interpolation failure node={index}: {failures:?}"
                                    );
                                }
                                return Err(DocumentStyleError::Unsupported(
                                    "animation-sample-parse",
                                ));
                            }
                        };
                        let transition_samples =
                            document.TransitionStyles(document.Node(index).Id());
                        let transition_interpolations = if transition_samples.is_empty() {
                            Ok(None)
                        } else {
                            crate::resolver::production_style_cascade::ParseTransitionInterpolations(
                                    transition_samples,
                                    DocumentParserMode(document),
                                )
                                .map(Some)
                        };
                        let transition_interpolations = match transition_interpolations {
                            Ok(interpolations) => interpolations,
                            Err(failures) => {
                                self.translated_rule_shadow_stats
                                    .translated_style_resolver_failures += 1;
                                if {
                                    static ENV_SWITCH: std::sync::OnceLock<bool> =
                                        std::sync::OnceLock::new();
                                    *ENV_SWITCH.get_or_init(|| {
                                        std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()
                                    })
                                } {
                                    eprintln!(
                                        "translated StyleResolver transition failure node={index}: {failures:?}"
                                    );
                                }
                                return Err(DocumentStyleError::Unsupported(
                                    "transition-sample-parse",
                                ));
                            }
                        };
                        collaborators.animations = animation_interpolations.as_ref();
                        collaborators.transitions = transition_interpolations.as_ref();
                        collaborators.matched_properties_cache =
                            Some(self.matched_properties_cache.clone());
                        collaborators.selectors = Some(self.selectors.clone());
                        collaborators.selector_backend = Some(selector_backend.clone());
                        collaborators.interaction = self.selectors.borrow().interaction;
                        drop(prepare_trace);
                        let translated_output = match crate::resolver::production_style_resolver::ApplyBaseStyleBuilderForElement(
                                crate::resolver::production_style_resolver::ProductionBaseStyleInputs {
                                    matching: crate::resolver::production_style_resolver::ProductionRuleMatchingInputs {
                                        document,
                                        element_index: index,
                                        media,
                                        html_user_agent_rules: rule_sets.html_user_agent.clone(),
                                        svg_user_agent_rules: rule_sets.svg_user_agent.clone(),
                                        mathml_user_agent_rules: rule_sets.mathml_user_agent.clone(),
                                        author_rule_sets: rule_sets.author.clone(),
                                    },
                                    parent: parent_handle.clone(),
                                    collaborators,
                                },
                            ) {
                                Ok(output) => {
                                    // cpp: StyleResolver::ResolveStyle keeps one
                                    // StyleResolverState builder until TakeStyle.
                                    // The resolver hands that same builder over;
                                    // the adjustments below run on it and the
                                    // style is taken once after them.
                                    let mut translated = output.style;
                                    resolver_environment.ApplyState(&mut translated);
                                    resolver_attribute_state.ApplyState(&mut translated);
                                    let metrics = &output.metrics;
                                    self.translated_rule_shadow_stats.incremental_style_updates += metrics.incremental_style_updates;
                                    self.resolver_dependencies.Merge(metrics);
                                    self.translated_rule_shadow_stats.translated_collector_calls +=
                                        metrics.collector_calls;
                                    self.translated_rule_shadow_stats.candidates_considered +=
                                        metrics.candidates_considered;
                                    self.translated_rule_shadow_stats.selector_matches +=
                                        metrics.selector_matches;
                                    self.translated_rule_shadow_stats
                                        .translated_property_sets_transferred +=
                                        metrics.transferred_property_sets;
                                    self.translated_rule_shadow_stats
                                        .translated_property_sets_consumed +=
                                        metrics.transferred_property_sets;
                                    self.translated_rule_shadow_stats.typed_declarations_used +=
                                        metrics.transferred_property_sets;
                                    if metrics.matched_property_sets != 0
                                        || metrics.has_animations
                                    {
                                        self.translated_rule_shadow_stats
                                            .translated_style_cascade_attempts += 1;
                                        self.translated_rule_shadow_stats
                                            .translated_style_cascade_applied += 1;
                                        if parent.is_none() {
                                            self.translated_rule_shadow_stats
                                                .translated_style_cascade_root_attempts += 1;
                                            self.translated_rule_shadow_stats
                                                .translated_style_cascade_root_applied += 1;
                                        }
                                        if metrics.registry_dependent {
                                            self.translated_rule_shadow_stats
                                                .translated_style_cascade_registered_attempts += 1;
                                            self.translated_rule_shadow_stats
                                                .translated_style_cascade_registered_applied += 1;
                                        }
                                        if metrics.has_animations {
                                            self.translated_rule_shadow_stats
                                                .translated_style_cascade_animation_attempts += 1;
                                            self.translated_rule_shadow_stats
                                                .translated_style_cascade_animation_applied += 1;
                                        }
                                    }
                                    let translated_output = (
                                        translated,
                                        output.custom_properties,
                                        output.matched_signatures,
                                        output.variable_dependencies_complete.then(|| {
                                            RetainedVariableDependencies {
                                                referenced: output.referenced_custom_properties,
                                                local: output.local_custom_properties,
                                            }
                                        }),
                                    );
                                    self.translated_rule_shadow_stats
                                        .translated_style_resolver_applied += 1;
                                    translated_output
                                }
                                Err(failures) => {
                                    self.translated_rule_shadow_stats
                                        .translated_style_resolver_failures += 1;
                                    if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()) } {
                                        eprintln!(
                                            "translated StyleResolver failure node={index}: {failures:?}"
                                        );
                                    }
                                    return Err(DocumentStyleError::Unsupported(
                                        "production-style-resolver",
                                    ));
                                }
                            };
                        let (
                            mut builder,
                            computed_custom,
                            mut matched_signatures,
                            mut variable_dependencies,
                        ) = translated_output;
                        if node.IsElement("marker", DOMNamespace::kSVG) {
                            let inputs = node.SVGMarkerLengthInputs();
                            if inputs.HasUnparsed() {
                                builder.SetHasVariableReference();
                            }
                            if inputs.HasAttributeReference() {
                                builder.SetHasAttrFunction();
                            }
                            inputs.VisitReferences(
                                |name| {
                                    if let Some(dependencies) = &mut variable_dependencies {
                                        dependencies.referenced.insert(name);
                                    }
                                },
                                |name| {
                                    builder.SetHasEnv();
                                    if name == "safe-area-inset-bottom" {
                                        builder.SetHasEnvSafeAreaInsetBottom();
                                    }
                                },
                            );
                        }
                        let values = HashMap::new();
                        let base_signature_len = matched_signatures.len();
                        ApplyTextControlInnerEditorCustomStyle(document, index, &mut builder);
                        // cpp: MatchResult::SetHasPseudoElementStyle and
                        // StyleResolver::ApplyBaseStyleNoCache (1928). Public pseudo bits
                        // describe matched rules, independently of generated boxes.
                        let mut generated_pseudo_trace = browser_tracing::span(
                            "style_resolve",
                            "StyleEngine.ResolveGeneratedPseudos",
                        );
                        generated_pseudo_trace.set("node_id", node.Id() as f64);
                        let mut pseudo_match_trace =
                            browser_tracing::span("style", "StyleEngine.MatchGeneratedPseudoRules");
                        let mut pseudo_rules = Vec::new();
                        let mut pseudo_flags = PseudoIdFlags::default();
                        for (pseudo_index, kind) in
                            PseudoStyleKind::MATCH_TARGETS.into_iter().enumerate()
                        {
                            let can_match = match kind {
                                PseudoStyleKind::Marker => matches!(
                                    builder.Display(),
                                    EDisplay::kListItem
                                        | EDisplay::kInlineListItem
                                        | EDisplay::kFlowRootListItem
                                        | EDisplay::kInlineFlowRootListItem
                                ),
                                PseudoStyleKind::Placeholder => {
                                    node.IsHTMLElement("input") || node.IsHTMLElement("textarea")
                                }
                                PseudoStyleKind::BeforeMarker | PseudoStyleKind::AfterMarker => {
                                    let origin = if kind == PseudoStyleKind::BeforeMarker {
                                        PseudoStyleKind::Before
                                    } else {
                                        PseudoStyleKind::After
                                    };
                                    builder.HasPseudoElementStyle(origin.Id())
                                }
                                _ => builder.HasPseudoElementStyle(kind.Id()),
                            };
                            if !can_match {
                                continue;
                            }
                            let rules = self.CollectRules(
                                document,
                                index,
                                media,
                                element_sheets,
                                &scoped_sheets,
                                Some(kind),
                                Some(&computed_style),
                                Some(&custom_properties),
                                environment_variables,
                                None,
                            )?;
                            matched_signatures.extend(
                                rules
                                    .rules
                                    .iter()
                                    .filter(|rule| rule.rule_identity.rule_identity != 0)
                                    .map(|rule| {
                                        (
                                            rule.rule_identity,
                                            rule.specificity | (((pseudo_index + 1) as u32) << 24),
                                            rule.proximity,
                                        )
                                    }),
                            );
                            // cpp: StyleResolver::ForEachUARulesForElement.
                            // Default marker rules are requested for the generated
                            // marker itself. Counting them on every ordinary
                            // element creates a marker bit with no cached style,
                            // making even equal styles differ as kPseudoElementStyle.
                            if !kind.IsNestedMarker()
                                && rules.rules.iter().any(|rule| !rule.user_agent_pseudo_sheet)
                            {
                                pseudo_flags.MaybeSet(kind.Id());
                            }
                            pseudo_rules.push((kind, rules));
                        }
                        pseudo_match_trace.set("collect_rules_calls", pseudo_rules.len() as f64);
                        drop(pseudo_match_trace);
                        let adjust_trace =
                            browser_tracing::span("style", "StyleEngine.AdjustResolvedStyle");
                        // MatchResult carries generated and highlight pseudo bits.
                        // Merge those typed flags with the pseudo styles resolved
                        // below without replacing either source of metadata.
                        for value in PseudoId::kFirstPublicPseudoId.value()
                            ..=PseudoId::kLastTrackedPublicPseudoId.value()
                        {
                            let pseudo_id = PseudoId::from_bits(value);
                            if builder.HasPseudoElementStyle(pseudo_id) {
                                pseudo_flags.MaybeSet(pseudo_id);
                            }
                        }
                        builder.SetPseudoElementStyles(pseudo_flags.Bits());
                        // cpp: StyleAdjuster::AdjustStyleForDisplay. The final computed
                        // display depends on the layout parent: flex/grid children are
                        // blockified in addition to roots, floats and out-of-flow boxes.
                        // Keep this in StyleEngine so Layout consumes the same immutable
                        // ComputedStyle object that Paint and invalidation observe.
                        let display_parent = parent.unwrap_or(initial_root_ref);
                        AdjustComputedDisplayForLayout(
                            &mut builder,
                            display_parent,
                            &DisplayAdjustmentContext {
                                is_root: parent.is_none(),
                                ..Default::default()
                            },
                        );
                        // cpp: Element::RecalcHighlightStyles (element.cc:6747-6828)
                        // and StyleResolver::StyleForHighlightPseudoElement
                        // (style_resolver.cc:10642-10652). Highlight pseudos are
                        // computed style cached styles on the originating ComputedStyle;
                        // they are not generated PseudoElement boxes. Each request
                        // inherits highlight properties from the parent's matching
                        // highlight style and initializes the remaining properties
                        // from this element's ordinary originating style.
                        self.ResolveFontFeatureValues(&mut builder);
                        if ensure_target.is_some() {
                            builder.SetIsEnsuredInDisplayNone();
                        }
                        // HTMLInputElement::AdjustStyle -> RangeInputType::AdjustStyle,
                        // html_input_element.cc:2571-2573; range_input_type.cc:296-299.
                        if document.InputType(index)
                            == Some(dom::persistent_document::DOMInputType::kRange)
                        {
                            layout_style::style::range_input_style::AdjustRangeInputStyle(
                                &mut builder,
                            );
                        }
                        let ordinary_style =
                            Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
                        let originating_style = unsafe { &*ordinary_style.Get() };
                        let mut style = ordinary_style.clone();
                        {
                            let mut requests = Vec::<(
                                PseudoId,
                                Option<AtomicString>,
                                SearchTextRequest,
                                *const ComputedStyle,
                            )>::new();
                            let parent_highlights = parent.map(|style| style.HighlightData());
                            // cpp: Element::RecalcHighlightStyles. The ordinary
                            // collector marks highlights matching this element;
                            // a document-wide rule inventory is not that match.
                            // Unmatched elements retain inherited HighlightData.
                            let has_highlight = |id| originating_style.HasPseudoElementStyle(id);
                            if has_highlight(PseudoId::kPseudoIdSelection) {
                                requests.push((
                                    PseudoId::kPseudoIdSelection,
                                    None,
                                    SearchTextRequest::kNone,
                                    parent_highlights
                                        .map_or(std::ptr::null(), |data| data.Selection()),
                                ));
                            }
                            if has_highlight(PseudoId::kPseudoIdSearchText) {
                                requests.push((
                                    PseudoId::kPseudoIdSearchText,
                                    None,
                                    SearchTextRequest::kCurrent,
                                    parent_highlights
                                        .map_or(std::ptr::null(), |data| data.SearchTextCurrent()),
                                ));
                                requests.push((
                                    PseudoId::kPseudoIdSearchText,
                                    None,
                                    SearchTextRequest::kNotCurrent,
                                    parent_highlights.map_or(std::ptr::null(), |data| {
                                        data.SearchTextNotCurrent()
                                    }),
                                ));
                            }
                            if has_highlight(PseudoId::kPseudoIdTargetText) {
                                requests.push((
                                    PseudoId::kPseudoIdTargetText,
                                    None,
                                    SearchTextRequest::kNone,
                                    parent_highlights
                                        .map_or(std::ptr::null(), |data| data.TargetText()),
                                ));
                            }
                            if has_highlight(PseudoId::kPseudoIdSpellingError) {
                                requests.push((
                                    PseudoId::kPseudoIdSpellingError,
                                    None,
                                    SearchTextRequest::kNone,
                                    parent_highlights
                                        .map_or(std::ptr::null(), |data| data.SpellingError()),
                                ));
                            }
                            if has_highlight(PseudoId::kPseudoIdGrammarError) {
                                requests.push((
                                    PseudoId::kPseudoIdGrammarError,
                                    None,
                                    SearchTextRequest::kNone,
                                    parent_highlights
                                        .map_or(std::ptr::null(), |data| data.GrammarError()),
                                ));
                            }
                            if has_highlight(PseudoId::kPseudoIdHighlight) {
                                if let Some(names) =
                                    unsafe { originating_style.CustomHighlightNames().as_ref() }
                                {
                                    for name in names.iter() {
                                        requests.push((
                                            PseudoId::kPseudoIdHighlight,
                                            Some(name.clone()),
                                            SearchTextRequest::kNone,
                                            parent_highlights.map_or(std::ptr::null(), |data| {
                                                data.CustomHighlight(name)
                                            }),
                                        ));
                                    }
                                }
                            }

                            if !requests.is_empty() {
                                {
                                    let rule_sets = &production_resolver_rule_sets;
                                    let mut highlight_builder =
                                        ComputedStyleBuilder::from_style(originating_style);
                                    // Keep every produced style rooted until the
                                    // completed originating style owns the Member
                                    // edges in StyleHighlightData.
                                    let mut highlight_roots = Vec::with_capacity(requests.len());
                                    for (pseudo_id, argument, search_text, highlight_parent) in
                                        requests
                                    {
                                        let resolver_environment =
                                            CascadeEnvironment::new(environment_variables);
                                        let resolver_attribute_source =
                                            PersistentAttributeSource::new(document, index, true);
                                        let resolver_attribute_state = CascadeAttributeState::new();
                                        let resolver_attributes = AttributeResolver::new(
                                            &resolver_attribute_source,
                                            &resolver_attribute_state,
                                            false,
                                        );
                                        let resolver_substitution = SubstitutionContext {
                                            environment: Some(&resolver_environment),
                                            attributes: Some(&resolver_attributes),
                                        };
                                        let resolver_images = DocumentURLImageResolver {
                                            document,
                                            originating_index: index,
                                        };
                                        let root_handle = root_style.map(|root| {
                                            Persistent::from_ptr(
                                                root as *const ComputedStyle as *mut ComputedStyle,
                                            )
                                        });
                                        let highlight_parent =
                                            (!highlight_parent.is_null()).then(|| {
                                                Persistent::from_ptr(highlight_parent.cast_mut())
                                            });
                                        let registered_container_properties = self
                                            .registered_container_properties
                                            .as_deref()
                                            .unwrap_or(&self.property_registry);
                                        let container_runtime = crate::resolver::production_container_runtime::ProductionContainerRuntime {
                                        document,
                                        media,
                                        states: &self.container_states,
                snapped_dependencies:Some(&self.snapped_query_dependencies),
                                        stored_custom: &self.custom_properties,
                                        current_styles: Some(&computed_style),
                                        current_custom: Some(&custom_properties),
                                        environment: environment_variables,
                                        registered: Some(registered_container_properties),
                                    };
                                        let mut collaborators = crate::resolver::production_style_resolver::ProductionBaseStyleCollaborators::ordinary(root_font);
                                        collaborators.rule_collections =
                                            Some(rule_collections.clone());
                                        collaborators.resolver_batch = Some(resolver_batch.clone());
                                        collaborators.declarations =
                                            Some(self.declarations.clone());
                                        collaborators.vtt_style_sheets =
                                            Some(self.vtt_style_sheets.clone());
                                        collaborators.html_quirks_user_agent_rules =
                                            rule_sets.html_quirks_user_agent.clone();
                                        collaborators.forced_colors_user_agent_rules =
                                            rule_sets.forced_colors_user_agent.clone();
                                        collaborators.pseudo_element_user_agent_rules =
                                            rule_sets.marker_user_agent.clone();
                                        collaborators.fullscreen_user_agent_rules =
                                            rule_sets.fullscreen_user_agent.clone();
                                        collaborators.root_style = root_handle;
                                        collaborators.color_scheme_settings =
                                            self.color_scheme_settings;
                                        collaborators.text_link_text_color =
                                            self.resolver_dependencies.text_link_text_color;
                                        collaborators.link_color =
                                            self.resolver_dependencies.link_color;
                                        collaborators.visited_link_color =
                                            self.resolver_dependencies.visited_link_color;
                                        collaborators.active_link_color =
                                            self.resolver_dependencies.active_link_color;
                                        collaborators.pseudo_id = pseudo_id;
                                        collaborators.pseudo_argument = argument.clone();
                                        collaborators.search_text = search_text;
                                        collaborators.originating_style =
                                            Some(ordinary_style.clone());
                                        collaborators.subject_node = Some(index);
                                        collaborators.container_runtime = Some(&container_runtime);
                                        // Highlight custom properties inherit from
                                        // the originating element, per the source
                                        // highlight cascade path; highlight color
                                        // properties inherit through `parent`.
                                        collaborators.parent_custom_properties =
                                            Some(computed_custom.as_ref());
                                        collaborators.substitution_context = resolver_substitution;
                                        collaborators.image_resolver = Some(&resolver_images);
                                        collaborators.property_registry =
                                            Some(&self.property_registry);
                                        collaborators.function_registry = Some(function_registry);
                                        collaborators.font_metrics = self.font_metrics.as_deref();
                                        collaborators.matched_properties_cache =
                                            Some(self.matched_properties_cache.clone());
                                        collaborators.selectors = Some(self.selectors.clone());
                                        collaborators.selector_backend =
                                            Some(selector_backend.clone());
                                        collaborators.interaction =
                                            self.selectors.borrow().interaction;
                                        match crate::resolver::production_style_resolver::ApplyBaseStyleBuilderForElement(
                                        crate::resolver::production_style_resolver::ProductionBaseStyleInputs {
                                            matching: crate::resolver::production_style_resolver::ProductionRuleMatchingInputs {
                                                document,
                                                element_index: index,
                                                media,
                                                html_user_agent_rules: rule_sets.html_user_agent.clone(),
                                                svg_user_agent_rules: rule_sets.svg_user_agent.clone(),
                                                mathml_user_agent_rules: rule_sets.mathml_user_agent.clone(),
                                                author_rule_sets: rule_sets.author.clone(),
                                            },
                                            parent: highlight_parent,
                                            collaborators,
                                        },
                                    ) {
                                        Ok(output) => {
                                            self.resolver_dependencies.Merge(&output.metrics);
                                            self.translated_rule_shadow_stats
                                                .translated_collector_calls +=
                                                output.metrics.collector_calls;
                                            self.translated_rule_shadow_stats
                                                .candidates_considered +=
                                                output.metrics.candidates_considered;
                                            self.translated_rule_shadow_stats.selector_matches +=
                                                output.metrics.selector_matches;
                                            // A global typed candidate need not
                                            // match this originating element.
                                            // Chromium only marks/recalculates
                                            // the pseudo when its MatchResult
                                            // contains declarations.
                                            if output.metrics.matched_property_sets == 0 {
                                                continue;
                                            }
                                            let mut resolved_highlight = output.style;
                                            resolver_environment
                                                .ApplyState(&mut resolved_highlight);
                                            resolver_attribute_state
                                                .ApplyState(&mut resolved_highlight);
                                            self.ResolveFontFeatureValues(&mut resolved_highlight);
                                            let resolved_highlight = Rc::new(Persistent::from_ptr(
                                                resolved_highlight.TakeStyle()
                                                    as *mut ComputedStyle,
                                            ));
                                            let pointer = resolved_highlight.Get();
                                            let computed_style = unsafe { &*pointer };
                                            if computed_style.HasVariableDeclaration()
                                                || computed_style.HasVariableReference()
                                            {
                                                MergePseudoVariableDependencies(
                                                    &mut variable_dependencies,
                                                    output.variable_dependencies_complete,
                                                    &output.referenced_custom_properties,
                                                );
                                            }
                                            match (pseudo_id, search_text, argument.as_ref()) {
                                                (PseudoId::kPseudoIdSelection, _, _) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetSelection(pointer),
                                                (PseudoId::kPseudoIdSearchText, SearchTextRequest::kCurrent, _) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetSearchTextCurrent(pointer),
                                                (PseudoId::kPseudoIdSearchText, SearchTextRequest::kNotCurrent, _) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetSearchTextNotCurrent(pointer),
                                                (PseudoId::kPseudoIdTargetText, _, _) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetTargetText(pointer),
                                                (PseudoId::kPseudoIdSpellingError, _, _) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetSpellingError(pointer),
                                                (PseudoId::kPseudoIdGrammarError, _, _) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetGrammarError(pointer),
                                                (PseudoId::kPseudoIdHighlight, _, Some(name)) => highlight_builder
                                                    .AccessHighlightData()
                                                    .SetCustomHighlight(name, pointer),
                                                _ => unreachable!("invalid highlight style request"),
                                            }
                                            matched_signatures.extend(output.matched_signatures);
                                            highlight_roots.push(resolved_highlight);
                                        }
                                        Err(failures) => {
                                            self.translated_rule_shadow_stats
                                                .translated_style_resolver_failures += 1;
                                            if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()) }
                                            {
                                                eprintln!(
                                                    "translated highlight StyleResolver failure node={index} pseudo={pseudo_id:?}: {failures:?}"
                                                );
                                            }
                                            return Err(DocumentStyleError::Unsupported(
                                                "production-highlight-style-resolver",
                                            ));
                                        }
                                    }
                                    }
                                    style = Persistent::from_ptr(
                                        highlight_builder.TakeStyle() as *mut ComputedStyle
                                    );
                                    drop(highlight_roots);
                                }
                            }
                        }
                        // Element::RecalcOwnStyle (element.cc:5104-5117) updates
                        // the same canonical DisplayLockContext and adjusts its
                        // ComputedStyle owner before the source difference.
                        style = document.AdjustInputImageStyle(index, style);
                        match document.DateTimeEditCustomStyle(
                            index,
                            unsafe { &*style.Get() },
                            &DateTimeTextMetrics(self.font_metrics.as_deref()),
                            media.device_pixel_ratio,
                        ) {
                            Ok(Some(custom)) => style = custom,
                            Ok(None) => {}
                            Err(
                                dom::persistent_document::DateTimeCustomStyleError::FontPending,
                            ) => return Err(DocumentStyleError::FontPending),
                            Err(_) => {
                                return Err(DocumentStyleError::Unsupported(
                                    "date-time-native-custom-style",
                                ));
                            }
                        }

                        // MenuListInnerElement::CustomStyleForLayoutObject,
                        // cc:22-127. Native UA class identity supplies the host;
                        // this runs before equality/diff and attachment, using
                        // the same parent and SelectType option-style owners.
                        if let Some((
                            select,
                            dom::persistent_document::DOMSelectUAPartKind::MenuListInner,
                        )) = document.SelectUAPart(index)
                        {
                            let parent = document
                                .ResolvedStyleFor(select)
                                .and_then(|s| s.ComputedStyle())
                                .expect("select styled before its UA inner");
                            if !parent.HasBaseEffectiveAppearance() {
                                let option_owner = document.SelectOptionStyleOwner(select);
                                let option_style = option_owner.borrow();
                                let height = self
                                    .font_metrics
                                    .as_ref()
                                    .and_then(|resolver| {
                                        resolver.Metrics(parent.GetFontDescription())
                                    })
                                    .map(|m| m.Height() as f32);
                                let custom = layout_style::style::menu_list_inner_style::MenuListInnerCustomStyle(
                                    parent, unsafe { option_style.Get().as_ref() },
                                    document.AutofillState(select) != dom::persistent_document::DOMAutofillState::kNotFilled,
                                    height, document.SelectRemoveOverflowHiddenEnabled(),
                                    &self.menu_list_theme, self.menu_list_native_theme_metrics.expect("native select styling requires actual Theme popup metrics"),
                                );
                                style = Persistent::from_ptr(custom as *mut ComputedStyle);
                            }
                        }
                        style = document.AdjustStyleForDisplayLock(
                            index,
                            style,
                            has_scroller_ancestor_with_scroll_marker_group,
                        );
                        drop(adjust_trace);
                        let final_style = unsafe { &*style.Get() };
                        if parent.is_none() {
                            root_font = final_style.GetFontDescription().SpecifiedSize()
                        }
                        if ensure_target.is_none()
                            && !ShouldStoreComputedStyle(document, index, final_style)
                        {
                            let mut signature = RetainedRuleSignature::with_base(
                                matched_signatures,
                                base_signature_len,
                                ordinary_signature_complete
                                    && OrdinarySignatureElement(document, index),
                            );
                            signature.style_complete = true;
                            signature.variable_dependencies = variable_dependencies.map(Rc::new);
                            pending_matches.insert(index, signature);
                            pending_custom_properties.insert(index, computed_custom.clone());
                            custom_properties.insert(index, computed_custom);
                            retained_suppressed.insert(index);
                            if let Some(old) = old {
                                if !unsafe { old.computed_style_owner.Get().as_ref() }
                                    .is_some_and(|style| style.IsEnsuredInDisplayNone())
                                {
                                    impact.Merge(StyleUpdateImpact::TREE);
                                }
                                stats.changed_nodes += 1;
                                child_subtree = true;
                            }
                            cleared.push(index);
                            clear_current_style = true;
                            none = true;
                            next_parent = Some(index);
                            child_inherited = false;
                            child_custom = false;
                            child_explicit = false;
                        } else {
                            let own_none = final_style.Display() == EDisplay::kNone;
                            // cpp: SVGGElement::CreateLayoutObject. display:none g
                            // attaches LayoutSVGHiddenContainer; that object suppresses
                            // drawing while keeping descendant resource objects alive.
                            let svg_hidden_container =
                                UsesSVGHiddenContainer(document, index, final_style);
                            none |= own_none && !svg_hidden_container;
                            let mut resolved = ResolvedNodeStyle::default();
                            resolved.own_display_contents =
                                final_style.Display() == EDisplay::kContents;
                            resolved.display_contents = resolved.own_display_contents;
                            resolved.own_generates_box = svg_hidden_container
                                || (!own_none && !resolved.own_display_contents);
                            resolved.generates_box = !none && resolved.own_generates_box;
                            resolved.has_explicit_inheritance =
                                Some(final_style.HasExplicitInheritance());
                            resolved.SetComputedStyleOwner(style.clone());
                            let compare_trace = browser_tracing::span(
                                "style_diff",
                                "StyleEngine.CompareResolvedStyle",
                            );
                            let old_computed_style =
                                old.and_then(|s| unsafe { s.computed_style_owner.Get().as_ref() });
                            // cpp: computed style.cc:407-500; element.cc:5562-5583.
                            // Propagation is decided by the translated computed style style
                            // difference, not by a hand-maintained projection subset.
                            let difference = old_computed_style
                                .map_or(ComputedStyleDifference::kDescendantAffecting, |old| {
                                    style_diff::ComputeDifference(old, final_style)
                                });
                            let old_custom = self.custom_properties.get(&index).cloned();
                            let custom_changed = old_custom.as_deref().is_none_or(|old| {
                                !CustomPropertiesEquivalent(old, &computed_custom)
                            });
                            // A child's highlight style inherits from the matching
                            // highlight style on its flat-tree parent. That dependency
                            // is separate from ordinary CSS inheritance and therefore
                            // must explicitly schedule descendants when the computed style
                            // highlight cache changes.
                            let highlight_changed = old_computed_style.is_none_or(|old| {
                                old.HighlightData() != final_style.HighlightData()
                            });
                            let suppression_changed = old
                                .is_none_or(|s| s.generates_box != resolved.generates_box)
                                || old_computed_style.is_some_and(|old| {
                                    (old.Display() == EDisplay::kNone) != own_none
                                });
                            drop(compare_trace);
                            if browser_tracing::enabled() {
                                browser_tracing::instant(
                                    "style_diff",
                                    "StylePropagation",
                                    &[
                                        ("node_id", node.Id() as f64),
                                        ("ancestor_display_none", ancestor_none as u8 as f64),
                                        ("had_style", old_computed_style.is_some() as u8 as f64),
                                        ("difference", difference as u8 as f64),
                                        ("custom_changed", custom_changed as u8 as f64),
                                        ("had_custom", old_custom.is_some() as u8 as f64),
                                        (
                                            "old_custom_values",
                                            old_custom
                                                .as_deref()
                                                .map_or(0, |value| value.values.len())
                                                as f64,
                                        ),
                                        ("new_custom_values", computed_custom.values.len() as f64),
                                        (
                                            "old_registered_values",
                                            old_custom
                                                .as_deref()
                                                .map_or(0, |value| value.registered_values.len())
                                                as f64,
                                        ),
                                        (
                                            "new_registered_values",
                                            computed_custom.registered_values.len() as f64,
                                        ),
                                        ("highlight_changed", highlight_changed as u8 as f64),
                                        ("suppression_changed", suppression_changed as u8 as f64),
                                        (
                                            "initial_data_changed",
                                            old_computed_style.is_none_or(|old| {
                                                old.InitialData() != final_style.InitialData()
                                            }) as u8
                                                as f64,
                                        ),
                                    ],
                                );
                            }
                            child_inherited = difference
                                >= ComputedStyleDifference::kIndependentInherited
                                || highlight_changed;
                            child_custom = custom_changed;
                            child_subtree |= suppression_changed
                                || difference == ComputedStyleDifference::kDescendantAffecting;
                            // Source: core/dom/element.cc:5880-5891. A change
                            // in the root's unconditional scrollbar size
                            // changes every viewport-unit conversion. Clear
                            // only viewport-dependent cache entries and force
                            // descendant recalc after the new root style has
                            // entered the current computed style-style map.
                            if parent.is_none()
                                && old_computed_style.is_none_or(|old| {
                                    old.UnconditionalScrollbarSize()
                                        != final_style.UnconditionalScrollbarSize()
                                })
                            {
                                self.matched_properties_cache.ClearViewportDependent();
                                child_subtree = true;
                            }
                            // cpp: StyleResolver::ResolveStyle(StyleRequest),
                            // Element::GetCachedPseudoElementStyle. Pseudos inherit from
                            // their originating element and have a separate match result.
                            let before_has_marker = pseudo_rules.iter().any(|(kind, rules)| {
                                *kind == PseudoStyleKind::BeforeMarker && !rules.rules.is_empty()
                            });
                            let after_has_marker = pseudo_rules.iter().any(|(kind, rules)| {
                                *kind == PseudoStyleKind::AfterMarker && !rules.rules.is_empty()
                            });
                            let mut before_custom = None;
                            let mut after_custom = None;
                            for (kind, rules) in pseudo_rules
                                .iter()
                                .filter(|(kind, _)| !kind.IsNestedMarker())
                            {
                                let output = self.ResolvePseudoStyle(
                                    document,
                                    index,
                                    *kind,
                                    &resolved,
                                    &computed_custom,
                                    &mut variable_dependencies,
                                    initial_root_ref,
                                    root_font,
                                    media,
                                    environment_variables,
                                    &rules,
                                    Some(function_registry),
                                    !none,
                                    match kind {
                                        PseudoStyleKind::Before => before_has_marker,
                                        PseudoStyleKind::After => after_has_marker,
                                        _ => false,
                                    },
                                    Some(&*production_resolver_rule_sets),
                                    &rule_collections,
                                    &resolver_batch,
                                    &computed_style,
                                    &custom_properties,
                                    root_style,
                                )?;
                                match kind {
                                    PseudoStyleKind::Before => {
                                        if let Some(output) = output {
                                            before_custom = Some(output.custom_properties);
                                            resolved.before = Some(output.pseudo);
                                        }
                                    }
                                    PseudoStyleKind::After => {
                                        if let Some(output) = output {
                                            after_custom = Some(output.custom_properties);
                                            resolved.after = Some(output.pseudo);
                                        }
                                    }
                                    PseudoStyleKind::FirstLetter => {
                                        resolved.first_letter = output.map(|output| output.pseudo)
                                    }
                                    PseudoStyleKind::Placeholder => {
                                        resolved.placeholder = output.map(|output| output.pseudo)
                                    }
                                    PseudoStyleKind::Marker => {
                                        resolved.marker = output.map(|output| output.pseudo)
                                    }
                                    PseudoStyleKind::BeforeMarker
                                    | PseudoStyleKind::AfterMarker => {
                                        unreachable!(
                                            "nested markers resolve after their originating pseudo"
                                        )
                                    }
                                }
                            }
                            for kind in
                                [PseudoStyleKind::BeforeMarker, PseudoStyleKind::AfterMarker]
                            {
                                let Some((_, rules)) =
                                    pseudo_rules.iter().find(|(target, _)| *target == kind)
                                else {
                                    continue;
                                };
                                let (parent_pseudo, parent_custom, old_marker) = match kind {
                                    PseudoStyleKind::BeforeMarker => (
                                        resolved.before.as_ref(),
                                        before_custom.as_ref(),
                                        old.and_then(|style| style.before.as_ref())
                                            .and_then(|pseudo| pseudo.marker.as_deref()),
                                    ),
                                    PseudoStyleKind::AfterMarker => (
                                        resolved.after.as_ref(),
                                        after_custom.as_ref(),
                                        old.and_then(|style| style.after.as_ref())
                                            .and_then(|pseudo| pseudo.marker.as_deref()),
                                    ),
                                    _ => unreachable!(),
                                };
                                let (Some(parent_pseudo), Some(parent_custom)) =
                                    (parent_pseudo, parent_custom)
                                else {
                                    continue;
                                };
                                let marker = self.ResolveNestedMarkerStyle(
                                    document,
                                    index,
                                    kind,
                                    parent_pseudo,
                                    parent_custom,
                                    &mut variable_dependencies,
                                    old_marker,
                                    initial_root_ref,
                                    root_font,
                                    media,
                                    environment_variables,
                                    rules,
                                    Some(function_registry),
                                    !none,
                                    &production_resolver_rule_sets,
                                    &rule_collections,
                                    &resolver_batch,
                                    &computed_style,
                                    &custom_properties,
                                    root_style,
                                )?;
                                match kind {
                                    PseudoStyleKind::BeforeMarker => {
                                        resolved.before.as_mut().unwrap().marker =
                                            marker.map(Box::new)
                                    }
                                    PseudoStyleKind::AfterMarker => {
                                        resolved.after.as_mut().unwrap().marker =
                                            marker.map(Box::new)
                                    }
                                    _ => unreachable!(),
                                }
                            }
                            generated_pseudo_trace.set("requested", pseudo_rules.len() as f64);
                            drop(generated_pseudo_trace);
                            let mut signature = RetainedRuleSignature::with_base(
                                matched_signatures,
                                base_signature_len,
                                ordinary_signature_complete
                                    && OrdinarySignatureElement(document, index),
                            );
                            signature.style_complete = true;
                            signature.variable_dependencies = variable_dependencies.map(Rc::new);
                            pending_matches.insert(index, signature);
                            let mut finalize_trace = browser_tracing::span(
                                "style_resolve",
                                "StyleEngine.FinalizeResolvedStyle",
                            );
                            // The preliminary difference controls inheritance. Compare
                            // again after cache population so pseudo content changes
                            // participate in the computed style public-pseudo difference.
                            let final_difference = {
                                let _diff_trace = browser_tracing::span(
                                    "style_diff",
                                    "ComputedStyle.ComputeFinalDifference",
                                );
                                if pseudo_rules.is_empty() {
                                    // No generated-pseudo cache was touched since the
                                    // preliminary comparison; the same immutable inputs
                                    // cannot produce a different computed style style difference.
                                    difference
                                } else {
                                    old_computed_style.map_or(
                                        ComputedStyleDifference::kDescendantAffecting,
                                        |old| style_diff::ComputeDifference(old, final_style),
                                    )
                                }
                            };
                            let equal = final_difference == ComputedStyleDifference::kEqual
                        // Generated style equality deliberately excludes these
                        // derived flags. A real page/preference update still
                        // publishes their newly computed computed style values.
                        && old_computed_style.is_some_and(|old| {
                            // A query cache must become an ordinary style even
                            // when its physical box stays suppressed (SVG g).
                            old.IsEnsuredInDisplayNone() == final_style.IsEnsuredInDisplayNone()
                                && old.DarkColorScheme() == final_style.DarkColorScheme()
                                && old.ColorSchemeForced() == final_style.ColorSchemeForced()
                                && old.ColorSchemeFlagsIsNormal() == final_style.ColorSchemeFlagsIsNormal()
                                && old.DependsOnSizeContainerQueries() == final_style.DependsOnSizeContainerQueries()
                                && old.FirstLineDependsOnSizeContainerQueries() == final_style.FirstLineDependsOnSizeContainerQueries()
                                && old.HighlightsDependOnSizeContainerQueries() == final_style.HighlightsDependOnSizeContainerQueries()
                                && old.DependsOnStyleContainerQueries() == final_style.DependsOnStyleContainerQueries()
                                && old.DependsOnScrollStateContainerQueries() == final_style.DependsOnScrollStateContainerQueries()
                                && old.DependsOnAnchoredContainerQueries() == final_style.DependsOnAnchoredContainerQueries()
                                && old.HighlightPseudoElementStylesDependOnContainerUnits() == final_style.HighlightPseudoElementStylesDependOnContainerUnits()
                        })
                        // ::placeholder uses an internal PseudoId and is not
                        // covered by ComputedStyle's public-pseudo flag loop.
                        // Its form-control lifecycle still owns a distinct cache.
                        && old_computed_style.is_some_and(|old| PseudoStyleKind::DIRECT.into_iter().all(|kind| {
                            old.GetCachedPseudoElementStyleWithoutArgument(kind.Id())
                                == final_style.GetCachedPseudoElementStyleWithoutArgument(kind.Id())
                        }))
                        // ApplyComputedStyleDiff keeps forced descendant
                        // traversal separate from value equality. child_subtree
                        // already carries that traversal below; it must not
                        // force publishing an unchanged style on every child.
                        && old.is_some_and(|old| {
                            // Normalize only this unpublished result, and only
                            // after computed style equality has been established. A
                            // changed style needs no cloned comparison payload.
                            // Equal styles retain the committed computed style owner;
                            // a projection mismatch restores the new owner.
                            resolved.SetComputedStyleOwner(old.computed_style_owner.clone());
                            if old == &resolved { true } else {
                                resolved.SetComputedStyleOwner(style.clone());
                                false
                            }
                        });
                            finalize_trace.set("equal", equal as u8 as f64);
                            child_explicit = !equal;
                            pending_values.insert(index, values);
                            // cpp: style_variables.cc:16-35. Chromium makes
                            // independently built equal roots canonical after
                            // equality. Reuse the complete old immutable owner
                            // here so every following descendant sees pointer
                            // identity instead of rescanning the same large
                            // inherited variable map.
                            let computed_custom = old_custom
                                .filter(|_| !custom_changed)
                                .unwrap_or(computed_custom);
                            pending_custom_properties.insert(index, computed_custom.clone());
                            custom_properties.insert(index, computed_custom);
                            // A root font change also invalidates rem users outside ordinary
                            // inheritance. Until unit dependency flags are retained, visit
                            // the connected document for that source-defined dependency.
                            if parent.is_none()
                                && old_computed_style.is_some_and(|old| {
                                    old.GetFontDescription().SpecifiedSize()
                                        != final_style.GetFontDescription().SpecifiedSize()
                                })
                            {
                                child_subtree = true;
                            }
                            // Equality above already retained the committed owner.
                            // Retain the computed style dependency facts for the next targeted
                            // container recalc; no arena-wide style/flag scan is needed.
                            pending_container_dependencies.push((
                                index,
                                ContainerQueryDependent(unsafe {
                                    &*resolved.computed_style_owner.Get()
                                }),
                            ));
                            computed_style.insert(index, resolved.computed_style_owner.clone());
                            // `equal` already proved full projection equality. Avoid
                            // traversing the same large boundary payload a second time.
                            if !equal && old != Some(&resolved) {
                                stats.changed_nodes += 1;
                                let visual_impact = if ensure_target.is_none() {
                                    let (change, reattach) =
                                        StyleImpact(document, index, old, &resolved);
                                    impact.Merge(change);
                                    if reattach {
                                        pending_reattach.insert(node.Id());
                                    }
                                    Some(change)
                                } else {
                                    None
                                };
                                resolved_to_commit = Some((resolved, visual_impact));
                            }
                            next_parent = Some(index);
                            drop(finalize_trace);
                        }
                    }
                }
            }
            let child_has_scroller_with_scroll_marker_group =
                has_scroller_ancestor_with_scroll_marker_group
                    || computed_style.get(&index).is_some_and(|owner| {
                        let style = unsafe { &*owner.Get() };
                        !style.ScrollMarkerGroupNone()
                            && (style.IsScrollContainer()
                                || document.DocumentElement() == Some(index))
                    });
            let mut push_child = |child: usize,
                                  parent: Option<usize>,
                                  ancestor_none: bool,
                                  inherited: bool,
                                  inherited_custom: bool,
                                  explicit: bool,
                                  subtree: bool,
                                  at_shadow_boundary: bool| {
                recalc_children_probed += 1;
                let should_visit = if ensure_target.is_some() {
                    visit.contains(&child)
                } else {
                    inherited || inherited_custom || explicit || subtree || visit.contains(&child)
                };
                if should_visit {
                    stack.push((
                        child,
                        parent,
                        ancestor_none,
                        inherited,
                        inherited_custom,
                        explicit,
                        subtree,
                        at_shadow_boundary,
                        parent.is_some() && child_has_scroller_with_scroll_marker_group,
                    ));
                }
            };
            if element && document.ShadowRoot(index).is_some() {
                // cpp: flat_tree_traversal.cc:104-123,161-191. Light-DOM
                // children of a shadow host are never direct flat children.
                // Assigned nodes are entered by their slot; unassigned roots
                // still receive style, but have no style parent.
                for &child in node.Children().iter().rev() {
                    if document.AssignedSlot(child).is_none() {
                        push_child(
                            child,
                            None,
                            false,
                            false,
                            false,
                            false,
                            child_subtree,
                            false,
                        );
                    }
                }
                let shadow_root = document.ShadowRoot(index).unwrap();
                for &child in document.Node(shadow_root).Children().iter().rev() {
                    push_child(
                        child,
                        next_parent,
                        none,
                        child_inherited,
                        child_custom,
                        child_explicit,
                        child_subtree,
                        true,
                    );
                }
            } else if element && document.IsSlotSupportingAssignment(index) {
                let assigned = AssignedNodesForSlot(document, index);
                if assigned.is_empty() {
                    for &child in node.Children().iter().rev() {
                        push_child(
                            child,
                            next_parent,
                            none,
                            child_inherited,
                            child_custom,
                            child_explicit,
                            child_subtree,
                            false,
                        );
                    }
                } else {
                    // Fallback content remains styled while inactive, but its
                    // root has no flat-tree parent and starts from initial.
                    for &child in node.Children().iter().rev() {
                        push_child(
                            child,
                            None,
                            false,
                            false,
                            false,
                            false,
                            child_subtree,
                            false,
                        );
                    }
                    for child in assigned.into_iter().rev() {
                        push_child(
                            child,
                            next_parent,
                            none,
                            child_inherited,
                            child_custom,
                            child_explicit,
                            child_subtree,
                            false,
                        );
                    }
                }
            } else {
                for &child in node.Children().iter().rev() {
                    push_child(
                        child,
                        next_parent,
                        none,
                        child_inherited,
                        child_custom,
                        child_explicit,
                        child_subtree,
                        false,
                    );
                }
            }
            if clear_current_style {
                document_owner.ClearResolvedStyle(index);
                if document_owner
                    .GeneratedPseudoElement(index, PseudoId::kPseudoIdOverscrollAreaParent)
                    .is_some()
                {
                    document_owner.SetOverscrollAreaParentStyle(index, None);
                }
            } else if let Some((resolved, visual_impact)) = resolved_to_commit {
                let _commit_trace =
                    browser_tracing::span("style_commit", "StyleEngine.CommitResolvedStyle");
                CommitResolvedStyle(
                    document_owner,
                    &mut self.viewport_dependent_elements,
                    index,
                    resolved,
                    visual_impact,
                );
                changed_style_nodes.insert(index);
            }
            if element {
                document_owner.DisplayLockDidStyleSelf(index);
                if ensure_target.is_none() && !clear_current_style {
                    // Element::RecalcOwnStyle, element.cc:5725-5752. Target
                    // membership can change while computed style stays equal.
                    document_owner.OverscrollDidStyleSelf(index);
                    if document_owner.GetOverscrollContainer(index).is_some() {
                        let parent = document_owner
                            .ResolvedStyleFor(index)
                            .expect("overscroll area style")
                            .computed_style_owner
                            .clone();
                        let pseudo = document_owner
                            .GeneratedPseudoElement(index, PseudoId::kPseudoIdOverscrollAreaParent)
                            .unwrap_or_else(|| {
                                document_owner.EnsureGeneratedPseudoElement(
                                    index,
                                    PseudoId::kPseudoIdOverscrollAreaParent,
                                    parent.clone(),
                                )
                            });
                        let style = self.ResolveOverscrollAreaParentStyle(
                            document_owner,
                            pseudo,
                            index,
                            parent,
                            media,
                            environment_variables,
                            &production_resolver_rule_sets,
                            &rule_collections,
                            &resolver_batch,
                            &computed_style,
                            &custom_properties,
                        )?;
                        document_owner.SetOverscrollAreaParentStyle(index, Some(style));
                    } else if document_owner
                        .GeneratedPseudoElement(index, PseudoId::kPseudoIdOverscrollAreaParent)
                        .is_some()
                    {
                        document_owner.SetOverscrollAreaParentStyle(index, None);
                    }
                }
            }
        }
        recalc_trace.set("visited_nodes", recalc_visited_nodes as f64);
        recalc_trace.set("children_probed", recalc_children_probed as f64);
        recalc_trace.set("resolved_nodes", stats.resolved_nodes as f64);
        let _recalc_finish_trace = browser_tracing::span("style", "StyleEngine.RecalcFinish");
        drop(sheets);
        if ensure_target.is_none() {
            let document = &*document_owner;
            self.svg_style_elements.retain(|index| {
                document.ResolvedStyleFor(*index).is_some()
                    && document.Node(*index).Namespace() == DOMNamespace::kSVG
            });
            for &index in &changed_style_nodes {
                if document.Node(index).Namespace() == DOMNamespace::kSVG {
                    self.svg_style_elements.insert(index);
                } else {
                    self.svg_style_elements.remove(&index);
                }
            }
            let svg_updates = ResolveSVGPaintServers(
                document,
                &self.svg_style_elements,
                &changed_style_nodes,
                &crate::resolver::production_container_runtime::ProductionContainerRuntime {
                    document,
                    media,
                    states: &self.container_states,
                    snapped_dependencies: Some(&self.snapped_query_dependencies),
                    stored_custom: &self.custom_properties,
                    current_styles: None,
                    current_custom: Some(&pending_custom_properties),
                    environment: environment_variables,
                    registered: Some(
                        self.registered_container_properties
                            .as_deref()
                            .unwrap_or(&self.property_registry),
                    ),
                },
                &mut stats,
                &mut impact,
            )?;
            let _publish_trace =
                browser_tracing::span("style_commit", "StyleEngine.PublishSVGResourceStyles");
            for (index, resources) in svg_updates {
                document_owner.SetResolvedStyleResources(index, resources);
            }
        }
        self.sheet_revision = Some(revision);
        self.active_sheets = active_sheets;
        self.active_sheet_scopes = active_sheet_scopes;
        if environment_changed {
            self.environment = Some((media.clone(), compatibility_mode));
        }
        self.sheet_dependencies = sheet_dependencies;
        self.matches.extend(pending_matches);
        self.cascade_values.extend(pending_values);
        self.custom_properties.extend(pending_custom_properties);
        self.invalidated_container_nodes.clear();
        self.interaction_changed_nodes.clear();
        self.interaction_changed_subtrees.clear();
        self.interaction_changed_pseudos.clear();
        self.interaction_invalidation_roots.clear();
        for (index, dependent) in pending_container_dependencies {
            if dependent {
                self.container_dependent_elements.insert(index);
            } else {
                self.container_dependent_elements.remove(&index);
            }
        }
        for index in cleared {
            if !retained_suppressed.contains(&index) {
                self.matches.remove(&index);
                self.cascade_values.remove(&index);
                self.custom_properties.remove(&index);
            }
            self.viewport_dependent_elements.remove(&index);
            self.container_dependent_elements.remove(&index);
        }
        document_owner
            .StyleStateMut()
            .layout_reattach_nodes
            .extend(pending_reattach);
        FinishUpdate(document_owner, stats, impact);
        update_trace.set(
            "translated_resolver_attempts",
            self.translated_rule_shadow_stats
                .translated_style_resolver_attempts as f64,
        );
        update_trace.set(
            "translated_resolver_applied",
            self.translated_rule_shadow_stats
                .translated_style_resolver_applied as f64,
        );
        update_trace.set(
            "translated_resolver_failures",
            self.translated_rule_shadow_stats
                .translated_style_resolver_failures as f64,
        );
        update_trace.set(
            "translated_candidates_considered",
            self.translated_rule_shadow_stats.candidates_considered as f64,
        );
        update_trace.set(
            "translated_selector_matches",
            self.translated_rule_shadow_stats.selector_matches as f64,
        );
        update_trace.set(
            "custom_pass_through_nodes",
            custom_pass_through_nodes as f64,
        );
        browser_tracing::instant(
            "style",
            "StyleEngine.ResolveReasons",
            &[
                ("dirty", resolve_dirty as f64),
                ("inherited", resolve_inherited as f64),
                ("inherited_custom", resolve_inherited_custom as f64),
                ("explicit", resolve_explicit as f64),
                ("subtree", resolve_subtree as f64),
                ("missing", resolve_missing as f64),
                ("ensured", resolve_ensured as f64),
            ],
        );
        browser_tracing::instant(
            "style",
            "StyleEngine.CustomPassBase",
            &[
                ("candidates", custom_pass_candidates as f64),
                ("dirty", custom_pass_rejected_dirty as f64),
                ("inherited", custom_pass_rejected_inherited as f64),
                ("explicit", custom_pass_rejected_explicit as f64),
                ("subtree", custom_pass_rejected_subtree as f64),
                ("ensure", custom_pass_rejected_ensure as f64),
                ("registry", custom_pass_rejected_registry as f64),
                ("parent", custom_pass_rejected_parent as f64),
            ],
        );
        browser_tracing::instant(
            "style",
            "StyleEngine.CustomPassDependencies",
            &[
                ("signature", custom_pass_rejected_signature as f64),
                ("old_custom", custom_pass_rejected_old_custom as f64),
                ("old_parent", custom_pass_rejected_old_parent as f64),
                ("dependencies", custom_pass_rejected_dependencies as f64),
                (
                    "referenced_change",
                    custom_pass_rejected_referenced_change as f64,
                ),
                ("variable_free", custom_pass_variable_free as f64),
                ("exact", custom_pass_exact_dependencies as f64),
                ("suppressed", custom_pass_suppressed as f64),
            ],
        );
        Ok(impact)
    }
}
