// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Resolve highlight styles against an originating element and its parent highlights.
use super::*;

use crate::resolver::style_resolver::{
    CSSDefaultStyleSheets, MatchedRuleIdentity, ScopedRuleCollectionCache,
};

pub(super) struct HighlightInputs<'a, 'd> {
    pub document: &'a StyleDocument,
    pub index: usize,
    pub media: &'a MediaValuesCachedData,
    pub environment_variables: Option<&'a dyn EnvironmentVariableResolver>,
    pub rule_sets: &'a ResolverRuleSets,
    pub rule_collections: &'a Rc<ScopedRuleCollectionCache>,
    pub resolver_batch: &'a Rc<CSSDefaultStyleSheets>,
    pub function_registry: Option<&'a crate::parsed_style_sheet::ScopedFunctionRuleMap>,
    pub selector_backend: &'a Rc<SelectorDocument<'d>>,
    pub root_style: Option<&'a ComputedStyle>,
    pub root_font: f32,
    pub computed_style: &'a NodeComputedStyleMap,
    pub custom_properties: &'a NodeCustomPropertiesMap,
    pub computed_custom: &'a CustomProperties,
    pub parent: Option<&'a ComputedStyle>,
}

impl DocumentStyleEngine {
    // cpp: Element::RecalcHighlightStyles (element.cc:6747-6828)
    // and StyleResolver::StyleForHighlightPseudoElement
    // (style_resolver.cc:10642-10652). Highlight pseudos are
    // computed style cached styles on the originating ComputedStyle;
    // they are not generated PseudoElement boxes. Each request
    // inherits highlight properties from the parent's matching
    // highlight style and initializes the remaining properties
    // from this element's ordinary originating style.
    pub(super) fn RecalcHighlightStyles(
        &mut self,
        inputs: HighlightInputs<'_, '_>,
        ordinary_style: &Persistent<ComputedStyle>,
        matched_signatures: &mut Vec<(MatchedRuleIdentity, u32, u32)>,
        variable_dependencies: &mut Option<RetainedVariableDependencies>,
    ) -> Result<Persistent<ComputedStyle>, DocumentStyleError> {
        let HighlightInputs {
            document,
            index,
            media,
            environment_variables,
            rule_sets,
            rule_collections,
            resolver_batch,
            function_registry,
            selector_backend,
            root_style,
            root_font,
            computed_style,
            custom_properties,
            computed_custom,
            parent,
        } = inputs;
        let originating_style = unsafe { &*ordinary_style.Get() };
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
                parent_highlights.map_or(std::ptr::null(), |data| data.Selection()),
            ));
        }
        if has_highlight(PseudoId::kPseudoIdSearchText) {
            requests.push((
                PseudoId::kPseudoIdSearchText,
                None,
                SearchTextRequest::kCurrent,
                parent_highlights.map_or(std::ptr::null(), |data| data.SearchTextCurrent()),
            ));
            requests.push((
                PseudoId::kPseudoIdSearchText,
                None,
                SearchTextRequest::kNotCurrent,
                parent_highlights.map_or(std::ptr::null(), |data| data.SearchTextNotCurrent()),
            ));
        }
        if has_highlight(PseudoId::kPseudoIdTargetText) {
            requests.push((
                PseudoId::kPseudoIdTargetText,
                None,
                SearchTextRequest::kNone,
                parent_highlights.map_or(std::ptr::null(), |data| data.TargetText()),
            ));
        }
        if has_highlight(PseudoId::kPseudoIdSpellingError) {
            requests.push((
                PseudoId::kPseudoIdSpellingError,
                None,
                SearchTextRequest::kNone,
                parent_highlights.map_or(std::ptr::null(), |data| data.SpellingError()),
            ));
        }
        if has_highlight(PseudoId::kPseudoIdGrammarError) {
            requests.push((
                PseudoId::kPseudoIdGrammarError,
                None,
                SearchTextRequest::kNone,
                parent_highlights.map_or(std::ptr::null(), |data| data.GrammarError()),
            ));
        }
        if has_highlight(PseudoId::kPseudoIdHighlight) {
            if let Some(names) = unsafe { originating_style.CustomHighlightNames().as_ref() } {
                for name in names.iter() {
                    requests.push((
                        PseudoId::kPseudoIdHighlight,
                        Some(name.clone()),
                        SearchTextRequest::kNone,
                        parent_highlights
                            .map_or(std::ptr::null(), |data| data.CustomHighlight(name)),
                    ));
                }
            }
        }

        if requests.is_empty() {
            return Ok(ordinary_style.clone());
        }
        let mut highlight_trace =
            browser_tracing::span("style_resolve", "StyleEngine.ResolveHighlightStyles");
        highlight_trace.set("requests", requests.len() as f64);
        let mut highlight_builder = ComputedStyleBuilder::from_style(originating_style);
        // Keep every produced style rooted until the
        // completed originating style owns the Member
        // edges in StyleHighlightData.
        let mut highlight_roots = Vec::with_capacity(requests.len());
        for (pseudo_id, argument, search_text, highlight_parent) in requests {
            let resolver_environment = CascadeEnvironment::new(environment_variables, media);
            let resolver_attribute_source = PersistentAttributeSource::new(document, index, true);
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
            let resolver_images =
                crate::resolver::element_style_resources::ElementStyleResources::new(
                    document, index,
                );
            let root_handle = root_style.map(|root| {
                Persistent::from_ptr(root as *const ComputedStyle as *mut ComputedStyle)
            });
            let highlight_parent = (!highlight_parent.is_null())
                .then(|| Persistent::from_ptr(highlight_parent.cast_mut()));
            let container_runtime = ContainerQueryEvaluator {
                engine: self.container_query.as_ref(),
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: Some(computed_style),
                current_custom: Some(custom_properties),
                environment: environment_variables,
                registered: Some(&self.property_registry),
            };
            let mut collaborators =
                crate::resolver::style_resolver::StyleResolverInputs::ordinary(root_font);
            collaborators.rule_collections = Some(rule_collections.clone());
            collaborators.resolver_batch = Some(resolver_batch.clone());
            collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
            collaborators.html_quirks_user_agent_rules = rule_sets.html_quirks_user_agent.clone();
            collaborators.forced_colors_user_agent_rules =
                rule_sets.forced_colors_user_agent.clone();
            collaborators.pseudo_element_user_agent_rules = rule_sets.marker_user_agent.clone();
            collaborators.fullscreen_user_agent_rules = rule_sets.fullscreen_user_agent.clone();
            collaborators.root_style = root_handle;
            collaborators.color_scheme_settings = self.color_scheme_settings;
            collaborators.system_colors = self.system_colors;
            collaborators.text_link_text_color = self.text_link_colors.text_link_text_color;
            collaborators.link_color = self.text_link_colors.link_color;
            collaborators.visited_link_color = self.text_link_colors.visited_link_color;
            collaborators.active_link_color = self.text_link_colors.active_link_color;
            collaborators.pseudo_id = pseudo_id;
            collaborators.pseudo_argument = argument.clone();
            collaborators.search_text = search_text;
            collaborators.originating_style = Some(ordinary_style.clone());
            collaborators.subject_node = Some(index);
            collaborators.container_runtime = Some(&container_runtime);
            // Highlight custom properties inherit from
            // the originating element, per the source
            // highlight cascade path; highlight color
            // properties inherit through `parent`.
            collaborators.parent_custom_properties = Some(computed_custom);
            collaborators.substitution_context = resolver_substitution;
            collaborators.image_resolver = Some(&resolver_images);
            collaborators.property_registry = Some(&self.property_registry);
            collaborators.function_registry = function_registry;
            collaborators.font_metrics = self.font_selector.Resolver();
            collaborators.selectors = Some(self.selectors.clone());
            collaborators.selector_backend = Some(selector_backend.clone());
            collaborators.interaction = self.selectors.borrow().interaction;
            match rule_sets.ResolveStyle(
                self.resolver.as_ref(),
                self.matching.as_ref(),
                &self.resolver_state,
                document,
                index,
                media,
                highlight_parent,
                collaborators,
            ) {
                Ok(output) => {
                    self.text_link_colors.Merge(&output.metrics);
                    self.translated_rule_shadow_stats.translated_collector_calls +=
                        output.metrics.collector_calls;
                    self.translated_rule_shadow_stats.candidates_considered +=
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
                    resolver_environment.ApplyState(&mut resolved_highlight);
                    resolver_attribute_state.ApplyState(&mut resolved_highlight);
                    self.ResolveFontFeatureValues(&mut resolved_highlight);
                    let resolved_highlight = Rc::new(Persistent::from_ptr(
                        resolved_highlight.TakeStyle() as *mut ComputedStyle,
                    ));
                    let pointer = resolved_highlight.Get();
                    let computed_style = unsafe { &*pointer };
                    if computed_style.HasVariableDeclaration()
                        || computed_style.HasVariableReference()
                    {
                        MergePseudoVariableDependencies(
                            variable_dependencies,
                            output.variable_dependencies_complete,
                            &output.referenced_custom_properties,
                        );
                    }
                    match (pseudo_id, search_text, argument.as_ref()) {
                        (PseudoId::kPseudoIdSelection, _, _) => highlight_builder
                            .AccessHighlightData()
                            .SetSelection(pointer),
                        (PseudoId::kPseudoIdSearchText, SearchTextRequest::kCurrent, _) => {
                            highlight_builder
                                .AccessHighlightData()
                                .SetSearchTextCurrent(pointer)
                        }
                        (PseudoId::kPseudoIdSearchText, SearchTextRequest::kNotCurrent, _) => {
                            highlight_builder
                                .AccessHighlightData()
                                .SetSearchTextNotCurrent(pointer)
                        }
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
                    if {
                        static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *ENV_SWITCH.get_or_init(|| {
                            std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some()
                        })
                    } {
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
        let style = Persistent::from_ptr(highlight_builder.TakeStyle() as *mut ComputedStyle);
        drop(highlight_roots);
        Ok(style)
    }
}
