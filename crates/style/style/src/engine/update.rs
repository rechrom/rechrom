// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine inputs: `Apply(StyleMutation)` for every
//! outside input, the `Update` / `UpdateForElement` lifecycle entries and the
//! borrowed `Query` read view. The Set* inputs behind `Apply` stay crate-private.
#![allow(non_snake_case)]
use super::*;

impl DocumentStyleEngine {
    #[cfg(feature = "inspector")]
    fn EditDeclarations(
        document: &mut DOM,
        sheet_id: u64,
        range: [u32; 4],
        text: &str,
    ) -> Result<(usize, usize), &'static str> {
        let tree = document.GetDocumentMut();
        let root = tree.Root();
        let (position, sheet) = tree.StyleSheetsForNodeMut(root)
            .iter_mut()
            .enumerate()
            .find(|(_, sheet)| sheet.Identity() == sheet_id)
            .ok_or("Unknown style sheet")?;
        let index = crate::queries::InspectorDeclarationIndex(sheet, range)?;
        let edit = crate::cssom_rules::SetDeclarations(sheet, &[index as u32], text)
            .map_err(|_| "Could not edit declarations")?;
        if edit.changed {
            tree.MarkCSSOMEditsPending();
        }
        Ok((position, index))
    }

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
            #[cfg(feature = "inspector")]
            StyleMutation::InspectorDeclarations { sheet_id, range, text, result } => {
                *result = Self::EditDeclarations(document, sheet_id, range, text);
                if result.is_err() {
                    return LifecycleInvalidation::NONE;
                }
                LifecycleInvalidation {
                    style: true,
                    active_style_sheets: true,
                    ..LifecycleInvalidation::NONE
                }
            }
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
                let system_colors = ::resolver::layout_theme::SystemColorContext {
                    native_system_colors: facts.native_system_colors,
                };
                if self.system_colors != system_colors {
                    self.system_colors = system_colors;
                    self.resolver_state.InvalidateMatchedPropertiesCache();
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
                self.resolver_state.InvalidateMatchedPropertiesCache();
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
            self.resolver_state.InvalidateMatchedPropertiesCache();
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

    // The document attaches its FontCache once, independently of the
    // measurement and metrics services shared across document replacements.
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
            .map(animations::CSSAnimations::TakePendingUpdate)
            .unwrap_or_default()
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
        self.resolver_state.InvalidateMatchedPropertiesCache();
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
            self.rule_set_cache.ActiveRules(),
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
        self.interaction_invalidation
            .RecordFocusChange(previous.focused_element, state.focused_element);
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
        let request = ::resolver::style_resolver::ViewportStyleRequest::new(
            document_owner,
            media,
            self.color_scheme_settings,
        );
        // Blink style_resolver.cc:3698-3701, computed_style.cc:3128-3136.
        // Propagating the document's writing mode can change the viewport
        // font's orientation before Layout has installed its own selector.
        let resolve = || self.resolver.ResolveViewportStyle(request);
        let propagated = if let Some(fonts) = self.font_selector.FontEngine() {
            fonts.with_mut(|engine| {
                // The exclusive engine borrow outlives the nested selector
                // scope, including an unwind through the supplied resolver.
                let _selector = unsafe {
                    font_engine::description::FontSelectorScope::new(std::ptr::NonNull::from(engine))
                };
                resolve()
            })
        } else {
            resolve()
        };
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
        let mut context = StyleInvalidationContext::new(StyleInvalidationRequest {
            document,
            active: &active.invalidation,
            ensure_target,
            sheets: InvalidationRuleSets {
                previous_sheets: &self.active_sheets,
                previous_scopes: &self.active_sheet_scopes,
                active_sheets,
                active_sheet_scopes,
                rules: self.rule_set_cache.ActiveRules(),
                typed_sheets: &self.typed_sheets,
            },
            selectors: &self.selectors,
            matching: self.matching.as_ref(),
            interaction: &mut self.interaction_invalidation,
            matches: &mut self.matches,
            viewport_dependent_elements: &mut self.viewport_dependent_elements,
            container_dependencies: &mut self.container_dependencies,
        });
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
            if active.invalidation.environment_changed {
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
                self.UpdatePendingCSSAnimations(document_owner, media, environment_variables);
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
        if active.invalidation.environment_changed {
            self.environment = Some((media.clone(), active.compatibility_mode));
        }
        self.sheet_dependencies = active.sheet_dependencies;
        if ensure_target.is_none() {
            // PostStyleUpdateScope: the marked elements' CSSAnimationUpdates
            // against the committed styles and active @keyframes rules.
            self.UpdatePendingCSSAnimations(document_owner, media, environment_variables);
        }
        Ok(impact)
    }

}
