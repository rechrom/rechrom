// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Resolve generated pseudo-elements and their nested markers.
use dom::style_document::StyleRelation;
use super::*;

pub(super) struct ResolvedPseudoOutput {
    pub(super) pseudo: PseudoElement,
    pub(super) custom_properties: Rc<CustomProperties>,
}

// A style request names a pseudo on the originating element, never a DOM query
// for a synthetic element. Other pseudo families require their own lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PseudoStyleKind {
    Before,
    After,
    FirstLetter,
    Placeholder,
    Marker,
    BeforeMarker,
    AfterMarker,
    /// Element::UpdateBackdropPseudoElement (element.cc:10641-10678): the
    /// ::backdrop of an element in the top layer.
    Backdrop,
    /// Element::UpdatePseudoElement(kPseudoIdScrollMarkerGroupBefore /
    /// After) (element.cc:5394-5395,5435-5436): the ::scroll-marker-group of a
    /// scroll container (or the document element) whose scroll-marker-group
    /// is before / after.
    ScrollMarkerGroupBefore,
    ScrollMarkerGroupAfter,
    /// Element::UpdatePseudoElement(kPseudoIdScrollMarker) (element.cc:
    /// 5406-5407): generated only below a scroller with a scroll-marker-group
    /// (StyleRecalcContext::has_scroller_ancestor_with_scroll_marker_group_
    /// property).
    ScrollMarker,
    // LayoutObject::FirstLineStyleWithoutFallback (layout_object.cc:4475-4508)
    // consumes a cached style without creating a PseudoElement.
    FirstLine,
}

impl PseudoStyleKind {
    pub(super) const DIRECT: [Self; 10] = [
        Self::Before,
        Self::After,
        Self::FirstLetter,
        Self::Placeholder,
        Self::Marker,
        Self::Backdrop,
        Self::ScrollMarkerGroupBefore,
        Self::ScrollMarkerGroupAfter,
        Self::ScrollMarker,
        Self::FirstLine,
    ];
    pub(super) const MATCH_TARGETS: [Self; 12] = [
        Self::Before,
        Self::After,
        Self::FirstLetter,
        Self::Placeholder,
        Self::Marker,
        Self::BeforeMarker,
        Self::AfterMarker,
        Self::Backdrop,
        Self::ScrollMarkerGroupBefore,
        Self::ScrollMarkerGroupAfter,
        Self::ScrollMarker,
        Self::FirstLine,
    ];
    /// The PseudoElement's own PseudoId (PseudoElement::GetPseudoId): the
    /// DOM owner's identity and CanGeneratePseudoElement's argument.
    pub(super) fn Id(self) -> PseudoId {
        match self {
            Self::Before => PseudoId::kPseudoIdBefore,
            Self::After => PseudoId::kPseudoIdAfter,
            Self::FirstLine => PseudoId::kPseudoIdFirstLine,
            Self::FirstLetter => PseudoId::kPseudoIdFirstLetter,
            Self::Placeholder => PseudoId::kPseudoIdPlaceholder,
            Self::Marker => PseudoId::kPseudoIdMarker,
            Self::BeforeMarker | Self::AfterMarker => PseudoId::kPseudoIdMarker,
            Self::Backdrop => PseudoId::kPseudoIdBackdrop,
            Self::ScrollMarkerGroupBefore => PseudoId::kPseudoIdScrollMarkerGroupBefore,
            Self::ScrollMarkerGroupAfter => PseudoId::kPseudoIdScrollMarkerGroupAfter,
            Self::ScrollMarker => PseudoId::kPseudoIdScrollMarker,
        }
    }

    /// PseudoElement::GetPseudoIdForStyling (pseudo_element.cc:76-87,
    /// 327-329, ResolvePseudoIdAlias): both ::scroll-marker-group owners are
    /// styled, matched and cached as kPseudoIdScrollMarkerGroup.
    pub(super) fn StylingId(self) -> PseudoId {
        match self {
            Self::ScrollMarkerGroupBefore | Self::ScrollMarkerGroupAfter => {
                PseudoId::kPseudoIdScrollMarkerGroup
            }
            kind => kind.Id(),
        }
    }

    pub(super) fn IsScrollMarkerGroup(self) -> bool {
        matches!(self, Self::ScrollMarkerGroupBefore | Self::ScrollMarkerGroupAfter)
    }

    pub(super) fn IsNestedMarker(self) -> bool {
        matches!(self, Self::BeforeMarker | Self::AfterMarker)
    }

    pub(super) fn CanMatch(self, node: dom::style_document::StyleNode<'_>, builder: &ComputedStyleBuilder) -> bool {
        match self {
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
                let origin = if self == PseudoStyleKind::BeforeMarker {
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
                        if self == PseudoStyleKind::ScrollMarkerGroupBefore {
                            group.PositionBefore()
                        } else {
                            group.PositionAfter()
                        }
                    })
            }
            _ => builder.HasPseudoElementStyle(self.StylingId()),
        }
    }
}

impl DocumentStyleEngine {
    // Element::UpdatePseudoElement(kOverscrollAreaParent), source element.cc:
    // 5438-5441/11468-11472; pseudo_element.cc:374-396. This internal pseudo
    // has its own DOM element and UA sheet, independent of parent pseudo bits.
    pub(super) fn ResolveOverscrollAreaParentStyle(
        &mut self,
        document: &StyleDocument,
        pseudo: usize,
        area: usize,
        parent: Persistent<ComputedStyle>,
        media: &MediaValuesCachedData,
        environment: Option<&dyn EnvironmentVariableResolver>,
        rule_sets: &ResolverRuleSets,
        rule_collections: &Rc<
            crate::resolver::style_resolver::ScopedRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>,
        current_styles: &NodeComputedStyleMap,
        current_custom: &NodeCustomPropertiesMap,
    ) -> Result<Persistent<ComputedStyle>, DocumentStyleError> {
        let sheet =
            rule_sets
                .overscroll_user_agent
                .clone()
                .ok_or(DocumentStyleError::Unsupported(
                    "overscroll UA resource owner",
                ))?;
        let root = document
            .DocumentElement()
            .and_then(|root| current_styles.get(&root))
            .or_else(|| {
                document
                    .DocumentElement()
                    .and_then(|root| document.Query(root).style)
                    .map(|style| &style.computed_style_owner)
            })
            .cloned();
        let font_root = root
            .as_ref()
            .map_or(unsafe { &*parent.Get() }.SpecifiedFontSize(), |root| {
                unsafe { &*root.Get() }.SpecifiedFontSize()
            });
        let attribute_source = PersistentAttributeSource::new(
            document,
            area,
            document.Query(area).node.Namespace() == DOMNamespace::kHTML,
        );
        let attribute_state = AttributeResolutionState::new();
        let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
        let environment_state = CascadeEnvironment::new(environment, media);
        let mut collaborators =
            crate::resolver::style_resolver::StyleResolverInputs::ordinary(
                font_root,
            );
        collaborators.pseudo_id = PseudoId::kPseudoIdOverscrollAreaParent;
        collaborators.originating_style = Some(parent.clone());
        collaborators.subject_node = Some(pseudo);
        collaborators.parent_custom_properties = current_custom
            .get(&area)
            .or_else(|| self.custom_properties.get(&area))
            .map(Rc::as_ref);
        collaborators.substitution_context = SubstitutionContext {
            environment: Some(&environment_state),
            attributes: Some(&attributes),
        };
        collaborators.pseudo_element_user_agent_rules = Some(sheet);
        collaborators.root_style = root;
        collaborators.rule_collections = Some(rule_collections.clone());
        collaborators.resolver_batch = Some(resolver_batch.clone());
        collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
        collaborators.property_registry = Some(&self.property_registry);
        collaborators.font_metrics = self.font_selector.Resolver();
        collaborators.selectors = Some(self.selectors.clone());
        collaborators.selector_backend = Some(
            self.selectors
                .borrow_mut()
                .BindDocument(document),
        );
        collaborators.interaction = self.selectors.borrow().interaction;
        collaborators.color_scheme_settings = self.color_scheme_settings;
        collaborators.system_colors = self.system_colors;
        let output = rule_sets.ResolveStyle(
            self.resolver.as_ref(),
            self.matching.as_ref(),
            &self.resolver_state,
            document,
            pseudo,
            media,
            Some(parent),
            collaborators,
        )
        .map_err(|_| DocumentStyleError::Unsupported("overscroll pseudo style resolver"))?;
        self.text_link_colors.Merge(&output.metrics);
        let mut builder = output.style;
        environment_state.ApplyState(&mut builder);
        attribute_state.ApplyState(&mut builder);
        self.ResolveFontFeatureValues(&mut builder);
        Ok(Persistent::from_ptr(builder.TakeStyle().cast_mut()))
    }

    pub(super) fn ResolvePseudoStyle(
        &mut self,
        document: &StyleDocument,
        index: usize,
        kind: PseudoStyleKind,
        originating: &ResolvedNodeStyle,
        originating_custom: &Rc<CustomProperties>,
        variable_dependencies: &mut Option<RetainedVariableDependencies>,
        _initial: &ComputedStyle,
        root: f32,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        rules: &CollectedRules,
        function_registry: Option<&crate::parsed_style_sheet::ScopedFunctionRuleMap>,
        has_layout_context: bool,
        has_nested_marker: bool,
        production_rule_sets: Option<&ResolverRuleSets>,
        rule_collections: &Rc<
            crate::resolver::style_resolver::ScopedRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>,
        current_styles: &NodeComputedStyleMap,
        current_custom: &NodeCustomPropertiesMap,
        root_style: Option<&ComputedStyle>,
    ) -> Result<Option<ResolvedPseudoOutput>, DocumentStyleError> {
        let mut trace = browser_tracing::span("style_resolve", "StyleEngine.ResolvePseudoStyle");
        trace.set("node_id", document.Query(index).node.Id() as f64);
        trace.set("pseudo", kind.Id().value() as f64);
        trace.set("rules", rules.rules.len() as f64);
        let node = document.Query(index).node;
        let parent = unsafe { &*originating.computed_style_owner.Get() };
        // Element::CanGeneratePseudoElement (element.cc:11505-11530): the
        // document element is scrolled by the viewport, never a scroll
        // container itself, so its ::scroll-marker-group follows only the
        // scroll-marker-group property (its box is a child of the root box).
        let can_generate = match kind {
            PseudoStyleKind::Placeholder => true,
            PseudoStyleKind::ScrollMarkerGroupBefore | PseudoStyleKind::ScrollMarkerGroupAfter
                if document.DocumentElement() == Some(index) =>
            {
                parent.Display() != EDisplay::kNone
                    && !parent.IsEnsuredInDisplayNone()
                    && if kind == PseudoStyleKind::ScrollMarkerGroupBefore {
                        parent.HasScrollMarkerGroupBefore()
                    } else {
                        parent.HasScrollMarkerGroupAfter()
                    }
            }
            _ => parent.CanGeneratePseudoElement(kind.Id()),
        };
        if !has_layout_context || !can_generate {
            return Ok(None);
        }
        if kind == PseudoStyleKind::Placeholder
            && !(node.IsHTMLElement("input") || node.IsHTMLElement("textarea"))
        {
            return Ok(None);
        }
        // cpp: PseudoElement::CanGeneratePseudoElement(kPseudoIdMarker) and
        // AttachLayoutTree. A marker request is matched against its
        // originating element, but it only owns a layout object when that
        // element's final computed display is a list-item display.
        if kind == PseudoStyleKind::Marker && !parent.IsDisplayListItem() {
            return Ok(None);
        }
        // A ::scroll-marker-group exists whenever its originating element can
        // generate one, matched rules or not (CanGeneratePseudoElement reads
        // the scroll-marker-group property, not the matched pseudo bits).
        if rules.rules.is_empty() && !kind.IsScrollMarkerGroup() {
            return Ok(None);
        }
        // Replaced elements have no ::before/::after child layout tree.
        if matches!(kind, PseudoStyleKind::Before | PseudoStyleKind::After)
            && [
                "input", "textarea", "img", "iframe", "video", "audio", "canvas", "select",
            ]
            .iter()
            .any(|name| node.IsHTMLElement(name))
        {
            self.diagnostics.push(DocumentStyleError::Unsupported(
                "generated pseudo on replaced/form element",
            ));
            return Ok(None);
        }
        // cpp: StyleResolver::StyleForPseudoElement. Generated pseudos use the
        // same RuleSet collector, cascade and matched-properties cache as the
        // originating element.
        if !rules.rules.iter().all(|rule| rule.transferred.is_some()) {
            return Err(DocumentStyleError::Unsupported(
                "production-pseudo-rule-owner",
            ));
        }
        let rule_sets = production_rule_sets.ok_or(DocumentStyleError::Unsupported(
            "production-pseudo-rule-set-bundle",
        ))?;
        self.translated_rule_shadow_stats
            .translated_style_resolver_attempts += 1;
        self.translated_rule_shadow_stats
            .translated_style_cascade_pseudo_attempts += 1;
        trace.set("resolved", 1.0);
        trace.set(
            "parent_custom_properties",
            originating_custom.values.len() as f64,
        );
        // Declared before every resolver input so it is dropped after them:
        // its span, opened once the result is ready, covers their teardown.
        let mut inputs_drop = DeferredSpan::default();
        let setup_trace = browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleSetup");
        let resolver_environment = CascadeEnvironment::new(environment_variables, media);
        let resolver_attribute_source = PersistentAttributeSource::new(document, index, true);
        let resolver_attribute_state = AttributeResolutionState::new();
        let resolver_attributes =
            AttributeResolver::new(&resolver_attribute_source, &resolver_attribute_state, false);
        let resolver_substitution = SubstitutionContext {
            environment: Some(&resolver_environment),
            attributes: Some(&resolver_attributes),
        };
        let resolver_images = crate::resolver::element_style_resources::ElementStyleResources::new(document, index);
        let parent_handle = originating.computed_style_owner.clone();
        let root_handle = root_style
            .map(|style| Persistent::from_ptr(style as *const ComputedStyle as *mut ComputedStyle));
        let container_runtime = ContainerQueryEvaluator {
            engine: self.container_query.as_ref(),
            document,
            media,
            states: &self.container_states,
            snapped_dependencies: None,
            stored_custom: &self.custom_properties,
            current_styles: Some(current_styles),
            current_custom: Some(current_custom),
            environment: environment_variables,
            registered: Some(&self.property_registry),
        };
        let selector_backend = self
            .selectors
            .borrow_mut()
            .BindDocument(document);
        let mut collaborators =
            crate::resolver::style_resolver::StyleResolverInputs::ordinary(
                root,
            );
        collaborators.rule_collections = Some(rule_collections.clone());
        collaborators.resolver_batch = Some(resolver_batch.clone());
        collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
        collaborators.html_quirks_user_agent_rules = rule_sets.html_quirks_user_agent.clone();
        collaborators.forced_colors_user_agent_rules = rule_sets.forced_colors_user_agent.clone();
        collaborators.pseudo_element_user_agent_rules = rule_sets.marker_user_agent.clone();
        collaborators.fullscreen_user_agent_rules = rule_sets.fullscreen_user_agent.clone();
        collaborators.root_style = root_handle;
        collaborators.color_scheme_settings = self.color_scheme_settings;
        collaborators.system_colors = self.system_colors;
        collaborators.text_link_text_color = self.text_link_colors.text_link_text_color;
        collaborators.link_color = self.text_link_colors.link_color;
        collaborators.visited_link_color = self.text_link_colors.visited_link_color;
        collaborators.active_link_color = self.text_link_colors.active_link_color;
        collaborators.pseudo_id = kind.StylingId();
        collaborators.originating_pseudo_id = match kind {
            PseudoStyleKind::BeforeMarker => PseudoId::kPseudoIdBefore,
            PseudoStyleKind::AfterMarker => PseudoId::kPseudoIdAfter,
            _ => PseudoId::kPseudoIdNone,
        };
        collaborators.originating_style = Some(parent_handle.clone());
        collaborators.subject_node = Some(index);
        let animation_subject = match kind {
            PseudoStyleKind::BeforeMarker | PseudoStyleKind::AfterMarker => {
                let parent_kind = if kind == PseudoStyleKind::BeforeMarker {
                    PseudoId::kPseudoIdBefore
                } else {
                    PseudoId::kPseudoIdAfter
                };
                document
                    .Traverse(index, StyleRelation::GeneratedPseudo(parent_kind)).First()
                    .and_then(|parent| {
                        document.Traverse(parent, StyleRelation::GeneratedPseudo(PseudoId::kPseudoIdMarker)).First()
                    })
            }
            _ => document.Traverse(index, StyleRelation::GeneratedPseudo(kind.Id())).First(),
        };
        collaborators.animation_subject_node = animation_subject;
        collaborators.container_runtime = Some(&container_runtime);
        collaborators.parent_custom_properties = Some(originating_custom.as_ref());
        collaborators.substitution_context = resolver_substitution;
        collaborators.image_resolver = Some(&resolver_images);
        collaborators.property_registry = Some(&self.property_registry);
        collaborators.function_registry = function_registry;
        collaborators.font_metrics = self.font_selector.Resolver();
        let mut interpolation_trace =
            browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleInterpolations");
        let animation_samples =
            animation_subject.map(|subject| document.AnimationStyles(document.Query(subject).node.Id()));
        interpolation_trace.set(
            "animation_effects",
            animation_samples.map_or(0, |samples| samples.len()) as f64,
        );
        let animation_interpolations = match animation_samples {
            Some(samples) if !samples.is_empty() => Some(
                crate::resolver::document_cascade::ParseAnimationInterpolations(
                    samples,
                    DocumentParserMode(document),
                )
                .map_err(|_| DocumentStyleError::Unsupported("pseudo-animation-sample-parse"))?,
            ),
            _ => None,
        };
        let transition_samples =
            animation_subject.map(|subject| document.TransitionStyles(document.Query(subject).node.Id()));
        let transition_interpolations = match transition_samples {
            Some(samples) if !samples.is_empty() => Some(
                crate::resolver::document_cascade::ParseTransitionInterpolations(
                    samples,
                    DocumentParserMode(document),
                )
                .map_err(|_| DocumentStyleError::Unsupported("pseudo-transition-sample-parse"))?,
            ),
            _ => None,
        };
        interpolation_trace.set(
            "transition_effects",
            transition_samples.map_or(0, |samples| samples.len()) as f64,
        );
        drop(interpolation_trace);
        collaborators.animations = animation_interpolations.as_ref();
        collaborators.transitions = transition_interpolations.as_ref();
        collaborators.selectors = Some(self.selectors.clone());
        collaborators.selector_backend = Some(selector_backend);
        collaborators.interaction = self.selectors.borrow().interaction;
        drop(setup_trace);
        // Covers building the request, the translated resolver (whose own
        // StyleResolver.ResolveElement span nests here) and the return of its
        // output, so the parent span's remaining self time is attributable.
        let resolver_trace =
            browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleResolver");
        let resolved = rule_sets.ResolveStyle(
            self.resolver.as_ref(),
            self.matching.as_ref(),
            &self.resolver_state,
            document,
            index,
            media,
            Some(parent_handle),
            collaborators,
        );
        drop(resolver_trace);
        let result = match resolved {
            Ok(output) => {
                let mut take_trace =
                    browser_tracing::span("style_resolve", "StyleEngine.PseudoStyleTakeStyle");
                let metrics = &output.metrics;
                self.text_link_colors.Merge(metrics);
                self.translated_rule_shadow_stats.translated_collector_calls +=
                    metrics.collector_calls;
                self.translated_rule_shadow_stats.candidates_considered +=
                    metrics.candidates_considered;
                self.translated_rule_shadow_stats.selector_matches += metrics.selector_matches;
                self.translated_rule_shadow_stats
                    .translated_property_sets_transferred += metrics.transferred_property_sets;
                self.translated_rule_shadow_stats
                    .translated_property_sets_consumed += metrics.transferred_property_sets;
                self.translated_rule_shadow_stats.typed_declarations_used +=
                    metrics.transferred_property_sets;
                self.translated_rule_shadow_stats
                    .translated_style_resolver_applied += 1;
                self.translated_rule_shadow_stats
                    .translated_style_cascade_pseudo_applied += 1;
                take_trace.set("custom_properties", output.custom_properties.values.len() as f64);
                take_trace.set(
                    "shares_parent_custom_properties",
                    Rc::ptr_eq(&output.custom_properties, originating_custom) as u8 as f64,
                );
                take_trace.set(
                    "referenced_custom_properties",
                    output.referenced_custom_properties.len() as f64,
                );
                let mut builder = output.style;
                resolver_environment.ApplyState(&mut builder);
                resolver_attribute_state.ApplyState(&mut builder);
                if has_nested_marker {
                    builder.SetPseudoElementStyles(
                        PseudoIdFlags::from_list(&[PseudoId::kPseudoIdMarker]).Bits(),
                    );
                }
                if matches!(
                    kind,
                    PseudoStyleKind::Marker
                        | PseudoStyleKind::BeforeMarker
                        | PseudoStyleKind::AfterMarker
                ) {
                    builder.AdjustStyleForMarker(parent);
                }
                self.ResolveFontFeatureValues(&mut builder);
                let mut style = Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
                let computed_style = unsafe { &*style.Get() };
                if computed_style.HasVariableDeclaration() || computed_style.HasVariableReference()
                {
                    MergePseudoVariableDependencies(
                        variable_dependencies,
                        output.variable_dependencies_complete,
                        &output.referenced_custom_properties,
                    );
                }
                drop(take_trace);
                if !has_nested_marker && !kind.IsNestedMarker() {
                    let mut reuse_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleReuseCached",
                    );
                    if let Some(old) = document.Query(index).style {
                        let cached = unsafe { &*old.computed_style_owner.Get() }
                            .GetCachedPseudoElementStyleWithoutArgument(kind.StylingId());
                        reuse_trace.set("had_cached", (!cached.is_null()) as u8 as f64);
                        // cpp: ComputedStyle::operator== (computed_style.h:933-936)
                        // after the identity check every Blink comparison of
                        // style pointers performs first (base::ValuesEquivalent).
                        if unsafe { cached.as_ref() }.is_some_and(|old| {
                            std::ptr::eq(old, computed_style)
                                || (old == computed_style
                                    && old.HasAttrFunction() == computed_style.HasAttrFunction())
                        }) {
                            reuse_trace.set("reused", 1.0);
                            style = Persistent::from_ptr(cached as *mut ComputedStyle);
                        }
                    }
                }
                let computed_style = unsafe { &*style.Get() };
                {
                    let _cache_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleAddCached",
                    );
                    parent.AddCachedPseudoElementStyle(
                        style.Get(),
                        kind.StylingId(),
                        &foundation::g_null_atom,
                    );
                }
                // PseudoElementLayoutObjectIsNeeded (pseudo_element.cc:
                // 826-870): a ::scroll-marker needs a box only when its
                // content is not normal; a ::scroll-marker-group whenever it
                // is displayed.
                let needs_layout_object = !(kind == PseudoStyleKind::FirstLine
                    || computed_style.Display() == EDisplay::kNone
                    || (kind == PseudoStyleKind::ScrollMarker
                        && computed_style.ContentBehavesAsNormal())
                    || (matches!(kind, PseudoStyleKind::Before | PseudoStyleKind::After)
                        && computed_style.ContentPreventsBoxGeneration())
                    || (matches!(
                        kind,
                        PseudoStyleKind::Marker
                            | PseudoStyleKind::BeforeMarker
                            | PseudoStyleKind::AfterMarker
                    ) && computed_style.ContentPreventsBoxGeneration()));
                let value = if needs_layout_object {
                    let _project_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleProject",
                    );
                    Some(ResolvedPseudoOutput {
                        pseudo: Self::ProjectPseudoElement(style)?,
                        custom_properties: output.custom_properties,
                    })
                } else {
                    let _drop_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleDropOutput",
                    );
                    drop(style);
                    drop(output.custom_properties);
                    None
                };
                {
                    let _drop_trace = browser_tracing::span(
                        "style_resolve",
                        "StyleEngine.PseudoStyleDropOutput",
                    );
                    drop(builder);
                    drop(output.matched_signatures);
                    drop(output.referenced_custom_properties);
                    drop(output.local_custom_properties);
                }
                Ok(value)
            }
            Err(failures) => {
                self.translated_rule_shadow_stats
                    .translated_style_resolver_failures += 1;
                self.translated_rule_shadow_stats
                    .translated_style_cascade_pseudo_failures += 1;
                if {
                    static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    *ENV_SWITCH
                        .get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some())
                } {
                    eprintln!(
                        "translated pseudo StyleResolver failure node={index} pseudo={kind:?}: {failures:?}"
                    );
                }
                Err(DocumentStyleError::Unsupported(
                    "production-pseudo-style-resolver",
                ))
            }
        };
        // The resolver inputs above (environment, attribute and image
        // sources, container evaluator, parsed interpolations) are dropped
        // when this returns, inside this span.
        inputs_drop.Begin("style_resolve", "StyleEngine.PseudoStyleDropInputs");
        result
    }

    pub(super) fn ResolveNestedMarkerStyle(
        &mut self,
        document: &StyleDocument,
        index: usize,
        kind: PseudoStyleKind,
        originating: &PseudoElement,
        originating_custom: &Rc<CustomProperties>,
        variable_dependencies: &mut Option<RetainedVariableDependencies>,
        _old_marker: Option<&PseudoElement>,
        initial: &ComputedStyle,
        root: f32,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        rules: &CollectedRules,
        function_registry: Option<&crate::parsed_style_sheet::ScopedFunctionRuleMap>,
        has_layout_context: bool,
        production_rule_sets: &ResolverRuleSets,
        rule_collections: &Rc<
            crate::resolver::style_resolver::ScopedRuleCollectionCache,
        >,
        resolver_batch: &Rc<crate::resolver::style_resolver::CSSDefaultStyleSheets>,
        current_styles: &NodeComputedStyleMap,
        current_custom: &NodeCustomPropertiesMap,
        root_style: Option<&ComputedStyle>,
    ) -> Result<Option<PseudoElement>, DocumentStyleError> {
        let mut trace =
            browser_tracing::span("style_resolve", "StyleEngine.ResolveNestedMarkerStyle");
        trace.set("node_id", document.Query(index).node.Id() as f64);
        trace.set("rules", rules.rules.len() as f64);
        let parent = unsafe { &*originating.computed_style_owner.Get() };
        if !has_layout_context
            || rules.rules.is_empty()
            || !parent.CanGeneratePseudoElement(PseudoId::kPseudoIdMarker)
        {
            return Ok(None);
        }
        let mut originating_style = ResolvedNodeStyle::default();
        originating_style.SetComputedStyleOwner(originating.computed_style_owner.clone());
        Ok(self
            .ResolvePseudoStyle(
                document,
                index,
                kind,
                &originating_style,
                originating_custom,
                variable_dependencies,
                initial,
                root,
                media,
                environment_variables,
                rules,
                function_registry,
                true,
                false,
                Some(production_rule_sets),
                rule_collections,
                resolver_batch,
                current_styles,
                current_custom,
                root_style,
            )?
            .map(|output| output.pseudo))
    }

    pub(super) fn ProjectPseudoElement(
        style: Persistent<ComputedStyle>,
    ) -> Result<PseudoElement, DocumentStyleError> {
        let computed_style = unsafe { &*style.Get() };
        // DOM/Layout consumes a projection of computed style ContentData; the computed style
        // content chain remains the computed value and cache-owned source.
        let mut text = String::new();
        let mut projected_content = Vec::new();
        let mut content = computed_style.GetContentData();
        while let Some(data) = content {
            let data_ref = unsafe { &*data };
            if data_ref.IsText() {
                let value = unsafe { &*(data as *const TextContentData) }
                    .GetText()
                    .Utf8();
                text.push_str(&value);
                projected_content.push(PseudoContent::Text(value));
            } else if data_ref.IsCounter() && !data_ref.IsAltCounter() {
                // core/dom/pseudo_element.cc: PseudoElement::AttachLayoutTree.
                // Projection preserves order. Layout computes the text after
                // attaching both preceding siblings and their pseudo-elements.
                projected_content.push(PseudoContent::Counter(Persistent::from_ptr(
                    data.cast::<layout_style::style::content_data::CounterContentData>(),
                )));
            } else if data_ref.IsImage() {
                let style_image = unsafe { &*(data as *const ImageContentData) }.GetImage();
                let image = style_image;
                if let Some(image) = unsafe { image.as_ref() }.and_then(FetchedImage) {
                    let respect_orientation = computed_style.ImageOrientation();
                    let (natural_width, natural_height) = image
                        .NaturalSize(respect_orientation)
                        .map_or((None, None), |(width, height)| (Some(width), Some(height)));
                    projected_content.push(PseudoContent::Image {
                        resource_id: image.ResourceId(),
                        shader: None,
                        natural_width,
                        natural_height,
                        resolution_scale: image.ResolutionScale(),
                        known_to_be_opaque: image.StyleImage().KnownToBeOpaque(computed_style),
                        style_image,
                    });
                } else if let Some(shader) = unsafe { image.as_ref() }.and_then(|image| {
                    layout_style_paint::style_paint_values::ComputeGeneratedImageShader(
                        computed_style,
                        image,
                    )
                }) {
                    projected_content.push(PseudoContent::Image {
                        resource_id: 0,
                        shader: Some(shader),
                        natural_width: None,
                        natural_height: None,
                        resolution_scale: 1.0,
                        known_to_be_opaque: false,
                        style_image,
                    });
                }
            }
            content = data_ref.Next();
        }
        let mut pseudo = PseudoElement {
            text,
            content: projected_content,
            display_contents: computed_style.Display() == EDisplay::kContents,
            ..Default::default()
        };
        pseudo.SetComputedStyleOwner(style);
        Ok(pseudo)
    }
}
