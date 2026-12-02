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
            // cpp: style_engine.cc StyleEngine::MediaQueryAffectingValueChanged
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
            // The metrics owner is live: the font owner reports metric changes
            // through its own invalidation, as CSSFontSelector::FontsNeedUpdate
            // does. Installing the owner dirties nothing.
            StyleMutation::FontMetricsChanged(resolver) => {
                self.SetFontMetricsResolver(resolver);
                LifecycleInvalidation::NONE
            }
            // cpp: style_engine.cc StyleEngine::PlatformColorsChanged ->
            // MarkAllElementsForStyleRecalc: a theme change restyles everything.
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
            StyleMutation::Detach => {
                self.DidDetach();
                LifecycleInvalidation::NONE
            }
        }
    }

    /// The style half of Blink's Document::UpdateStyleAndLayoutTree
    /// (document.cc) -> StyleEngine::UpdateActiveStyle / RecalcStyle
    /// (style_engine.cc). Reads the media values, metrics and theme stored by
    /// `Apply` and selects its own CSSDefaultStyleSheets for the Document.
    /// `Err(DocumentStyleError::FontPending)` asks the caller to complete the
    /// announced font loads and run Update again.
    pub fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError> {
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(document.GetDocument());
        self.UpdateForStyleRequest(document.GetDocumentMut(), &media, sheets.into(), None, None)
    }

    /// cpp: element.cc Element::EnsureComputedStyle /
    /// Document::UpdateStyleAndLayoutTreeForElement: after the normal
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
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(document.GetDocument());
        self.EnsureComputedStyle(document, &media, sheets, node)
    }

    /// The read door: a borrowed view over this live owner.
    pub fn Query(&self) -> crate::queries::StyleQuery<'_> {
        StyleQuery { engine: self }
    }

    /// cpp: css_default_style_sheets.cc CSSDefaultStyleSheets::Instance():
    /// the default sheets are created on first use and shared afterwards.
    fn UserAgentStyleSheets(&mut self) -> Rc<crate::user_agent_style_sheets::UserAgentStyleSheets> {
        self.user_agent_style_sheets
            .get_or_insert_with(|| {
                Rc::new(crate::user_agent_style_sheets::UserAgentStyleSheets::new())
            })
            .clone()
    }

    // StyleEngine.cc:591-597. The client preserves weak membership of the
    // original TextTrack and borrows its current compiled CSSStyleSheet owners.
    #[allow(dead_code)]
    pub(crate) fn AddTextTrackOwner(
        &mut self,
        id: usize,
        owner: Rc<dyn crate::vtt_style::TextTrackStyleOwner>,
    ) {
        self.text_track_owners.insert(id, owner);
    }

    #[allow(dead_code)]
    pub(crate) fn RemoveTextTrackOwner(&mut self, id: usize) {
        self.text_track_owners.remove(&id);
    }

    pub fn new(owner: &DOM) -> Self {
        let cssom_document =
            Rc::new(crate::cssom_execution_context::DocumentCSSOMSource::default());
        let declarations = Rc::new(
            crate::resolver::production_style_resolver::ProductionDeclarationCache::new(
                cssom_document.clone(),
            ),
        );
        Self {
            document: owner.GetDocument().RootHandle(),
            detached: false,
            detach_scope: Default::default(),
            cssom_document,
            text_track_owners: HashMap::new(),
            selectors: Default::default(),
            interaction_changed_nodes: HashSet::new(),
            interaction_changed_subtrees: HashSet::new(),
            interaction_changed_pseudos: BTreeSet::new(),
            interaction_invalidation_roots: std::collections::BTreeMap::new(),
            diagnostics: vec![],
            active_sheets: Default::default(),
            active_sheet_scopes: Default::default(),
            typed_sheets: HashMap::new(),
            inline_sheet_contents: HashMap::new(),
            shared_rule_sets: HashMap::new(),
            typed_sheet_source_parses: 0,
            translated_rule_sets: HashMap::new(),
            translated_forced_media_rule_sets: HashMap::new(),
            matched_properties_cache: Default::default(),
            declarations,
            vtt_style_sheets: Default::default(),
            resolver_dependencies: Default::default(),
            font_feature_values: Default::default(),
            translated_rule_set_environment: None,
            synchronized_style_sheets: None,
            ordinary_signature_sheets_complete: None,
            retained_rule_collections: None,
            retained_resolver_batch: None,
            retained_resolver_rule_sets: None,
            empty_user_agent_rules: Rc::new(crate::rule_set::RuleSet::new()),
            viewport_dependent_elements: HashSet::new(),
            container_dependent_elements: HashSet::new(),
            svg_style_elements: HashSet::new(),
            translated_rule_shadow_stats: Default::default(),
            sheet_revision: None,
            environment: None,
            global_style_inputs: None,
            initial_style: None,
            matches: HashMap::new(),
            cascade_values: HashMap::new(),
            custom_properties: HashMap::new(),
            sheet_dependencies: vec![],
            shared_selector_dependencies: HashMap::new(),
            style_selectors: HashMap::new(),
            rule_candidate_index: None,
            media_query_cache: HashMap::new(),
            container_states: HashMap::new(),
            snapped_query_dependencies: Default::default(),
            snapped_query_bound_dependencies: Default::default(),
            snapped_query_snapshots: Default::default(),
            layout_container_nodes: HashSet::new(),
            invalidated_container_nodes: HashSet::new(),
            property_registry: Default::default(),
            registered_container_properties: None,
            color_scheme_settings: Default::default(),
            font_metrics: None,
            menu_list_theme: Default::default(),
            menu_list_native_theme_metrics: None,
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
        self.cascade_values = Default::default();
        self.custom_properties = Default::default();
        self.font_feature_values = Default::default();
        self.active_sheets = Arc::new(Vec::new());
        self.active_sheet_scopes = Arc::new(Vec::new());
        self.typed_sheets = Default::default();
        self.inline_sheet_contents = Default::default();
        self.translated_rule_sets = Default::default();
        self.translated_forced_media_rule_sets = Default::default();
        self.shared_rule_sets = Default::default();
        self.vtt_style_sheets.Dispose();
        self.vtt_style_sheets = Default::default();
        self.text_track_owners = Default::default();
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
        self.interaction_changed_nodes = Default::default();
        self.interaction_changed_subtrees = Default::default();
        self.interaction_changed_pseudos = Default::default();
        self.interaction_invalidation_roots = Default::default();
        self.viewport_dependent_elements = Default::default();
        self.container_dependent_elements = Default::default();
        self.svg_style_elements = Default::default();
        self.container_states = Default::default();
        self.layout_container_nodes = Default::default();
        self.invalidated_container_nodes = Default::default();
        *self.snapped_query_dependencies.borrow_mut() = Default::default();
        self.snapped_query_bound_dependencies = Default::default();
        self.snapped_query_snapshots = Default::default();
        self.resolver_dependencies = Default::default();
        // viewport_resolver_/media_query_evaluator_ and their cached results.
        self.environment = None;
        self.translated_rule_set_environment = None;
        self.InvalidateSynchronizedStyleSheets();
        self.media_query_cache = Default::default();
        self.registered_container_properties = None;
        // This facade retains the metrics input, not CSSFontSelector's
        // FontFaceCache or an EnvironmentVariables parent/child owner.
        self.font_metrics = None;
        self.cssom_document.DidDetach();
        self.detach_scope.Clear();
        self.diagnostics = Default::default();
        self.detached = true;
    }

    #[allow(dead_code)]
    pub(crate) fn BeginDetachLayoutTreeScope(&self) -> crate::StyleDetachScope {
        assert!(
            !self.detached,
            "active detach scope belongs to attached StyleEngine"
        );
        self.detach_scope.Begin()
    }

    #[allow(dead_code)]
    pub(crate) fn DetachedFromParent(
        &self,
        parent: foundation::layout_detach::LayoutDetachedParent,
    ) {
        self.detach_scope.DetachedFromParent(parent);
    }

    pub(crate) fn EnsureAttached(&self) -> Result<(), DocumentStyleError> {
        if self.detached {
            Err(DocumentStyleError::DetachedDocument)
        } else {
            Ok(())
        }
    }

    pub(crate) fn SetFontMetricsResolver(
        &mut self,
        resolver: Rc<dyn production_style_builder::FontMetricsResolver>,
    ) {
        self.font_metrics = Some(resolver);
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
        let changed = self.container_states.get(&node) != state.as_ref();
        if changed {
            if let Some(state) = state {
                self.container_states.insert(node, state);
            } else {
                self.container_states.remove(&node);
            }
            self.invalidated_container_nodes.insert(node);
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
        let removed = self
            .layout_container_nodes
            .difference(&seen)
            .copied()
            .collect::<Vec<_>>();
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
        self.layout_container_nodes = seen;
        Ok(changed)
    }

    /// The document registration owner supplies actual syntax-computed reads.
    #[allow(dead_code)]
    pub(crate) fn SetRegisteredContainerProperties(
        &mut self,
        owner: &mut DOM,
        resolver: Option<Rc<dyn RegisteredContainerPropertyResolver>>,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        self.registered_container_properties = resolver;
        owner.GetDocumentMut().InvalidateAllStyles();
        Ok(())
    }

    /// The real page/style-engine owner supplies page color-scheme and
    /// force-dark settings; media owns the preferred scheme.
    pub(crate) fn SetColorSchemeSettings(
        &mut self,
        owner: &mut DOM,
        settings: production_style_builder::ColorSchemeSettings,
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
        owner.GetDocumentMut().InvalidateAllStyles();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn Diagnostics(&self) -> &[DocumentStyleError] {
        &self.diagnostics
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
        self.interaction_changed_nodes.extend(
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

    /// cpp: custom_scrollbar.cc:136-165; layout_object.cc:4732-4756;
    /// element.cc:11335-11343; StyleRequest's scrollbar constructor.
    ///
    /// Resolves one native scrollbar part through the document's canonical
    /// RuleSets and StyleResolver with the supplied live source-style owner.
    /// This never reads or populates Element's generated-pseudo style cache.
    /// The caller routes the returned owner to that same scrollbar part.
    /// No production caller yet: LayoutScrollbar / CustomScrollbar style
    /// resolution reaches it once custom scrollbars are connected.
    #[allow(dead_code)]
    pub(crate) fn ResolveScrollbarPartStyle(
        &mut self,
        owner: &mut DOM,
        source_node: usize,
        source_style: Persistent<ComputedStyle>,
        part: crate::scrollbar_style::ScrollbarStylePart,
        scrollbar: crate::scrollbar_style::ScrollbarStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let Some(pseudo_id) = part.PseudoId() else {
            return Ok(None);
        };
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(owner.GetDocument());
        self.ResolveUncachedScrollbarStyle(
            owner.GetDocumentMut(),
            &media,
            sheets,
            source_node,
            source_style,
            pseudo_id,
            part,
            Some(scrollbar),
            scrollbar.page_active,
            None,
        )
    }

    /// Source: PaintLayerScrollableArea::UpdateScrollCornerStyle. Corners have
    /// no Scrollbar owner; only :window-inactive consumes the page activity.
    #[allow(dead_code)]
    pub(crate) fn ResolveScrollbarCornerStyle(
        &mut self,
        owner: &mut DOM,
        source_node: usize,
        source_style: Persistent<ComputedStyle>,
        page_active: bool,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(owner.GetDocument());
        self.ResolveUncachedScrollbarStyle(
            owner.GetDocumentMut(),
            &media,
            sheets,
            source_node,
            source_style,
            PseudoId::kPseudoIdScrollbarCorner,
            crate::scrollbar_style::ScrollbarStylePart::kNoPart,
            None,
            page_active,
            None,
        )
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
