// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The style recalc walk (Blink StyleEngine::RecalcStyle, Element::RecalcStyle,
//! StyleRecalcContext and container-query re-entry).
#![allow(non_snake_case)]
use super::*;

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
                    .GetCachedPseudoElementStyleWithoutArgument(kind.StylingId())
                    .as_ref()
            }
            .is_some_and(|pseudo| change.RecalcContainerQueryDependentStyle(pseudo))
        })
}

fn SameContainerDependencies(old: &ComputedStyle, new: &ComputedStyle) -> bool {
    if !TRACK_CONTAINERS {
        return true;
    }
    if old.DependsOnSizeContainerQueries() != new.DependsOnSizeContainerQueries()
        || old.HighlightPseudoElementStylesDependOnContainerUnits()
            != new.HighlightPseudoElementStylesDependOnContainerUnits()
    {
        return false;
    }
    !CSS_REGISTRY.Contains(CSSModule::ContainerQueries)
        || (old.FirstLineDependsOnSizeContainerQueries() == new.FirstLineDependsOnSizeContainerQueries()
            && old.HighlightsDependOnSizeContainerQueries() == new.HighlightsDependOnSizeContainerQueries()
            && old.DependsOnStyleContainerQueries() == new.DependsOnStyleContainerQueries()
            && old.DependsOnScrollStateContainerQueries() == new.DependsOnScrollStateContainerQueries()
            && old.DependsOnAnchoredContainerQueries() == new.DependsOnAnchoredContainerQueries())
}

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

pub(super) fn PatchInheritedCustomProperties(
    old: &Rc<CustomProperties>,
    parent: &Rc<CustomProperties>,
    changed: &HashSet<std::string::String>,
) -> Rc<CustomProperties> {
    let mut patched = old.as_ref().clone();
    for name in changed {
        match parent.values.get(name).cloned() {
            Some(value) => patched.SetData(name.clone(), value),
            None => patched.RemoveData(name),
        }
    }
    Rc::new(patched)
}

impl DocumentStyleEngine {
    /// cpp: StyleEngine::UpdateViewportStyle (style_engine.cc:4726-4748)
    /// keeps StyleResolver::StyleForViewport for the LayoutView of every
    /// document type (Document::Initialize, document.cc:3298), and
    /// StyleResolver::PropagateStyleToViewport (style_resolver.cc:3451-3705)
    /// then folds the document element's and first body's propagated values
    /// into it before LayoutView::SetStyle. SetViewportStyle keeps an equal
    /// style's identity, so an unchanged result leaves Layout untouched.
    pub(super) fn UpdateViewportStyle(
        &self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
    ) {
        let base = crate::resolver::style_resolver::ViewportStyleForDocument(
            media,
            self.color_scheme_settings,
        );
        let propagated = crate::resolver::style_resolver::PropagateStyleToViewport(
            &*document_owner,
            media,
            unsafe { &*base.Get() },
        );
        document_owner.SetViewportStyle(propagated);
    }

    /// cpp: style_engine.cc:4195-4238 StyleEngine::UpdateStyleAndLayoutTree (from
    /// Document::UpdateStyleAndLayoutTree): UpdateActiveStyle, InvalidateStyle,
    /// then RecalcStyle, whose end hands the reattach roots to Layout
    /// (RebuildLayoutTree). The new active-sheet owners are committed once the
    /// recalc succeeded.
    pub(super) fn UpdateForStyleRequest(
        &mut self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
        ua: UserAgentStyleSheetInput<'_>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        ensure_target: Option<usize>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        let mut update_trace = browser_tracing::span("style", "StyleEngine.Update");
        let (active, invalidation_trace, global_invalidation) =
            self.UpdateActiveStyle(document_owner, media, ua, environment_variables)?;
        let document = &*document_owner;
        let active_sheets = &active.active_sheets;
        let active_sheet_scopes = &active.active_sheet_scopes;
        let sheets: Vec<_> = active_sheets
            .iter()
            .map(|(s, o)| (s.as_ref(), *o))
            .collect();
        // cpp: style_engine.cc:290-316. This is the retained equivalent of one
        // StyleSheetCollection/ScopedStyleResolver per active TreeScope. UA
        // sheets are document-wide; author sheets remain in their owner scope.
        let scoped_sheets =
            ScopedSheetLists(document, active_sheets.as_slice(), active_sheet_scopes.as_slice());
        drop(global_invalidation);
        // cpp: style_engine.cc:2448-2454,4195-4238. Use the same instance for
        // a normal pass, an EnsureComputedStyle request and a font retry.
        let mut context = StyleInvalidationContext {
            document,
            active: &active,
            ensure_target,
            active_sheets: &self.active_sheets,
            active_sheet_scopes: &self.active_sheet_scopes,
            translated_rule_sets: &self.translated_rule_sets,
            typed_sheets: &self.typed_sheets,
            selectors: &self.selectors,
            interaction: &mut self.interaction_invalidation,
            matches: &mut self.matches,
            viewport_dependent_elements: &mut self.viewport_dependent_elements,
            container_dependencies: &mut self.container_dependencies,
            dirty: HashSet::new(),
            incremental_style_candidates: HashSet::new(),
            animation_style_changes: HashSet::new(),
        };
        self.invalidation.InvalidateStyle(&mut context);
        let invalidation = context.Finish();
        if invalidation.visit.is_empty() {
            if let Some(dependencies) = self.container_dependencies.first_mut() {
                dependencies.invalidated.clear();
            }
            self.interaction_invalidation.clear();
            self.sheet_revision = Some(active.revision);
            self.active_sheets = active.active_sheets;
            self.active_sheet_scopes = active.active_sheet_scopes;
            if active.environment_changed {
                self.environment = Some((media.clone(), active.compatibility_mode));
            }
            self.sheet_dependencies = active.sheet_dependencies;
            self.UpdateViewportStyle(document_owner, media);
            FinishUpdate(
                document_owner,
                StyleUpdateStats {
                    rule_sets_built: active.rule_sets_built,
                    ..Default::default()
                },
                StyleUpdateImpact::default(),
            );
            if ensure_target.is_none() {
                // No element recalc, but the active @keyframes rules or the
                // animated elements' connection may have changed.
                self.UpdatePendingCSSAnimations(document_owner, media);
            }
            return Ok(StyleUpdateImpact::default());
        }
        let impact = self.RecalcStyle(
            document_owner,
            media,
            environment_variables,
            ensure_target,
            &active,
            &sheets,
            &scoped_sheets,
            invalidation,
            invalidation_trace,
            &mut update_trace,
        )?;
        drop(sheets);
        self.sheet_revision = Some(active.revision);
        self.active_sheets = active.active_sheets;
        self.active_sheet_scopes = active.active_sheet_scopes;
        if active.environment_changed {
            self.environment = Some((media.clone(), active.compatibility_mode));
        }
        self.sheet_dependencies = active.sheet_dependencies;
        if ensure_target.is_none() {
            // PostStyleUpdateScope: the marked elements' CSSAnimationUpdates
            // against the committed styles and active @keyframes rules.
            self.UpdatePendingCSSAnimations(document_owner, media);
        }
        Ok(impact)
    }

    /// cpp: style_engine.cc:4073-4100 StyleEngine::RecalcStyle -> Element::RecalcStyle /
    /// RecalcOwnStyle / RecalcDescendantStyles (element.cc:5248-5509,
    /// 5619-6056; container_node.cc:1588-1621) over the marked paths, then the
    /// SVG resource publication and the reattach handoff to Layout.
    pub(super) fn RecalcStyle(
        &mut self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        ensure_target: Option<usize>,
        active: &ActiveStyleUpdate,
        sheets: &[(&CSSStyleSheet, CascadeOrigin)],
        scoped_sheets: &HashMap<usize, Vec<(&CSSStyleSheet, CascadeOrigin)>>,
        invalidation: StyleInvalidation,
        invalidation_trace: browser_tracing::Span,
        update_trace: &mut browser_tracing::Span,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        let StyleInvalidation {
            dirty,
            visit,
            ensure_path,
            incremental_style_candidates,
            animation_style_changes,
        } = invalidation;
        let &ActiveStyleUpdate {
            ref active_sheets,
            ref active_sheet_scopes,
            resource_changed,
            ref function_registry_owner,
            ordinary_signature_complete,
            rule_sets_built,
            ..
        } = active;
        let function_registry = function_registry_owner.first().map(Rc::as_ref);
        let document = &*document_owner;
        let production_resolver_rule_sets = self
            .ActiveResolverRuleSets(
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
                    crate::resolver::style_resolver::ScopedRuleCollectionCache::default(),
                )
            })
            .clone();
        let resolver_batch = self
            .retained_resolver_batch
            .get_or_insert_with(|| {
                Rc::new(
                    crate::resolver::style_resolver::CSSDefaultStyleSheets::ForMediaControls(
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
                crate::resolver::style_resolver::InitialStyleForDocument(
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
        let mut computed_style = NodeComputedStyleMap::default();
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
        let mut pending_custom_properties = NodeCustomPropertiesMap::default();
        let mut retained_suppressed = HashSet::new();
        let mut pending_container_dependencies = Vec::new();
        let mut custom_properties = NodeCustomPropertiesMap::default();
        // Keyed by the (old, new) parent custom-property root identities; WTF-style
        // pointer hashing, not SipHash.
        let mut custom_property_change_cache =
            TrustedIdentityHashMap::<(usize, usize), Rc<HashSet<std::string::String>>>::default();
        // StyleResolverState::RootElementStyle (style_resolver_state.cc:
        // 198-206, 219-223): `rem` resolves against the document element's
        // font, never against another parentless style root (inactive slot
        // fallback content starts from the initial style here).
        let mut root_font = media.em_size;
        let document_element = document_owner.DocumentElement();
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
            // TextControlInnerEditorElement::CustomStyleForLayoutObject
            // (text_control_inner_elements.cc:133-140) builds the inner
            // editor's style with CreateComputedStyleBuilderInheritingFrom
            // its shadow host's ComputedStyle: inherited values (visibility,
            // color, font, custom properties) come from the <input>, never
            // from the -webkit-textfield-decoration-container holding it.
            // EditingViewPortElement::CustomStyleForLayoutObject
            // (text_control_inner_elements.cc:50-71) inherits from its
            // shadow host the same way.
            let parent_index = match element
                .then(|| {
                    document
                        .TextControlInnerEditorHost(index)
                        .or_else(|| document.TextControlEditingViewportHost(index))
                })
                .flatten()
            {
                Some(host) if computed_style.contains_key(&host) => Some(host),
                _ => parent_index,
            };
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
                            let variable_free = old_computed_style
                                .is_some_and(|style| !StyleHasVariableDependencies(style));
                            let has_registrations = !self.property_registry.IsEmpty();
                            if variable_free && !has_registrations {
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
                            let key = (old_parent.values.root_id(), parent.values.root_id());
                            let changed = custom_property_change_cache
                                .entry(key)
                                .or_insert_with(|| {
                                    Rc::new(ChangedCustomPropertyNames(old_parent, parent))
                                })
                                .clone();
                            // Blink separates inherited and non-inherited variables
                            // (computed_style.cc:465-474, element.cc:5511-5551).
                            // Our map also holds @property initials and typed values.
                            // Keep those local to the child when only unrelated,
                            // unregistered names changed. A registered change still
                            // needs the cascade, including explicit inherit.
                            if has_registrations {
                                if !old_parent.RegisteredValuesEquivalent(parent)
                                    || changed.iter().any(|name| {
                                        self.property_registry.Registration(name).is_some()
                                    })
                                {
                                    custom_pass_rejected_registry += 1;
                                    return None;
                                }
                                if variable_free && old.CacheEquivalent(old_parent) {
                                    custom_pass_variable_free += 1;
                                    return Some((parent.clone(), true));
                                }
                            }
                            let Some(dependencies) = self
                                .matches
                                .get(&index)
                                .and_then(|signature| signature.variable_dependencies.as_ref())
                            else {
                                custom_pass_rejected_dependencies += 1;
                                return None;
                            };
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
                            // Only local declarations can mask a change at this
                            // point. Propagate that exact set down the recalc walk
                            // instead of scanning the entire variable trie again
                            // for every patched child. Share the parent's root
                            // where possible (style_variables.h:178-216).
                            let inherited = if changed.is_disjoint(&dependencies.local) {
                                if old.CacheEquivalent(old_parent) {
                                    return Some((parent.clone(), true));
                                }
                                changed
                            } else {
                                Rc::new(changed.difference(&dependencies.local).cloned().collect())
                            };
                            if inherited.is_empty() {
                                return Some((old.clone(), false));
                            }
                            let next = PatchInheritedCustomProperties(old, parent, &inherited);
                            let key = (old.values.root_id(), next.values.root_id());
                            custom_property_change_cache.entry(key).or_insert(inherited);
                            Some((next, true))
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
                            if document_element == Some(index) {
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
                        // Dropped after every local of this resolution (matched
                        // rules, pseudo rule collections, resolver inputs); the
                        // span opened at the end of the branch covers that teardown.
                        let mut element_drop = DeferredSpan::default();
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
                        let resolver_environment = CascadeEnvironment::new(environment_variables, media);
                        let resolver_attribute_source =
                            PersistentAttributeSource::new(document, index, true);
                        let resolver_attribute_state = AttributeResolutionState::new();
                        let resolver_attributes = AttributeResolver::new(
                            &resolver_attribute_source,
                            &resolver_attribute_state,
                            false,
                        );
                        let resolver_substitution = SubstitutionContext {
                            environment: Some(&resolver_environment),
                            attributes: Some(&resolver_attributes),
                        };
                        let resolver_images = crate::resolver::element_style_resources::ElementStyleResources::new(document, index);
                        let container_runtime = crate::container_query_evaluator::ContainerQueryEvaluator {
                                document,
                                media,
                                states: &self.container_states,
                snapped_dependencies: None,
                                stored_custom: &self.custom_properties,
                                current_styles: Some(&computed_style),
                                current_custom: Some(&custom_properties),
                                environment: environment_variables,
                                registered: Some(&self.property_registry),
                            };
                        let mut collaborators = crate::resolver::style_resolver::StyleResolverInputs::ordinary(root_font);
                        let selector_backend = self
                            .selectors
                            .borrow_mut()
                            .BindDocument(document);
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
                        collaborators.system_colors = self.system_colors;
                        collaborators.text_link_text_color =
                            self.text_link_colors.text_link_text_color;
                        collaborators.link_color = self.text_link_colors.link_color;
                        collaborators.visited_link_color =
                            self.text_link_colors.visited_link_color;
                        collaborators.active_link_color =
                            self.text_link_colors.active_link_color;
                        collaborators.is_document_element = parent.is_none();
                        collaborators.subject_node = Some(index);
                        collaborators.is_ensuring_style = ensure_target.is_some();
                        if incremental_style {
                            let variable_dependencies =
                                self.matches[&index].variable_dependencies.as_deref();
                            collaborators.incremental_style = Some(
                                    crate::resolver::style_resolver::IncrementalStyle {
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
                        collaborators.function_registry = function_registry;
                        collaborators.font_metrics = self.font_selector.Resolver();
                        let animation_samples = document.AnimationStyles(document.Node(index).Id());
                        let animation_interpolations = if animation_samples.is_empty() {
                            Ok(None)
                        } else {
                            crate::resolver::document_cascade::ParseAnimationInterpolations(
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
                            crate::resolver::document_cascade::ParseTransitionInterpolations(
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
                        let translated_output = match crate::resolver::style_resolver::StyleResolver::ResolveStyleBuilderForElement(
                                crate::resolver::style_resolver::BaseStyleInputs {
                                    matching: crate::resolver::style_resolver::RuleMatchingInputs {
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
                                    self.text_link_colors.Merge(metrics);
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
                        // SVGMarkerElement's lengths and a <filter> element's
                        // or filter primitive's x/y/width/height read custom
                        // properties, attr() and env() of this element.
                        let marker_inputs = (foundation::WEB_MODULES.svg.is_some()
                            && node.IsElement("marker", DOMNamespace::kSVG))
                            .then(|| node.SVGMarkerLengthInputs());
                        let region_inputs = if foundation::WEB_MODULES.svg.is_some() && marker_inputs.is_none() {
                            node.SVGRegionLengthInputs()
                        } else {
                            None
                        };
                        let length_inputs: Option<Vec<&style_parser::svg_length_parser::SVGLengthInput>> =
                            match (&marker_inputs, &region_inputs) {
                                (Some(inputs), _) => Some(inputs.Values().to_vec()),
                                (None, Some(inputs)) => Some(inputs.Values()),
                                (None, None) => None,
                            };
                        if let Some(inputs) = length_inputs {
                            use style_parser::svg_length_parser::{
                                InputsHaveAttributeReference, InputsHaveUnparsed,
                                VisitInputReferences,
                            };
                            if InputsHaveUnparsed(inputs.iter().copied()) {
                                builder.SetHasVariableReference();
                            }
                            if InputsHaveAttributeReference(inputs.iter().copied()) {
                                builder.SetHasAttrFunction();
                            }
                            VisitInputReferences(
                                inputs.iter().copied(),
                                |name| {
                                    if let Some(dependencies) = &mut variable_dependencies {
                                        if !dependencies.referenced.contains(&name) {
                                            Rc::make_mut(&mut dependencies.referenced)
                                                .insert(name);
                                        }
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
                        let base_signature_len = matched_signatures.len();
                        ApplyTextControlInnerEditorCustomStyle(document, index, &mut builder);
                        ApplyEditingViewPortCustomStyle(document, index, &mut builder);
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
                                // Element::CanGeneratePseudoElement(
                                // kPseudoIdScrollMarkerGroupBefore / After)
                                // (element.cc:11505-11530,
                                // computed_style.cc CanGeneratePseudoElement):
                                // the group follows the scroll-marker-group
                                // property, not matched ::scroll-marker-group
                                // rules.
                                PseudoStyleKind::ScrollMarkerGroupBefore
                                | PseudoStyleKind::ScrollMarkerGroupAfter => {
                                    unsafe { builder.GetScrollMarkerGroup().as_ref() }
                                        .is_some_and(|group| {
                                            if kind == PseudoStyleKind::ScrollMarkerGroupBefore {
                                                group.PositionBefore()
                                            } else {
                                                group.PositionAfter()
                                            }
                                        })
                                }
                                _ => builder.HasPseudoElementStyle(kind.StylingId()),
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
                                pseudo_flags.MaybeSet(kind.StylingId());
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
                        // cpp: StyleAdjuster::AdjustComputedStyle -> Element::AdjustStyle
                        // (style_adjuster.cc:1455-1457) -> HTMLButtonElement::AdjustStyle
                        // (html_button_element.cc:75-79): a button keeps its content
                        // baseline whatever its overflow, and synthesizes one from the
                        // content box.
                        if node.IsElement("button", DOMNamespace::kHTML) {
                            builder.SetShouldIgnoreOverflowPropertyForInlineBlockBaseline();
                            builder.SetInlineBlockBaselineEdge(
                                style_values::EInlineBlockBaselineEdge::kContentBox,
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
                                    let mut highlight_trace = browser_tracing::span(
                                        "style_resolve",
                                        "StyleEngine.ResolveHighlightStyles",
                                    );
                                    highlight_trace.set("requests", requests.len() as f64);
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
                                            CascadeEnvironment::new(environment_variables, media);
                                        let resolver_attribute_source =
                                            PersistentAttributeSource::new(document, index, true);
                                        let resolver_attribute_state = AttributeResolutionState::new();
                                        let resolver_attributes = AttributeResolver::new(
                                            &resolver_attribute_source,
                                            &resolver_attribute_state,
                                            false,
                                        );
                                        let resolver_substitution = SubstitutionContext {
                                            environment: Some(&resolver_environment),
                                            attributes: Some(&resolver_attributes),
                                        };
                                        let resolver_images = crate::resolver::element_style_resources::ElementStyleResources::new(document, index);
                                        let root_handle = root_style.map(|root| {
                                            Persistent::from_ptr(
                                                root as *const ComputedStyle as *mut ComputedStyle,
                                            )
                                        });
                                        let highlight_parent =
                                            (!highlight_parent.is_null()).then(|| {
                                                Persistent::from_ptr(highlight_parent.cast_mut())
                                            });
                                        let container_runtime = crate::container_query_evaluator::ContainerQueryEvaluator {
                                        document,
                                        media,
                                        states: &self.container_states,
                snapped_dependencies: None,
                                        stored_custom: &self.custom_properties,
                                        current_styles: Some(&computed_style),
                                        current_custom: Some(&custom_properties),
                                        environment: environment_variables,
                                        registered: Some(&self.property_registry),
                                    };
                                        let mut collaborators = crate::resolver::style_resolver::StyleResolverInputs::ordinary(root_font);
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
                                        collaborators.system_colors = self.system_colors;
                                        collaborators.text_link_text_color =
                                            self.text_link_colors.text_link_text_color;
                                        collaborators.link_color =
                                            self.text_link_colors.link_color;
                                        collaborators.visited_link_color =
                                            self.text_link_colors.visited_link_color;
                                        collaborators.active_link_color =
                                            self.text_link_colors.active_link_color;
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
                                        collaborators.function_registry = function_registry;
                                        collaborators.font_metrics = self.font_selector.Resolver();
                                        collaborators.matched_properties_cache =
                                            Some(self.matched_properties_cache.clone());
                                        collaborators.selectors = Some(self.selectors.clone());
                                        collaborators.selector_backend =
                                            Some(selector_backend.clone());
                                        collaborators.interaction =
                                            self.selectors.borrow().interaction;
                                        match crate::resolver::style_resolver::StyleResolver::ResolveStyleBuilderForElement(
                                        crate::resolver::style_resolver::BaseStyleInputs {
                                            matching: crate::resolver::style_resolver::RuleMatchingInputs {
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
                                            self.text_link_colors.Merge(&output.metrics);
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
                        if let Some(metrics) = self.font_selector.TextMeasurement() {
                            match document.DateTimeEditCustomStyle(
                                index,
                                unsafe { &*style.Get() },
                                &metrics,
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
                                    .font_selector
                                    .Resolver()
                                    .and_then(|resolver| {
                                        resolver.Metrics(parent.GetFontDescription())
                                    })
                                    .map(|m| m.Height() as f32);
                                let custom = layout_style::style::menu_list_inner_style::MenuListInnerCustomStyle(
                                    parent, unsafe { option_style.Get().as_ref() },
                                    document.AutofillState(select) != dom::persistent_document::DOMAutofillState::kNotFilled,
                                    height, document.SelectRemoveOverflowHiddenEnabled(),
                                    &layout_style::style::menu_list_inner_style::MenuListPopupTheme::default(), self.menu_list_native_theme_metrics.expect("native select styling requires actual Theme popup metrics"),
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
                        if document_element == Some(index) {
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
                            drop(generated_pseudo_trace);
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
                            // A resource completion dropped the committed snapshot
                            // (StyleChange::Resource), but Blink's element still holds
                            // that ComputedStyle while it recalcs: the propagation
                            // difference is taken against it, so a background or mask
                            // image load does not force the descendants
                            // (element.cc:5562-5583 ComputeStyleDifference).
                            let difference_old = old.or_else(|| {
                                document.ResourceInvalidatedStyleFor(index)
                            });
                            let difference_old_computed_style = difference_old
                                .and_then(|s| unsafe { s.computed_style_owner.Get().as_ref() });
                            // cpp: computed style.cc:407-500; element.cc:5562-5583.
                            // Propagation is decided by the translated computed style style
                            // difference, not by a hand-maintained projection subset.
                            let difference = difference_old_computed_style
                                .map_or(ComputedStyleDifference::kDescendantAffecting, |old| {
                                    style_recalc::style_difference::ComputeDifference(old, final_style)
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
                            let highlight_changed = difference_old_computed_style.is_none_or(|old| {
                                old.HighlightData() != final_style.HighlightData()
                            });
                            let suppression_changed = difference_old
                                .is_none_or(|s| s.generates_box != resolved.generates_box)
                                || difference_old_computed_style.is_some_and(|old| {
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
                                self.matched_properties_cache.borrow_mut().ClearViewportDependent();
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
                            // Element::RecalcOwnStyle's child_recalc_context
                            // (StyleRecalcContext::ForChildren, style_recalc_
                            // context.cc:105-108) covers this element too:
                            // its own ::scroll-marker is generated only below
                            // (or on) a scroll container, or the document
                            // element, with a scroll-marker-group
                            // (element.cc:10918-10923,10976-10980).
                            let mut pseudo_elements_trace = browser_tracing::span(
                                "style_resolve",
                                "StyleEngine.ResolvePseudoElementStyles",
                            );
                            pseudo_elements_trace.set("node_id", node.Id() as f64);
                            pseudo_elements_trace.set("kinds", pseudo_rules.len() as f64);
                            pseudo_elements_trace
                                .set("custom_properties", computed_custom.values.len() as f64);
                            let scroll_marker_context = has_scroller_ancestor_with_scroll_marker_group
                                || unsafe { resolved.computed_style_owner.Get().as_ref() }
                                    .is_some_and(|style| {
                                        !style.ScrollMarkerGroupNone()
                                            && (style.IsScrollContainer()
                                                || document_element == Some(index))
                                    });
                            for (kind, rules) in pseudo_rules
                                .iter()
                                .filter(|(kind, _)| !kind.IsNestedMarker())
                                .filter(|(kind, _)| {
                                    *kind != PseudoStyleKind::ScrollMarker || scroll_marker_context
                                })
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
                                    function_registry,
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
                                    // Element::UpdateBackdropPseudoElement
                                    // (element.cc:10641-10678).
                                    PseudoStyleKind::Backdrop => {
                                        resolved.backdrop = output.map(|output| output.pseudo)
                                    }
                                    // Element::UpdatePseudoElement for the
                                    // ::scroll-marker-group owners and
                                    // ::scroll-marker (element.cc:5394-5436).
                                    PseudoStyleKind::ScrollMarkerGroupBefore => {
                                        resolved.scroll_marker_group_before =
                                            output.map(|output| output.pseudo)
                                    }
                                    PseudoStyleKind::ScrollMarkerGroupAfter => {
                                        resolved.scroll_marker_group_after =
                                            output.map(|output| output.pseudo)
                                    }
                                    PseudoStyleKind::ScrollMarker => {
                                        resolved.scroll_marker = output.map(|output| output.pseudo)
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
                                    function_registry,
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
                            drop(pseudo_elements_trace);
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
                                        |old| style_recalc::style_difference::ComputeDifference(old, final_style),
                                    )
                                }
                            };
                            let equality_trace = browser_tracing::span(
                                "style_diff",
                                "StyleEngine.FinalizeEquality",
                            );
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
                                && SameContainerDependencies(old, final_style)
                        })
                        // ::placeholder uses an internal PseudoId and is not
                        // covered by ComputedStyle's public-pseudo flag loop.
                        // Its form-control lifecycle still owns a distinct cache.
                        && old_computed_style.is_some_and(|old| PseudoStyleKind::DIRECT.into_iter().all(|kind| {
                            old.GetCachedPseudoElementStyleWithoutArgument(kind.StylingId())
                                == final_style.GetCachedPseudoElementStyleWithoutArgument(kind.StylingId())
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
                            drop(equality_trace);
                            finalize_trace.set("equal", equal as u8 as f64);
                            finalize_trace.set("had_old", old.is_some() as u8 as f64);
                            finalize_trace
                                .set("difference", final_difference as u8 as f64);
                            child_explicit = !equal;
                            let mut custom_trace = browser_tracing::span(
                                "style_resolve",
                                "StyleEngine.FinalizeCustomProperties",
                            );
                            custom_trace.set("custom_changed", custom_changed as u8 as f64);
                            custom_trace.set("values", computed_custom.values.len() as f64);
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
                            drop(custom_trace);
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
                            if TRACK_CONTAINERS {
                                pending_container_dependencies.push((
                                    index,
                                    ContainerQueryDependent(unsafe {
                                        &*resolved.computed_style_owner.Get()
                                    }),
                                ));
                            }
                            computed_style.insert(index, resolved.computed_style_owner.clone());
                            // `equal` already proved full projection equality. Avoid
                            // traversing the same large boundary payload a second time.
                            if !equal && old != Some(&resolved) {
                                stats.changed_nodes += 1;
                                let visual_impact = if ensure_target.is_none() {
                                    // A resource completion dropped the committed
                                    // snapshot (StyleChange::Resource); Blink's
                                    // element still holds that ComputedStyle, so
                                    // the difference is taken against it and the
                                    // LayoutObject is not reattached.
                                    let old_for_impact = old.or_else(|| {
                                        document.ResourceInvalidatedStyleFor(index)
                                    });
                                    let (change, reattach) =
                                        StyleImpact(document, index, old_for_impact, &resolved);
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
                        element_drop.Begin("style", "StyleEngine.RecalcElementDrop");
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
                if let Some(animations) = self.css_animations.first_mut().filter(|_| ensure_target.is_none())
                {
                    // CSSAnimations::CalculateAnimationUpdate with no style.
                    animations.StyleCleared(index, document_owner.Node(index).Id());
                }
                document_owner.ClearResolvedStyle(index);
                if document_owner
                    .GeneratedPseudoElement(index, PseudoId::kPseudoIdOverscrollAreaParent)
                    .is_some()
                {
                    document_owner.SetOverscrollAreaParentStyle(index, None);
                }
            } else if let Some((resolved, visual_impact)) = resolved_to_commit {
                // `style_commit` / `style_diff` trace categories outlive their former crates.
                let _commit_trace =
                    browser_tracing::span("style_commit", "StyleEngine.CommitResolvedStyle");
                if let Some(animations) = self
                    .css_animations
                    .first_mut()
                    .filter(|_| element && ensure_target.is_none())
                {
                    // StyleResolver::ApplyAnimatedStyle ->
                    // CSSAnimations::CalculateAnimationUpdate: an element
                    // whose animation list changed gets a pending update.
                    animations.StyleChanged(
                        index,
                        document_owner.ResolvedStyleFor(index),
                        &resolved,
                    );
                    // CSSAnimations::CalculateTransitionUpdate: the old
                    // style is the before-change style. An element restyled
                    // only for its own animation sample is an animation style
                    // recalc (css_animations.cc:2984-2986); a recalc its
                    // parent's change propagated into is not
                    // (element.cc:5624-5635).
                    let animation_style_recalc = animation_style_changes.contains(&index)
                        && !inherited
                        && !explicit
                        && !subtree;
                    animations.TransitionStyleChanged(
                        document_owner,
                        index,
                        document_owner.ResolvedStyleFor(index),
                        &resolved,
                        animation_style_recalc,
                    );
                }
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
        if foundation::WEB_MODULES.svg.is_some() && ensure_target.is_none() {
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
            let svg_updates = ResolveSVGMarkerLengths(
                document,
                &self.svg_style_elements,
                &changed_style_nodes,
                &crate::container_query_evaluator::ContainerQueryEvaluator {
                    document,
                    media,
                    states: &self.container_states,
                    snapped_dependencies: None,
                    stored_custom: &self.custom_properties,
                    current_styles: None,
                    current_custom: Some(&pending_custom_properties),
                    environment: environment_variables,
                    registered: Some(&self.property_registry),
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
        self.matches.extend(pending_matches);
        self.custom_properties.extend(pending_custom_properties);
        self.interaction_invalidation.clear();
        if let Some(dependencies) = self.container_dependencies.first_mut() {
            dependencies.invalidated.clear();
            for (index, dependent) in pending_container_dependencies {
                if dependent {
                    dependencies.elements.insert(index);
                } else {
                    dependencies.elements.remove(&index);
                }
            }
        }
        for index in cleared {
            if !retained_suppressed.contains(&index) {
                self.matches.remove(&index);
                self.custom_properties.remove(&index);
            }
            self.viewport_dependent_elements.remove(&index);
            if let Some(dependencies) = self.container_dependencies.first_mut() {
                dependencies.elements.remove(&index);
            }
        }
        document_owner
            .StyleStateMut()
            .layout_reattach_nodes
            .extend(pending_reattach);
        // style_engine.cc:4205 UpdateViewportStyle and 4237
        // PropagateStyleToViewport, after the recalc committed the document
        // element's and body's styles.
        self.UpdateViewportStyle(document_owner, media);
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
