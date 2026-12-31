// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Uncached custom scrollbar parts and scroll corners on the live source element.
use super::*;

impl DocumentStyleEngine {
    /// cpp: CustomScrollbar::UpdateScrollbarPart -> GetScrollbarPseudoElementStyle
    /// (custom_scrollbar.cc:137-165, 240-246): the uncached style of one
    /// `part` of a custom scrollbar whose style source is the node
    /// `source_node_id` (LayoutObject::GetUncachedPseudoElementStyle with
    /// StyleRequest(PseudoForScrollbarPart(part), scrollbar, part,
    /// &source_style)). `scrollbar` carries the live Scrollbar facts the
    /// scrollbar pseudo-classes match; :window-inactive reads the page
    /// activity `StyleMutation::PageFocusChanged` stored. Like
    /// `UpdateForElement`, a synchronous request made after `Update`. None
    /// when no rule styles the part or the node has no element style.
    pub fn StyleForScrollbarPart(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        use crate::scrollbar_style::{ScrollbarStylePart, ScrollbarStyleState};
        let to_style_part = |part: foundation::scrollbar_part::ScrollbarPart| {
            ScrollbarStylePart::try_from(part as u32).unwrap_or(ScrollbarStylePart::kNoPart)
        };
        let style_part = to_style_part(part);
        let Some(pseudo_id) = style_part.PseudoId() else {
            return Ok(None);
        };
        let Some(source) = document.GetDocument().FindNodeById(source_node_id) else {
            return Ok(None);
        };
        let state = ScrollbarStyleState {
            page_active: self.selectors.borrow().page_is_active,
            enabled: scrollbar.enabled,
            horizontal: scrollbar.horizontal,
            hovered_part: to_style_part(scrollbar.hovered_part),
            pressed_part: to_style_part(scrollbar.pressed_part),
            native_theme_has_buttons: scrollbar.native_theme_has_buttons,
            scroll_corner_visible: scrollbar.scroll_corner_visible,
        };
        let media = self.media_values.clone();
        self.ResolveUncachedScrollbarStyle(
            document.GetDocumentMut(),
            &media,
            source,
            pseudo_id,
            style_part,
            Some(state),
        )
    }

    /// cpp: PaintLayerScrollableArea::UpdateScrollCornerStyle
    /// (paint_layer_scrollable_area.cc): the uncached ::-webkit-scrollbar-corner
    /// style of the style source `source_node_id`, StyleRequest(
    /// kPseudoIdScrollbarCorner, &source_style) without a scrollbar. Only
    /// :window-inactive applies, from the stored page activity.
    pub fn StyleForScrollCorner(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let Some(source) = document.GetDocument().FindNodeById(source_node_id) else {
            return Ok(None);
        };
        let media = self.media_values.clone();
        self.ResolveUncachedScrollbarStyle(
            document.GetDocumentMut(),
            &media,
            source,
            PseudoId::kPseudoIdScrollbarCorner,
            crate::scrollbar_style::ScrollbarStylePart::kNoPart,
            None,
        )
    }

    /// cpp: CustomScrollbar::GetScrollbarPseudoElementStyle
    /// (custom_scrollbar.cc:137-165) -> LayoutObject::
    /// GetUncachedPseudoElementStyle (layout_object.cc) -> Element::
    /// UncachedStyleForPseudoElement -> StyleResolver::StyleForPseudoElement
    /// with StyleRequest(pseudo_id, scrollbar, part, &source_style)
    /// (style_request.h). PaintLayerScrollableArea::UpdateScrollCornerStyle
    /// asks the same way for kPseudoIdScrollbarCorner without a scrollbar.
    ///
    /// Resolves one scrollbar part through the document's current RuleSets
    /// and StyleResolver, inheriting from the live source element's
    /// ComputedStyle. The result is uncached: it neither reads nor fills the
    /// element's pseudo-element style cache, and the caller hands it to the
    /// same scrollbar part. Runs after the style lifecycle (Document is
    /// style-clean), as Blink's call from LayoutBox::StyleDidChange /
    /// PaintLayerScrollableArea does inside the lifecycle.
    fn ResolveUncachedScrollbarStyle(
        &mut self,
        document_owner: &mut Document,
        media: &MediaValuesCachedData,
        source_node: usize,
        pseudo_id: PseudoId,
        part: crate::scrollbar_style::ScrollbarStylePart,
        scrollbar: Option<crate::scrollbar_style::ScrollbarStyleState>,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let mut trace =
            browser_tracing::span("style_resolve", "StyleEngine.ResolveScrollbarPartStyle");
        trace.set("pseudo", pseudo_id.value() as f64);
        self.EnsureAttached()?;
        if document_owner.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        // LayoutObject::GetUncachedPseudoElementStyle asks the first Element
        // ancestor-or-self of the style source's node.
        let mut element = (source_node < document_owner.NodeCount()).then_some(source_node);
        while let Some(index) = element {
            if document_owner.Node(index).Type() == DOMNodeType::kElement {
                break;
            }
            element = document_owner.Node(index).Parent();
        }
        let Some(element) = element else {
            return Ok(None);
        };
        // The originating style is the live element's own owner, the one its
        // LayoutObject shares (layout_object->StyleRef()).
        let Some(source_style) = document_owner
            .ResolvedStyleFor(element)
            .map(|style| style.computed_style_owner.clone())
        else {
            return Ok(None);
        };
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
            return Err(DocumentStyleError::Unsupported(
                "scrollbar style request before the style lifecycle",
            ));
        };
        let active = self.active_sheets.clone();
        let scopes = self.active_sheet_scopes.clone();
        let style = {
            let document = &*document_owner;
            let sheets = active
                .iter()
                .map(|(sheet, origin)| (sheet.as_ref(), *origin))
                .collect::<Vec<_>>();
            let rule_sets = self
                .ActiveResolverRuleSets(document, media, &sheets, &active, &scopes)
                .ok_or(DocumentStyleError::Unsupported("scrollbar-rule-set-bundle"))?;
            let rule_collections = self
                .retained_rule_collections
                .get_or_insert_with(|| {
                    Rc::new(crate::resolver::style_resolver::ScopedRuleCollectionCache::default())
                })
                .clone();
            let resolver_batch = self
                .retained_resolver_batch
                .get_or_insert_with(|| {
                    Rc::new(crate::resolver::style_resolver::CSSDefaultStyleSheets::ForMediaControls(
                        rule_sets.media_controls_user_agent.clone(),
                        rule_sets.forced_media_controls_user_agent.clone(),
                    ))
                })
                .clone();
            let root_style = document
                .DocumentElement()
                .and_then(|root| document.ResolvedStyleFor(root))
                .map(|style| style.computed_style_owner.clone());
            let root_font_size = root_style.as_ref().map_or_else(
                || unsafe { &*source_style.Get() }.GetFontDescription().ComputedSize(),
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
            let images =
                crate::resolver::element_style_resources::ElementStyleResources::new(document, element);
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
            collaborators.forced_colors_user_agent_rules = rule_sets.forced_colors_user_agent.clone();
            collaborators.pseudo_element_user_agent_rules = rule_sets.marker_user_agent.clone();
            collaborators.fullscreen_user_agent_rules = rule_sets.fullscreen_user_agent.clone();
            collaborators.root_style = root_style;
            collaborators.color_scheme_settings = self.color_scheme_settings;
            collaborators.system_colors = self.system_colors;
            collaborators.text_link_text_color = self.text_link_colors.text_link_text_color;
            collaborators.link_color = self.text_link_colors.link_color;
            collaborators.visited_link_color = self.text_link_colors.visited_link_color;
            collaborators.active_link_color = self.text_link_colors.active_link_color;
            collaborators.pseudo_id = pseudo_id;
            collaborators.scrollbar = scrollbar.map(Rc::new);
            collaborators.scrollbar_part = part;
            collaborators.originating_style = Some(source_style.clone());
            collaborators.subject_node = Some(element);
            collaborators.container_runtime = Some(&container_runtime);
            collaborators.parent_custom_properties =
                self.custom_properties.get(&element).map(Rc::as_ref);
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
            let output = rule_sets.ResolveStyle(
                self.resolver.as_ref(),
                self.matching.as_ref(),
                &self.resolver_state,
                document,
                element,
                media,
                Some(source_style),
                collaborators,
            )
            .map_err(|_| DocumentStyleError::Unsupported("scrollbar-part-style-resolution"))?;
            self.text_link_colors.Merge(&output.metrics);
            // StyleResolverState::TakeStyle (style_resolver_state.cc:179-196): a
            // kForRenderer pseudo-element request no rule matched
            // (HadNoMatchedProperties, style_resolver.cc:1408-1412,1826-1830)
            // has no style, so the part gets no LayoutCustomScrollbarPart
            // (custom_scrollbar.cc:245-248).
            if output.metrics.had_no_matched_properties {
                trace.set("resolved", 0.0);
                return Ok(None);
            }
            let mut builder = output.style;
            environment.ApplyState(&mut builder);
            attribute_state.ApplyState(&mut builder);
            self.ResolveFontFeatureValues(&mut builder);
            Persistent::from_ptr(builder.TakeStyle().cast_mut())
        };
        // custom_scrollbar.cc:159-163.
        if scrollbar.is_some() && unsafe { &*style.Get() }.DependsOnFontMetrics() {
            document_owner.SetScrollbarPseudoElementStylesDependOnFontMetrics(element, true);
        }
        trace.set("resolved", 1.0);
        Ok(Some(style))
    }
}
