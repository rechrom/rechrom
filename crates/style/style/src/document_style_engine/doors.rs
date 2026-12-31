// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine doors: construction, `Apply(StyleMutation)` for every
//! outside input, the `Update` / `UpdateForElement` lifecycle entries and the
//! borrowed `Query` read view. The Set* inputs behind `Apply` stay crate-private.
#![allow(non_snake_case)]
use super::*;
use crate::mutation::StyleMutation;
use foundation::LifecycleInvalidation;

impl DocumentStyleEngine {
    /// The single input door. Each variant calls the owner method Blink's
    /// Document/Page call on StyleEngine (see `StyleMutation`); the engine
    /// keeps the new value and reports only the lifecycle phases it dirtied.
    pub fn Apply(
        &mut self,
        document: &mut DOM,
        mutation: StyleMutation<'_>,
    ) -> LifecycleInvalidation {
        let style_if = |changed: bool| {
            if changed {
                LifecycleInvalidation::STYLE
            } else {
                LifecycleInvalidation::NONE
            }
        };
        match mutation {
            StyleMutation::AttachFontEngine(fonts) => {
                if self.font_selector.FontEngine().is_none() {
                    self.AttachFontEngine(fonts);
                }
                LifecycleInvalidation::NONE
            }
            // cpp: style_engine.cc:636-646 StyleEngine::MediaQueryAffectingValueChanged
            // marks the active sheets dirty; the next UpdateActiveStyle compares
            // the RuleSets' media results (UpdateForStyleRequest) and Document::
            // MediaQueryAffectingValueChanged re-evaluates <picture>/srcset
            // sources, hence the resource qualifiers.
            StyleMutation::MediaChanged(media) => {
                if *self.media_values == media {
                    return LifecycleInvalidation::NONE;
                }
                self.media_values = Rc::new(media);
                LifecycleInvalidation::STYLE_AND_RESOURCES
            }
            // cpp: style_engine.cc:1388-1402 StyleEngine::PlatformColorsChanged ->
            // MarkAllElementsForStyleRecalc (4714-4724): a theme change restyles everything.
            StyleMutation::ThemeChanged(metrics) => {
                let changed = self.menu_list_native_theme_metrics != Some(metrics);
                let had_metrics = self.menu_list_native_theme_metrics.is_some();
                self.SetMenuListNativeThemeMetrics(metrics);
                if changed && had_metrics {
                    document.GetDocumentMut().InvalidateAllStyles();
                }
                style_if(changed && had_metrics)
            }
            StyleMutation::InteractionStateChanged(state) => style_if(
                self.SetUserInteractionState(document, state)
                    .expect("Page StyleEngine belongs to its retained Document"),
            ),
            StyleMutation::PageFocusChanged {
                focused_and_active,
                page_active,
            } => style_if(
                self.SetPageFocusState(document, focused_and_active, page_active)
                    .unwrap_or_else(|error| panic!("{error}")),
            ),
            StyleMutation::ContainerSizesChanged(sizes) => {
                let sizes = sizes
                    .iter()
                    .filter_map(|&(element, width, height)| {
                        element
                            .Index(document.GetDocument())
                            .map(|node| (node, width, height))
                    })
                    .collect::<Vec<_>>();
                style_if(
                    self.SetContainerSizes(document, sizes)
                        .unwrap_or_else(|error| panic!("container size publication failed: {error}")),
                )
            }
            StyleMutation::ContainerSizesChangedForNodes(sizes) => {
                let sizes = {
                    let owner = document.GetDocument();
                    sizes
                        .filter_map(|(node_id, width, height)| {
                            owner
                                .FindNodeById(node_id)
                                .filter(|&node| owner.ElementHandle(node).is_some())
                                .map(|node| (node, width, height))
                        })
                        .collect::<Vec<_>>()
                };
                style_if(
                    self.SetContainerSizes(document, sizes)
                        .unwrap_or_else(|error| panic!("container size publication failed: {error}")),
                )
            }
            // The frame's media facts also carry LayoutTheme's platform inputs
            // (LayoutThemeDefault::ClampedMenuListArrowPaddingSize reads the
            // web theme's up-arrow width and ChromeClient::
            // WindowToViewportScalar, the screen device scale), so one change
            // point feeds both StyleEngine owners; each restyles only on a
            // real change.
            StyleMutation::FrameMediaChanged(facts) => {
                let theme = layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics {
                    scrollbar_up_arrow_width_dip: facts.scrollbar_up_arrow_width_dip,
                    window_to_viewport_scale: facts.device_pixel_ratio,
                };
                let mut invalidation = self.Apply(document, StyleMutation::ThemeChanged(theme));
                // Page::UpdateColorProviders -> StyleEngine::
                // PlatformColorsChanged (style_engine.cc:1388-1402): the
                // MatchedPropertiesCache holds resolved system colors, and
                // every element restyles.
                let system_colors = style_resolve::layout_theme::SystemColorContext {
                    native_system_colors: facts.native_system_colors,
                };
                if self.system_colors != system_colors {
                    self.system_colors = system_colors;
                    self.matched_properties_cache.borrow_mut().Clear();
                    document.GetDocumentMut().InvalidateAllStyles();
                    invalidation |= LifecycleInvalidation::STYLE;
                }
                invalidation |= self.Apply(
                    document,
                    StyleMutation::MediaChanged(MediaValuesCachedData::FromFrame(facts)),
                );
                invalidation
            }
            // cpp: style_engine.cc:1373-1386 StyleEngine::FontsNeedUpdate:
            // resolver_->InvalidateMatchedPropertiesCache(), then the
            // font-metric styles recalc (Node::
            // MarkSubtreeNeedsStyleRecalcForFontUpdates, element.cc).
            StyleMutation::FontsNeedUpdate => {
                document.GetDocumentMut().StyleStateMut().fonts_need_update = false;
                self.matched_properties_cache.borrow_mut().Clear();
                style_if(document.GetDocumentMut().InvalidateStylesForFontMetrics() != 0)
            }
            StyleMutation::Detach => {
                self.DidDetach();
                LifecycleInvalidation::NONE
            }
        }
    }

    /// The style half of Blink's Document::UpdateStyleAndLayoutTree
    /// (document.cc:2630-2670) -> StyleEngine::UpdateActiveStyle / RecalcStyle
    /// (style_engine.cc:829-836, 4073-4100). Reads the media values, metrics and theme stored by
    /// `Apply` and selects its own CSSDefaultStyleSheets for the Document.
    /// `Err(DocumentStyleError::FontPending)` asks the caller to complete the
    /// announced font loads and run Update again.
    pub fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError> {
        CommitCSSOMEdits(document);
        self.ConsumeFontsNeedUpdate(document);
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(document.GetDocument(), media.theme.mobile_media_controls);
        self.UpdateForStyleRequest(document.GetDocumentMut(), &media, sheets.into(), None, None)
    }

    /// cpp: style_engine.cc:1373-1386 StyleEngine::FontsNeedUpdate's
    /// resolver_->InvalidateMatchedPropertiesCache() for a FontFaceCache
    /// change the Document recorded (DOM::FontsNeedUpdate, which already
    /// marked the font-metric styles): cached entries hold font-relative
    /// lengths resolved against the old fonts.
    fn ConsumeFontsNeedUpdate(&mut self, document: &mut DOM) {
        if document.GetDocument().StyleState().fonts_need_update {
            document.GetDocumentMut().StyleStateMut().fonts_need_update = false;
            self.matched_properties_cache.borrow_mut().Clear();
        }
    }

    /// cpp: element.cc:10249-10346 Element::EnsureComputedStyle /
    /// Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954): after the normal
    /// lifecycle, resolve only the missing flat-tree ancestor chain of a
    /// script-query target.
    pub fn UpdateForElement(
        &mut self,
        document: &mut DOM,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError> {
        let Some(node) = element.Index(document.GetDocument()) else {
            return Ok(());
        };
        CommitCSSOMEdits(document);
        self.ConsumeFontsNeedUpdate(document);
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(document.GetDocument(), media.theme.mobile_media_controls);
        self.EnsureComputedStyle(document, &media, sheets, node)
    }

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

    /// The read door: a borrowed view over this live owner.
    pub fn Query(&self) -> crate::queries::StyleQuery<'_> {
        self
    }

    /// cpp: css_default_style_sheets.cc:76-81 CSSDefaultStyleSheets::Instance():
    /// the default sheets are created on first use and shared afterwards.
    fn UserAgentStyleSheets(&mut self) -> Rc<crate::user_agent_style_sheets::UserAgentStyleSheets> {
        self.user_agent_style_sheets
            .get_or_insert_with(|| {
                Rc::new(crate::user_agent_style_sheets::UserAgentStyleSheets::new())
            })
            .clone()
    }

    /// cpp: style_engine.cc StyleEngine::StyleEngine(Document&): the engine
    /// creates its Document's CSSFontSelector (`font_selector_`) over the
    /// FontCache, here the Page's shared FontEngine. The selector keeps the
    /// handle's identity for the engine's life; no later update compares or
    /// rebinds it.
    pub fn WithFontEngine(owner: &DOM, font_engine: font_engine::FontEngineHandle) -> Self {
        let mut engine = Self::new(owner);
        engine.AttachFontEngine(font_engine);
        engine
    }

    fn AttachFontEngine(&mut self, font_engine: font_engine::FontEngineHandle) {
        self.font_selector.Attach(font_engine);
    }

    /// Whether the last Update consumed a provisional font metric (a
    /// font-relative unit or a measured text width whose face was not yet
    /// admitted), cleared. After the caller completed the recorded queries
    /// (`FontEngine::CompleteSystemQueries`) and they changed the fonts, it
    /// invalidates font-metric styles and runs Update again (Blink's
    /// CSSFontSelector::FontsNeedUpdate -> StyleEngine::FontsNeedUpdate).
    pub fn TakeFontMetricsPending(&mut self) -> bool {
        self.font_selector.TakeMetricsPending()
    }

    /// CSSAnimations::MaybeApplyPendingUpdate's input
    /// (core/animation/css/css_animations.cc), run from
    /// PostStyleUpdateScope::ApplyAnimations after the style update: the
    /// per-element CSSAnimationUpdates Update computed at element recalc,
    /// taken. The caller hands them to the Document's AnimationEngine
    /// (`animation::AnimationMutation::ApplyCSSAnimationUpdate`). Empty when no
    /// element's animation list or @keyframes rule changed.
    pub fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate {
        self.css_animations
            .first_mut()
            .map(css_animations::CSSAnimations::TakePendingUpdate)
            .unwrap_or_default()
    }

    pub fn new(owner: &DOM) -> Self {
        Self::with_components(owner, StyleComponents::default())
    }

    /// Supply the font computations used by this document and its successors.
    /// Omitting measurement leaves the UA date/time editor's intrinsic size
    /// unset. Use the default components for a rendered browser.
    pub fn assemble(owner: &DOM, fonts: font_engine::embedder::StyleFontComponents) -> Self {
        Self::with_components(owner, StyleComponents::new(fonts, Rc::new(StyleInvalidationEngine::default())))
    }

    /// Bind the selected algorithms to fresh document-local state.
    pub fn with_components(owner: &DOM, components: StyleComponents) -> Self {
        let StyleComponents { fonts, invalidation } = components;
        let cssom_document =
            Rc::new(crate::cssom_execution_context::DocumentCSSOMSource::default());
        let declarations = Rc::new(
            crate::resolver::style_resolver::StyleResolverDeclarationCache::new_in(
                cssom_document.clone(),
                owner.GetDocument().MatchedPropertiesAllocator().child("PresentationAttributes"),
            ),
        );
        Self {
            document: owner.GetDocument().RootHandle(),
            detached: false,
            cssom_document,
            selectors: Default::default(),
            invalidation,
            interaction_invalidation: Default::default(),
            diagnostics: vec![],
            active_sheets: Default::default(),
            active_sheet_scopes: Default::default(),
            typed_sheets: Default::default(),
            inline_sheet_contents: HashMap::new(),
            shared_rule_sets: HashMap::new(),
            typed_sheet_source_parses: 0,
            translated_rule_sets: Default::default(),
            translated_forced_media_rule_sets: Default::default(),
            matched_properties_cache: Rc::new(RefCell::new(
                crate::resolver::matched_properties_cache::MatchedPropertiesCache::new_in(
                    owner.GetDocument().MatchedPropertiesAllocator().clone(),
                ),
            )),
            declarations,
            vtt_style_sheets: Default::default(),
            text_link_colors: Default::default(),
            font_feature_values: Default::default(),
            translated_rule_set_environment: None,
            synchronized_style_sheets: None,
            ordinary_signature_sheets_complete: None,
            retained_rule_collections: None,
            retained_resolver_batch: None,
            retained_resolver_rule_sets: None,
            rule_set_input_preparations: Default::default(),
            collect_rules_origin_inputs: Default::default(),
            empty_user_agent_rules: Rc::new(crate::rule_set::RuleSet::new()),
            viewport_dependent_elements: HashSet::new(),
            svg_style_elements: HashSet::new(),
            translated_rule_shadow_stats: Default::default(),
            sheet_revision: None,
            environment: None,
            global_style_inputs: None,
            initial_style: None,
            matches: Default::default(),
            custom_properties: Default::default(),
            sheet_dependencies: vec![],
            shared_selector_dependencies: HashMap::new(),
            style_selectors: HashMap::new(),
            rule_candidate_index: None,
            media_query_cache: HashMap::new(),
            container_states: HashMap::new(),
            container_dependencies: Default::default(),
            property_registry: Default::default(),
            color_scheme_settings: Default::default(),
            font_selector: crate::css_font_selector::CSSFontSelector::new(fonts),
            css_animations: Default::default(),
            menu_list_native_theme_metrics: None,
            system_colors: Default::default(),
            media_values: Rc::new(MediaValuesCachedData::default()),
            user_agent_style_sheets: None,
        }
    }

    /// StyleEngine::ClearResolvers/DidDetach, style_engine.cc:1041-1081.
    /// Release this Document's retained resolver state in place. DOM's CSSOM
    /// sheets and script property registrations still belong to the detached
    /// Document; this operation never mutates those original owners.
    pub(crate) fn DidDetach(&mut self) {
        if self.detached {
            return;
        }
        // ClearResolvers -> StyleResolver::Dispose (style_resolver.cc:651-653).
        // Detached Documents can remain reachable from their Window/CSSOM.
        // `clear()` would keep every HashMap bucket and Vec allocation alive
        // for that retained Document, so replace resolver owners outright.
        self.matched_properties_cache = Default::default();
        self.matches = Default::default();
        self.custom_properties = Default::default();
        self.font_feature_values = Default::default();
        self.active_sheets = Arc::new(Vec::new());
        self.active_sheet_scopes = Arc::new(Vec::new());
        self.typed_sheets = Default::default();
        self.inline_sheet_contents = Default::default();
        self.translated_rule_sets = Default::default();
        self.translated_forced_media_rule_sets = Default::default();
        self.shared_rule_sets = Default::default();
        self.collect_rules_origin_inputs = Default::default();
        self.vtt_style_sheets.Dispose();
        self.vtt_style_sheets = Default::default();
        // CSSGlobalRuleSet::Dispose and the scoped-resolver feature owners.
        self.sheet_dependencies = Default::default();
        self.global_style_inputs = None;
        self.initial_style = None;
        self.shared_selector_dependencies = Default::default();
        self.style_selectors = Default::default();
        self.rule_candidate_index = None;
        self.sheet_revision = None;
        self.selectors = Default::default();
        // No pending invalidation/recalc/rebuild root survives detach.
        self.interaction_invalidation = Default::default();
        self.viewport_dependent_elements = Default::default();
        self.svg_style_elements = Default::default();
        self.container_states = Default::default();
        self.container_dependencies = Default::default();
        self.text_link_colors = Default::default();
        // viewport_resolver_/media_query_evaluator_ and their cached results.
        self.environment = None;
        self.translated_rule_set_environment = None;
        self.InvalidateSynchronizedStyleSheets();
        self.media_query_cache = Default::default();
        self.font_selector.Detach();
        // CSSAnimations::Cancel for every animated element of the Document.
        if let Some(animations) = self.css_animations.first_mut() {
            animations.DidDetach();
        }
        self.cssom_document.DidDetach();
        self.diagnostics = Default::default();
        self.detached = true;
        self.invalidation.DidDetach(self.document);
    }

    pub(crate) fn EnsureAttached(&self) -> Result<(), DocumentStyleError> {
        if self.detached {
            Err(DocumentStyleError::DetachedDocument)
        } else {
            Ok(())
        }
    }

    pub(crate) fn SetMenuListNativeThemeMetrics(
        &mut self,
        metrics: layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics,
    ) {
        self.menu_list_native_theme_metrics = Some(metrics);
    }

    /// Layout/scroll/anchor owners publish the complete state after their update.
    /// Descendant query matches must be revisited even when CSS/DOM are unchanged.
    pub(crate) fn SetContainerState(
        &mut self,
        owner: &mut DOM,
        node: usize,
        state: Option<ContainerState>,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let Some(dependencies) = self.container_dependencies.first_mut() else {
            return Ok(false);
        };
        let changed = self.container_states.get(&node) != state.as_ref();
        if changed {
            if let Some(state) = state {
                self.container_states.insert(node, state);
            } else {
                self.container_states.remove(&node);
            }
            dependencies.invalidated.insert(node);
        }
        Ok(changed)
    }

    /// Replace the completed layout's size observations. Scroll/anchor state
    /// stays owned by its separate publisher; unavailable observations remain
    /// unavailable rather than becoming a negative query result.
    pub(crate) fn SetContainerSizes(
        &mut self,
        owner: &mut DOM,
        sizes: impl IntoIterator<Item = (usize, f64, f64)>,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if !TRACK_CONTAINERS {
            return Ok(false);
        }
        let mut seen = HashSet::new();
        let mut changed = false;
        for (node, width, height) in sizes {
            let Some(computed_style) = owner
                .GetDocument()
                .ResolvedStyleFor(node)
                .and_then(|s| unsafe { s.computed_style_owner.Get().as_ref() })
            else {
                continue;
            };
            seen.insert(node);
            let mut state = self
                .container_states
                .get(&node)
                .cloned()
                .unwrap_or_else(|| {
                    ContainerState::SizeOnly(width, height, computed_style.GetWritingDirection())
                });
            state.width = Some(width);
            state.height = Some(height);
            changed |= self.SetContainerState(owner, node, Some(state))?;
        }
        let Some(dependencies) = self.container_dependencies.first_mut() else {
            return Ok(false);
        };
        let previous = std::mem::replace(&mut dependencies.layout_nodes, seen);
        let removed = previous.difference(&dependencies.layout_nodes).copied().collect::<Vec<_>>();
        for node in removed {
            let state = self
                .container_states
                .get(&node)
                .cloned()
                .and_then(|mut state| {
                    state.width = None;
                    state.height = None;
                    (state.scroll_state_available
                        || state.snapped_state_available
                        || state.anchored_state_available)
                        .then_some(state)
                });
            changed |= self.SetContainerState(owner, node, state)?;
        }
        Ok(changed)
    }

    /// The real page/style-engine owner supplies page color-scheme and
    /// force-dark settings; media owns the preferred scheme.
    pub(crate) fn SetColorSchemeSettings(
        &mut self,
        owner: &mut DOM,
        settings: style_builder::ColorSchemeSettings,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if self.color_scheme_settings != settings {
            self.color_scheme_settings = settings;
            owner.GetDocumentMut().InvalidateAllStyles();
        }
        Ok(())
    }

    /// A typed host API for CSS.registerProperty. The script binding remains
    /// separate; no stylesheet declaration is promoted to a script slot.
    pub(crate) fn RegisterProperty(
        &mut self,
        owner: &mut DOM,
        name: foundation::AtomicString,
        registration: crate::property_registry::PropertyRegistration,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        self.property_registry
            .RegisterProperty(name, registration)
            .map_err(DocumentStyleError::PropertyRegistration)?;
        // StyleEngine::PropertyRegistryChanged (style_engine.cc:3391-3399).
        // A script registration can replace an @property initial even if no
        // matched declaration or stylesheet changed.
        self.matched_properties_cache.borrow_mut().Clear();
        owner.GetDocumentMut().InvalidateAllStyles();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn Diagnostics(&self) -> &[DocumentStyleError] {
        &self.diagnostics
    }

    fn RecordUserActionChange(&mut self, document: &Document, id: u64, pseudo: PseudoType) {
        self.interaction_invalidation.RecordUserActionChange(
            &self.selectors,
            &self.translated_rule_sets,
            document,
            id,
            pseudo,
        );
    }

    /// Publish the immutable interaction snapshot used by selector matching.
    /// Interaction owns transitions; the document retains matching dependency
    /// flags and schedules the corresponding local and relational invalidation.
    pub(crate) fn SetUserInteractionState(
        &mut self,
        owner: &mut DOM,
        state: UserInteractionState,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let previous = self.selectors.borrow().interaction;
        if previous == state {
            return Ok(false);
        }
        if previous.hover_element != state.hover_element
            || previous.active_element != state.active_element
        {
            owner
                .GetDocumentMut()
                .SetUserActionTargets(state.hover_element, state.active_element);
        }
        self.selectors.borrow_mut().interaction = state;
        self.interaction_invalidation.nodes.extend(
            [previous.focused_element, state.focused_element]
                .into_iter()
                .flatten()
                .map(dom::Element::Id),
        );
        // Element::PseudoStateChanged schedules selector invalidation; it does
        // not force every ComputedStyle in the document to be rebuilt. Reuse
        // the retained rule matcher below, including its incomplete-signature
        // fallback, to decide which elements actually require recalc.
        for (old, new, pseudo) in [
            (
                previous.focused_element,
                state.focused_element,
                PseudoType::kPseudoFocus,
            ),
            (
                previous.focus_visible_element,
                state.focus_visible_element,
                PseudoType::kPseudoFocusVisible,
            ),
            (
                previous.multi_select_focused_option,
                state.multi_select_focused_option,
                PseudoType::kPseudoMultiSelectFocus,
            ),
        ] {
            if old != new {
                for id in [old, new].into_iter().flatten().map(dom::Element::Id) {
                    self.RecordUserActionChange(owner.GetDocument(), id, pseudo);
                    if pseudo == PseudoType::kPseudoFocus {
                        for related in [
                            PseudoType::kPseudoFocusVisible,
                            PseudoType::kPseudoSpatialNavigationFocus,
                            PseudoType::kPseudoActiveOption,
                        ] {
                            self.RecordUserActionChange(owner.GetDocument(), id, related);
                        }
                    }
                }
            }
        }
        // Element::SetHasFocusWithinUpToAncestor supplies canonical per-element
        // UserAction mutations. Never reconstruct that chain with a full walk.
        Ok(true)
    }

    /// Original FrameSelection/FocusController state crosses as two booleans;
    /// SelectorChecker reads these values from its retained environment owner.
    pub(crate) fn SetPageFocusState(
        &mut self,
        owner: &DOM,
        frame_focused_and_active: bool,
        page_is_active: bool,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let changed = {
            let mut selectors = self.selectors.borrow_mut();
            let changed = selectors.frame_focused_and_active != frame_focused_and_active
                || selectors.page_is_active != page_is_active;
            selectors.frame_focused_and_active = frame_focused_and_active;
            selectors.page_is_active = page_is_active;
            changed
        };
        if changed {
            for node in owner.GetDocument().FocusedUserActionElements() {
                let id = owner.GetDocument().Node(node).Id();
                self.RecordUserActionChange(owner.GetDocument(), id, PseudoType::kPseudoFocus);
                self.RecordUserActionChange(
                    owner.GetDocument(),
                    id,
                    PseudoType::kPseudoFocusVisible,
                );
            }
        }
        Ok(changed)
    }

    #[cfg(test)]
    pub(crate) fn TypedSheetOwnershipStats(&self) -> (usize, usize) {
        (self.typed_sheets.len(), self.typed_sheet_source_parses)
    }

    #[cfg(test)]
    pub(crate) fn TranslatedRuleShadowStats(&self) -> TranslatedRuleShadowStats {
        self.translated_rule_shadow_stats
    }

    /// Update with explicit media values and UA sheets (crate tests and the
    /// hidden `testing` door; production goes through `Update`).
    pub(crate) fn UpdateWith<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        self.UpdateWithEnvironment(owner, media, ua, None)
    }

    pub(crate) fn UpdateWithEnvironment<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        self.UpdateForStyleRequest(
            owner.GetDocumentMut(),
            media,
            ua.into(),
            environment_variables,
            None,
        )
    }

    /// Element::EnsureComputedStyle: after normal style update, resolve only the
    /// missing flat-tree ancestor chain of a script-query target. Ensured styles
    /// are query caches, not layout styles, and are invalidated by normal recalc.
    pub(crate) fn EnsureComputedStyle<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        node: usize,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        let document = owner.GetDocumentMut();
        if document.RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if !ConnectedElement(document, node) || document.ResolvedStyleFor(node).is_some() {
            return Ok(());
        }
        let mut top = node;
        while let Some(parent) = FlatTreeStyleParentElement(document, top) {
            if document.ResolvedStyleFor(parent).is_some() {
                break;
            }
            top = parent;
        }
        if FlatTreeStyleParentElement(document, top).is_none()
            && document.Node(top).Parent() != Some(document.Root())
        {
            return Ok(());
        }
        // Like Blink, callers first update the document's normal lifecycle.
        // Detached mutations may leave DOM facts pending without dirtying the
        // active style tree; the embedding need not schedule a lifecycle for them.
        debug_assert!(!document.StyleState().all_dirty);
        self.UpdateForStyleRequest(document, media, ua.into(), None, Some(node))?;
        Ok(())
    }
}

/// CSSStyleSheet::DidMutate -> StyleEngine::UpdateActiveStyle: the sheets
/// CSSOM rule edits changed in place (`cssom_rules`' live StyleSheetContents)
/// are committed once, here, before the active sheets and their RuleSets are
/// read, however many edits script made since the last update.
fn CommitCSSOMEdits(document: &mut DOM) {
    if !CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) {
        return;
    }
    let document = document.GetDocumentMut();
    if document.HasPendingCSSOMEdits() {
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.CommitCSSOMEdits");
        let mut committed = 0;
        document.CommitCSSOMEdits(|sheet| {
            committed += 1;
            crate::cssom_rules::MaterializeLiveEdits(sheet)
        });
        trace.set("sheets", committed as f64);
    }
}