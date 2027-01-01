// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Uncached StyleRequests from the attached layout tree after style recalc.
use super::*;

pub(super) enum UncachedStyle {
    Scrollbar {
        pseudo_id: PseudoId,
        part: crate::scrollbar_style::ScrollbarStylePart,
        scrollbar: Option<crate::scrollbar_style::ScrollbarStyleState>,
    },
    FirstLine,
    FirstLineInherited,
}

impl DocumentStyleEngine {
    // LayoutObject::FirstLineStyleWithoutFallback and GetUncachedPseudoElementStyle
    // (layout_object.cc:4497-4548,4573-4595).
    pub(crate) fn ResolveFirstLineStyle(
        &mut self,
        document: &Document,
        request: crate::FirstLineStyleRequest<'_>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        self.EnsureAttached()?;
        if document.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let (element, parent, style, kind) = match request {
            crate::FirstLineStyleRequest::Block { ancestor, block } => {
                let Some(style) = document.ResolvedStyleFor(block) else {
                    return Ok(None);
                };
                (
                    ancestor,
                    block,
                    style.computed_style_owner.clone(),
                    UncachedStyle::FirstLine,
                )
            }
            crate::FirstLineStyleRequest::Inherited {
                element,
                parent,
                parent_style,
            } => (
                element,
                parent,
                Persistent::from_ptr(std::ptr::from_ref(parent_style).cast_mut()),
                UncachedStyle::FirstLineInherited,
            ),
        };
        let media = self.media_values.clone();
        self.ResolveUncachedStyle(document, &media, element, parent, style, kind)
    }

    pub(super) fn ResolveUncachedStyle(
        &mut self,
        document: &Document,
        media: &MediaValuesCachedData,
        element: usize,
        parent: usize,
        parent_style: Persistent<ComputedStyle>,
        request: UncachedStyle,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let scrollbar_request = matches!(request, UncachedStyle::Scrollbar { .. });
        // StyleEngine::UpdateActiveStyle has run in this lifecycle's style
        // update (custom_scrollbar.cc:143-152 updates it when not in recalc):
        // the retained active sheets, their RuleSets and the global inputs
        // are current for them.
        let Some(function_registry) = self
            .global_style_inputs
            .as_ref()
            .filter(|inputs| {
                Arc::ptr_eq(&inputs.sheets, &self.active_sheets) && inputs.media == *media
            })
            .map(|inputs| inputs.function_registry.clone())
        else {
            return Err(DocumentStyleError::Unsupported(if scrollbar_request {
                "scrollbar style request before the style lifecycle"
            } else {
                "first-line style request before the style lifecycle"
            }));
        };
        let active = self.active_sheets.clone();
        let scopes = self.active_sheet_scopes.clone();
        let style = {
            let sheets = active
                .iter()
                .map(|(sheet, origin)| (sheet.as_ref(), *origin))
                .collect::<Vec<_>>();
            let rule_sets = self
                .ActiveResolverRuleSets(document, media, &sheets, &active, &scopes)
                .ok_or(DocumentStyleError::Unsupported(if scrollbar_request {
                    "scrollbar-rule-set-bundle"
                } else {
                    "first-line-rule-set-bundle"
                }))?;
            let rule_collections = self
                .retained_rule_collections
                .get_or_insert_with(|| {
                    Rc::new(crate::resolver::style_resolver::ScopedRuleCollectionCache::default())
                })
                .clone();
            let resolver_batch = self
                .retained_resolver_batch
                .get_or_insert_with(|| {
                    Rc::new(
                        crate::resolver::style_resolver::CSSDefaultStyleSheets::ForMediaControls(
                            rule_sets.media_controls_user_agent.clone(),
                            rule_sets.forced_media_controls_user_agent.clone(),
                        ),
                    )
                })
                .clone();
            let root_style = document
                .DocumentElement()
                .and_then(|root| document.ResolvedStyleFor(root))
                .map(|style| style.computed_style_owner.clone());
            let root_font_size = root_style.as_ref().map_or_else(
                || {
                    unsafe { &*parent_style.Get() }
                        .GetFontDescription()
                        .ComputedSize()
                },
                |style| unsafe { &*style.Get() }.GetFontDescription().ComputedSize(),
            );
            let environment = CascadeEnvironment::new(None, media);
            let attribute_source = PersistentAttributeSource::new(
                document,
                element,
                document.Node(element).Namespace() == DOMNamespace::kHTML,
            );
            let attribute_state = AttributeResolutionState::new();
            let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
            let images = crate::resolver::element_style_resources::ElementStyleResources::new(
                document, element,
            );
            let container_runtime = ContainerQueryEvaluator {
                engine: self.container_query.as_ref(),
                document,
                media,
                states: &self.container_states,
                snapped_dependencies: None,
                stored_custom: &self.custom_properties,
                current_styles: None,
                current_custom: None,
                environment: None,
                registered: Some(&self.property_registry),
            };
            let selector_backend = self.selectors.borrow_mut().BindDocument(document);
            let mut collaborators =
                crate::resolver::style_resolver::StyleResolverInputs::ordinary(root_font_size);
            collaborators.rule_collections = Some(rule_collections);
            collaborators.resolver_batch = Some(resolver_batch);
            collaborators.vtt_style_sheets = Some(self.vtt_style_sheets.clone());
            collaborators.html_quirks_user_agent_rules = rule_sets.html_quirks_user_agent.clone();
            collaborators.forced_colors_user_agent_rules =
                rule_sets.forced_colors_user_agent.clone();
            collaborators.pseudo_element_user_agent_rules = rule_sets.marker_user_agent.clone();
            collaborators.fullscreen_user_agent_rules = rule_sets.fullscreen_user_agent.clone();
            collaborators.root_style = root_style;
            collaborators.color_scheme_settings = self.color_scheme_settings;
            collaborators.system_colors = self.system_colors;
            collaborators.text_link_text_color = self.text_link_colors.text_link_text_color;
            collaborators.link_color = self.text_link_colors.link_color;
            collaborators.visited_link_color = self.text_link_colors.visited_link_color;
            collaborators.active_link_color = self.text_link_colors.active_link_color;
            // Element::UncachedStyleForPseudoElement (element.cc:11397-11413):
            // an inherited first line uses kPseudoIdNone during matching and
            // does not start animations. Tag the result after the cascade.
            let inherited = matches!(request, UncachedStyle::FirstLineInherited);
            match request {
                UncachedStyle::Scrollbar {
                    pseudo_id,
                    part,
                    scrollbar,
                } => {
                    collaborators.pseudo_id = pseudo_id;
                    collaborators.scrollbar = scrollbar.map(Rc::new);
                    collaborators.scrollbar_part = part;
                    collaborators.originating_style = Some(parent_style.clone());
                }
                UncachedStyle::FirstLine => {
                    collaborators.pseudo_id = PseudoId::kPseudoIdFirstLine;
                    collaborators.originating_style = document
                        .ResolvedStyleFor(element)
                        .map(|style| style.computed_style_owner.clone());
                }
                UncachedStyle::FirstLineInherited => {}
            }
            collaborators.subject_node = Some(element);
            collaborators.container_runtime = Some(&container_runtime);
            collaborators.parent_custom_properties =
                self.custom_properties.get(&parent).map(Rc::as_ref);
            collaborators.substitution_context = SubstitutionContext {
                environment: Some(&environment),
                attributes: Some(&attributes),
            };
            collaborators.image_resolver = Some(&images);
            collaborators.property_registry = Some(&self.property_registry);
            collaborators.function_registry = function_registry.first().map(Rc::as_ref);
            collaborators.font_metrics = self.font_selector.Resolver();
            collaborators.selectors = Some(self.selectors.clone());
            collaborators.selector_backend = Some(selector_backend);
            collaborators.interaction = self.selectors.borrow().interaction;
            let output = rule_sets
                .ResolveStyle(
                    self.resolver.as_ref(),
                    self.matching.as_ref(),
                    &self.resolver_state,
                    document,
                    element,
                    media,
                    Some(parent_style),
                    collaborators,
                )
                .map_err(|_| {
                    DocumentStyleError::Unsupported(if scrollbar_request {
                        "scrollbar-part-style-resolution"
                    } else {
                        "first-line-style-resolution"
                    })
                })?;
            self.text_link_colors.Merge(&output.metrics);
            // StyleResolverState::TakeStyle (style_resolver_state.cc:179-196): a
            // kForRenderer pseudo-element request no rule matched
            // (HadNoMatchedProperties, style_resolver.cc:1408-1412,1826-1830)
            // has no style. An inline without declarations still inherits.
            if !inherited && output.metrics.had_no_matched_properties {
                return Ok(None);
            }
            let mut builder = output.style;
            environment.ApplyState(&mut builder);
            attribute_state.ApplyState(&mut builder);
            if inherited {
                builder.SetStyleType(PseudoId::kPseudoIdFirstLineInherited);
            }
            self.ResolveFontFeatureValues(&mut builder);
            Persistent::from_ptr(builder.TakeStyle().cast_mut())
        };
        Ok(Some(style))
    }
}
