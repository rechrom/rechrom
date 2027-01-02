// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The style recalc walk (Blink StyleEngine::RecalcStyle, Element::RecalcStyle,
//! StyleRecalcContext and container-query re-entry).
#![allow(non_snake_case)]
use super::controls::TextControlInnerElement;
use dom::style_document::StyleNodeState;
use super::*;
use ::recalc::{
    engine::StyleRecalcContext,
    traversal::{RecalcParent, RecalcWalk},
};

// cpp: StyleRecalcChange::RecalcContainerQueryDependentStyle and
// Element::RecalcStyle. Match flags, including false queries and cached
// pseudos, stay owned by the canonical style; this is only their subject set.
fn ContainerQueryDependent(style: &ComputedStyle) -> bool {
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

fn PatchInheritedCustomProperties(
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
    /// cpp: style_engine.cc:4073-4100 StyleEngine::RecalcStyle -> Element::RecalcStyle /
    /// RecalcOwnStyle / RecalcDescendantStyles (element.cc:5248-5509,
    /// 5619-6056; container_node.cc:1588-1621) over the marked paths, then the
    /// SVG resource publication and the reattach handoff to Layout.
    pub(super) fn RecalcElements(
        &mut self,
        document_owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        ensure_target: Option<usize>,
        active: &ActiveStyleUpdate,
        invalidation: &StyleInvalidation,
        invalidation_trace: browser_tracing::Span,
        update_trace: &mut browser_tracing::Span,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        let StyleInvalidation {
            root,
            ensure_path,
            incremental_style_candidates,
            animation_style_changes,
        } = invalidation;
        let &ActiveStyleUpdate {
            ref active_sheets,
            ref active_sheet_scopes,
            resource_changed,
            ref function_registry_owner,
            rule_sets_built,
            ..
        } = active;
        let ordinary_signature_complete = active.invalidation.ordinary_signature_complete;
        let function_registry = function_registry_owner.first().map(Rc::as_ref);
        let document = &*document_owner;
        let production_resolver_rule_sets = self
            .ActiveResolverRuleSets(document, media, active_sheets, active_sheet_scopes)
            .ok_or(DocumentStyleError::Unsupported(
                "production-resolver-rule-set-bundle",
            ))?;
        drop(invalidation_trace);
        let mut recalc_trace = browser_tracing::span("style", "StyleEngine.RecalcStyle");
        recalc_trace.set("visit_marks", root.marked as f64);
        let recalc_setup_trace = browser_tracing::span("style", "StyleEngine.RecalcSetup");
        let mut recalc_visited_nodes = 0usize;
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
        let mut changed_style_nodes = HashSet::with_capacity(root.len());
        let mut pending_reattach = HashSet::new();
        let mut cleared = Vec::new();
        let mut computed_style = NodeComputedStyleMap::default();
        // A resolver call can borrow the rest of the engine mutably. Hold
        // the selected scheduler for the pass, never a borrow of the DOM.
        let recalc = self.recalc.clone();
        let mut stats = StyleUpdateStats {
            rule_sets_built,
            ..Default::default()
        };
        let mut counters = RecalcStats::default();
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
        let document_element = document.DocumentElement();
        let ensuring = ensure_target.is_some();
        let mut entry = if ensuring || !recalc.NeedsAncestorTraversal() {
            root.Root().expect("nonempty invalidation")
        } else {
            document.Root()
        };
        // Element::EnsureComputedStyle already selected its missing chain.
        // Normal recalc also needs a usable inheritance boundary. A missing
        // or ensured parent must be resolved before its child.
        let mut style_parent = None;
        if entry != document.Root() {
            while let Some(i) = document.FlatTreeParentElement(entry) {
                let style = document.Query(i).style.and_then(|s| s.ComputedStyle());
                if ensuring || style.is_some_and(|s| !s.IsEnsuredInDisplayNone()) {
                    style_parent = Some(i);
                    break;
                }
                entry = i;
            }
            // Only these owners can be referenced outside this subtree.
            // Share their retained handles, never copy the styles or CSS maps.
            let mut seed = |i: usize| {
                if let Some(style) = document.Query(i).style {
                    computed_style.insert(i, style.computed_style_owner.clone());
                    if let Some(custom) = self.custom_properties.get(&i) {
                        custom_properties.insert(i, custom.clone());
                    }
                }
            };
            if let Some(i) = style_parent {
                seed(i);
            }
            if let Some(i) = document_element.filter(|&i| i != entry) {
                if style_parent != Some(i) {
                    seed(i);
                }
                if let Some(style) = document.Query(i).style.and_then(|s| s.ComputedStyle()) {
                    root_font = style.GetFontDescription().SpecifiedSize();
                }
            }
            if let Some(host) = document.OwnerShadowHost(entry).filter(|&i| Some(i) != style_parent) {
                seed(host);
            }
        }
        let mut walk = RecalcWalk::new(recalc.as_ref(), document, entry, style_parent, ensuring);
        drop(recalc_setup_trace);
        while let Some((index, parent_change)) = walk.Pop() {
            let RecalcParent {
                parent_index,
                ancestor_none,
                inherited,
                inherited_custom,
                explicit,
                subtree,
                has_scroller_ancestor_with_scroll_marker_group,
            } = parent_change;
            recalc_visited_nodes += 1;
            let mut resolved_to_commit = None;
            let mut clear_current_style = false;
            let document = &*document_owner;
            let view = document.Query(index);
            let node = view.node;
            let reason_dirty = node.NeedsStyleRecalc();
            let element = node.Type() == DOMNodeType::kElement;
            let mut next_parent = parent_index;
            let mut none = ancestor_none;
            let mut child_inherited = inherited;
            let mut child_custom = inherited_custom;
            let mut child_explicit = explicit;
            let mut child_subtree = subtree;
            let inner = if element {
                TextControlInnerElement::ForElement(document, index)
            } else {
                None
            };
            let parent_index = inner
                .as_ref()
                .map(TextControlInnerElement::ShadowHost)
                .filter(|host| computed_style.contains_key(host))
                .or(parent_index);
            if element {
                let old = view.style;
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
                    let old_computed_style = old.and_then(|style| style.ComputedStyle());
                    let old_custom = self.custom_properties.get(&index).cloned();
                    let old_parent_custom =
                        parent_index.and_then(|parent| self.custom_properties.get(&parent));
                    let custom_pass_through_base = if !inherited_custom {
                        false
                    } else {
                        counters.custom_pass_candidates += 1;
                        if reason_dirty {
                            counters.custom_pass_rejected_dirty += 1;
                            false
                        } else if inherited {
                            counters.custom_pass_rejected_inherited += 1;
                            false
                        } else if explicit {
                            counters.custom_pass_rejected_explicit += 1;
                            false
                        } else if subtree {
                            counters.custom_pass_rejected_subtree += 1;
                            false
                        } else if ensure_target.is_some() {
                            counters.custom_pass_rejected_ensure += 1;
                            false
                        } else if inherited_custom_properties.is_none() {
                            counters.custom_pass_rejected_parent += 1;
                            false
                        } else if !self
                            .matches
                            .get(&index)
                            .is_some_and(|signature| signature.style_complete)
                        {
                            counters.custom_pass_rejected_signature += 1;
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
                                counters.custom_pass_variable_free += 1;
                                return Some((parent.clone(), true));
                            }
                            let Some(old) = old_custom.as_ref() else {
                                counters.custom_pass_rejected_old_custom += 1;
                                return None;
                            };
                            let Some(old_parent) = old_parent_custom else {
                                counters.custom_pass_rejected_old_parent += 1;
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
                                    counters.custom_pass_rejected_registry += 1;
                                    return None;
                                }
                                if variable_free && old.CacheEquivalent(old_parent) {
                                    counters.custom_pass_variable_free += 1;
                                    return Some((parent.clone(), true));
                                }
                            }
                            let Some(dependencies) = self
                                .matches
                                .get(&index)
                                .and_then(|signature| signature.variable_dependencies.as_ref())
                            else {
                                counters.custom_pass_rejected_dependencies += 1;
                                return None;
                            };
                            if changed
                                .iter()
                                .any(|name| dependencies.referenced.contains(name))
                            {
                                counters.custom_pass_rejected_referenced_change += 1;
                                return None;
                            }
                            counters.custom_pass_exact_dependencies += 1;
                            if old_computed_style.is_none() {
                                counters.custom_pass_suppressed += 1;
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
                    let reason_inherited_custom = inherited_custom && !pass_through_custom;
                    let reason_missing = old.is_none() && !pass_through_custom;
                    let reason_ensured = old.is_some()
                        && old_computed_style.is_none_or(|style| style.IsEnsuredInDisplayNone());
                    let reason_explicit =
                        explicit && old.is_none_or(|s| s.has_explicit_inheritance != Some(false));
                    let must_resolve = if ensure_target.is_some() {
                        ensure_path.contains(&index)
                    } else {
                        recalc.ShouldRecalcStyleFor(&StyleRecalcContext {
                            document,
                            element: document.ElementHandle(index).expect("element in recalc"),
                            dirty: reason_dirty,
                            inherited,
                            inherited_custom: reason_inherited_custom,
                            explicit_inheritance: reason_explicit,
                            subtree,
                            missing_style: reason_missing,
                            ensured_style: reason_ensured,
                        })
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
                            counters.custom_pass_through_nodes += 1;
                            pending_custom_properties.insert(index, next_custom.clone());
                        }
                        custom_properties.insert(index, next_custom);
                        if let (Some(old), Some(old_computed_style)) = (old, old_computed_style) {
                            computed_style.insert(index, old.computed_style_owner.clone());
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
                        counters.resolve_dirty += reason_dirty as usize;
                        counters.resolve_inherited += inherited as usize;
                        counters.resolve_inherited_custom += reason_inherited_custom as usize;
                        counters.resolve_explicit += reason_explicit as usize;
                        counters.resolve_subtree += subtree as usize;
                        counters.resolve_missing += reason_missing as usize;
                        counters.resolve_ensured += reason_ensured as usize;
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
                            && old_computed_style.is_some_and(|style| !style.IsEnsuredInDisplayNone());
                        if !incremental_style {
                            self.selectors.borrow().ResetSubjectMatchFlags(index);
                        }
                        let parent_handle =
                            parent_index.and_then(|p| computed_style.get(&p)).cloned();
                        let parent = parent_handle.as_ref().map(|style| unsafe { &*style.Get() });
                        let root_handle = document_element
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
                        let container_runtime = ContainerQueryEvaluator {
                            engine: self.container_query.as_ref(),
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
                        let animation_samples = document.AnimationStyles(node.Id());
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
                            document.TransitionStyles(node.Id());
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
                        collaborators.selectors = Some(self.selectors.clone());
                        collaborators.selector_backend = Some(selector_backend.clone());
                        collaborators.interaction = self.selectors.borrow().interaction;
                        drop(prepare_trace);
                        let translated_output = match rule_sets.ResolveStyle(
                            self.resolver.as_ref(),
                            self.matching.as_ref(),
                            &self.resolver_state,
                            document,
                            index,
                            media,
                            parent_handle.clone(),
                            collaborators,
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
                        if let Some(inner) = inner {
                            inner.CustomStyleForLayoutObject(document, &mut builder);
                        }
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
                        let element_scope = document.TreeScopeRoot(
                            document.Traverse(index, StyleRelation::CorrespondingSVGElement).First().unwrap_or(index),
                        );
                        let element_sheets = active.sheet_index.ForScope(active_sheets, element_scope);
                        let mut pseudo_rules = Vec::new();
                        let mut pseudo_flags = PseudoIdFlags::default();
                        for (pseudo_index, kind) in
                            PseudoStyleKind::MATCH_TARGETS.into_iter().enumerate()
                        {
                            if !kind.CanMatch(node, &builder) {
                                continue;
                            }
                            let rules = self.CollectRules(
                                document,
                                index,
                                media,
                                element_sheets,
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
                        self.ResolveFontFeatureValues(&mut builder);
                        if ensure_target.is_some() {
                            builder.SetIsEnsuredInDisplayNone();
                        }
                        // HTMLInputElement::AdjustStyle -> RangeInputType::AdjustStyle,
                        // html_input_element.cc:2571-2573; range_input_type.cc:296-299.
                        if node.InputType()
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
                        let mut style = self.RecalcHighlightStyles(
                            HighlightInputs {
                                document,
                                index,
                                media,
                                environment_variables,
                                rule_sets: &production_resolver_rule_sets,
                                rule_collections: &rule_collections,
                                resolver_batch: &resolver_batch,
                                function_registry,
                                selector_backend: &selector_backend,
                                root_style,
                                root_font,
                                computed_style: &computed_style,
                                custom_properties: &custom_properties,
                                computed_custom: &computed_custom,
                                parent,
                            },
                            &ordinary_style,
                            &mut matched_signatures,
                            &mut variable_dependencies,
                        )?;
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
                                .Query(select).style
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
                                    {
                                        let option = document.Query(select);
                                        option.Has(StyleNodeState::Autofilled) || option.Has(StyleNodeState::AutofillPreview)
                                    },
                                    height, document.SelectSourceFeatures().select_remove_overflow_hidden,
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
                                    ::recalc::style_difference::ComputeDifference(old, final_style)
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
                                self.resolver_state.InvalidateMatchedPropertiesCacheForViewportUnits();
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
                                    PseudoStyleKind::FirstLine => debug_assert!(output.is_none()),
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
                                        |old| ::recalc::style_difference::ComputeDifference(old, final_style),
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
                            // css_interpolation_type.cc:74-104. Variable data
                            // lives beside ComputedStyle. A new custom value
                            // can invalidate keyframe endpoints even when all
                            // of the currently sampled properties are equal.
                            if element && ensure_target.is_none() && (custom_changed || !equal) {
                                if let Some(animations) = self.css_animations.first_mut() {
                                    animations.StyleChanged(index, old, &resolved, custom_changed);
                                }
                            }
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
                                || document_element == Some(index))
                    });
            walk.RecalcDescendantStyles(
                document,
                index,
                RecalcParent {
                    parent_index: next_parent,
                    ancestor_none: none,
                    inherited: child_inherited,
                    inherited_custom: child_custom,
                    explicit: child_explicit,
                    subtree: child_subtree,
                    has_scroller_ancestor_with_scroll_marker_group: next_parent.is_some()
                        && child_has_scroller_with_scroll_marker_group,
                },
            );
            if clear_current_style {
                if let Some(animations) = self.css_animations.first_mut().filter(|_| ensure_target.is_none())
                {
                    // CSSAnimations::CalculateAnimationUpdate with no style.
                    animations.StyleCleared(index, document_owner.Query(index).node.Id());
                }
                document_owner.SetComputedStyle(index, None, None);
                if document_owner
                    .Traverse(index, StyleRelation::GeneratedPseudo(PseudoId::kPseudoIdOverscrollAreaParent)).First()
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
                        document_owner.Query(index).style,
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
                    if document_owner.Traverse(index, StyleRelation::OverscrollContainer).First().is_some() {
                        let parent = document_owner
                            .Query(index).style
                            .expect("overscroll area style")
                            .computed_style_owner
                            .clone();
                        let pseudo = document_owner
                            .Traverse(index, StyleRelation::GeneratedPseudo(PseudoId::kPseudoIdOverscrollAreaParent)).First()
                            .or_else(|| {
                                document_owner.EnsureGeneratedPseudoElement(
                                    index,
                                    PseudoId::kPseudoIdOverscrollAreaParent,
                                    parent.clone(),
                                )
                            }).expect("overscroll container provides a parent pseudo");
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
                        .Traverse(index, StyleRelation::GeneratedPseudo(PseudoId::kPseudoIdOverscrollAreaParent)).First()
                        .is_some()
                    {
                        document_owner.SetOverscrollAreaParentStyle(index, None);
                    }
                }
            }
        }
        recalc_trace.set("visited_nodes", recalc_visited_nodes as f64);
        recalc_trace.set("children_probed", walk.children_probed as f64);
        recalc_trace.set("resolved_nodes", stats.resolved_nodes as f64);
        let _recalc_finish_trace = browser_tracing::span("style", "StyleEngine.RecalcFinish");
        if foundation::WEB_MODULES.svg.is_some() && ensure_target.is_none() {
            self.PublishSVGResourceStyles(
                document_owner,
                media,
                environment_variables,
                &changed_style_nodes,
                &pending_custom_properties,
                &mut stats,
                &mut impact,
            )?;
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
        // core/css/style_engine.cc:773-784,865-874. Publishing new definitions
        // does not itself change counter values. The next attachment walk
        // reads the current maps, including for retained pseudo-elements.
        let counter_styles = production_resolver_rule_sets.counter_styles.get_or_init(|| {
            rule_collections.CounterStylesForDocument(
                document_owner, &production_resolver_rule_sets.author,
            )
        });
        document_owner.PublishStyleDependencies(counter_styles.clone(), pending_reattach);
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
        counters.Record(update_trace);
        Ok(impact)
    }
}
