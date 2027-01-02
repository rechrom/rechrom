// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Frame inputs and the shared style recalculation path.
#![allow(non_snake_case)]
use super::*;

impl DocumentStyleEngine {
    /// The style half of Blink's Document::UpdateStyleAndLayoutTree
    /// (document.cc:2630-2670) -> StyleEngine::UpdateActiveStyle / RecalcStyle
    /// (style_engine.cc:829-836, 4073-4100). Reads the media values, metrics and theme from
    /// the environment and selects its own CSSDefaultStyleSheets for the Document.
    /// `Err(DocumentStyleError::FontPending)` asks the caller to complete the
    /// announced font loads and retry the pass.
    pub(crate) fn RecalcStyleForDocument(
        &mut self,
        document: &mut StyleDocument,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError> {
        let dirty = self.ReadEnvironment(document)?;
        CommitCSSOMEdits(document);
        self.ConsumeFontsNeedUpdate(document);
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(document, media.theme.mobile_media_controls);
        let impact = self.UpdateForStyleRequest(document, &media, sheets.into(), None, None)?;
        self.inputs.ClearDirty(dirty);
        Ok(impact)
    }

    /// cpp: style_engine.cc:1373-1386 StyleEngine::FontsNeedUpdate's
    /// resolver_->InvalidateMatchedPropertiesCache() for a FontFaceCache
    /// change the Document recorded (DOM::FontsNeedUpdate, which already
    /// marked the font-metric styles): cached entries hold font-relative
    /// lengths resolved against the old fonts.
    fn ConsumeFontsNeedUpdate(&mut self, document: &mut StyleDocument) {
        if document.GetDirtyTraverser().TakeFontUpdate() {
            self.resolver_state.InvalidateMatchedPropertiesCache();
        }
    }

    /// cpp: element.cc:10249-10346 Element::EnsureComputedStyle /
    /// Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954): after the normal
    /// lifecycle, resolve only the missing flat-tree ancestor chain of a
    /// script-query target.
    pub fn EnsureElementStyle(
        &mut self,
        document: &mut StyleDocument,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError> {
        let Some(node) = element.StyleIndex(document) else {
            return Ok(());
        };
        CommitCSSOMEdits(document);
        self.ConsumeFontsNeedUpdate(document);
        let media = self.media_values.clone();
        let user_agent = self.UserAgentStyleSheets();
        let sheets = user_agent.ForDocument(document, media.theme.mobile_media_controls);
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
    pub(super) fn AttachFontEngine(&mut self, font_engine: font_engine::FontEngineHandle) {
        self.font_selector.Attach(font_engine);
    }

    /// Whether the last Update consumed a provisional font metric (a
    /// font-relative unit or a measured text width whose face was not yet
    /// admitted), cleared. After the caller completed the recorded queries
    /// (`FontEngine::CompleteSystemQueries`) and they changed the fonts, it
    /// invalidates font-metric styles and runs Update again (Blink's
    /// CSSFontSelector::FontsNeedUpdate -> StyleEngine::FontsNeedUpdate).
    pub(super) fn TakeFontMetricsPending(&mut self) -> bool {
        self.font_selector.TakeMetricsPending()
    }

    /// CSSAnimations::MaybeApplyPendingUpdate's input
    /// (core/animation/css/css_animations.cc), run from
    /// PostStyleUpdateScope::ApplyAnimations after the style update: the
    /// per-element CSSAnimationUpdates Update computed at element recalc,
    /// taken. The caller hands them to the Document's AnimationEngine
    /// (`animation::AnimationMutation::ApplyCSSAnimationUpdate`). Empty when no
    /// element's animation list or @keyframes rule changed.
    pub(super) fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate {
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
        owner: &StyleDocument,
        node: usize,
        state: Option<ContainerState>,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.Query(owner.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        Ok(self.UpdateContainerState(node, state))
    }

    fn UpdateContainerState(&mut self, node: usize, state: Option<ContainerState>) -> bool {
        let Some(dependencies) = self.container_dependencies.first_mut() else {
            return false;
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
        changed
    }

    /// Replace the completed layout's size observations. Scroll/anchor state
    /// stays owned by its separate publisher; unavailable observations remain
    /// unavailable rather than becoming a negative query result.
    pub(crate) fn SetContainerSizes(
        &mut self,
        owner: &StyleDocument,
        sizes: impl IntoIterator<Item = (usize, f64, f64)>,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.Query(owner.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if !TRACK_CONTAINERS {
            return Ok(false);
        }
        let mut seen = HashSet::new();
        let mut changed = false;
        for (node, width, height) in sizes {
            let Some(computed_style) = owner
                .Query(node).style
                .and_then(|s| unsafe { s.computed_style_owner.Get().as_ref() })
            else {
                continue;
            };
            seen.insert(node);
            let previous = self.container_states.get(&node);
            if previous.is_some_and(|state| state.width == Some(width) && state.height == Some(height)) {
                continue;
            }
            let mut state = previous.cloned().unwrap_or_else(|| {
                ContainerState::SizeOnly(width, height, computed_style.GetWritingDirection())
            });
            state.width = Some(width);
            state.height = Some(height);
            changed |= self.UpdateContainerState(node, Some(state));
        }
        let Some(dependencies) = self.container_dependencies.first_mut() else {
            return Ok(false);
        };
        let previous = std::mem::take(&mut dependencies.layout_nodes);
        for &node in previous.difference(&seen) {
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
            changed |= self.UpdateContainerState(node, state);
        }
        if let Some(dependencies) = self.container_dependencies.first_mut() {
            dependencies.layout_nodes = seen;
        }
        Ok(changed)
    }

    /// The real page/style-engine owner supplies page color-scheme and
    /// force-dark settings; media owns the preferred scheme.
    pub(crate) fn SetColorSchemeSettings(
        &mut self,
        owner: &mut StyleDocument,
        settings: style_builder::ColorSchemeSettings,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.Query(owner.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if self.color_scheme_settings != settings {
            self.color_scheme_settings = settings;
            owner.InvalidateStyle(StyleInvalidationScope::All);
        }
        Ok(())
    }

    /// A typed host API for CSS.registerProperty. The script binding remains
    /// separate; no stylesheet declaration is promoted to a script slot.
    pub(crate) fn RegisterProperty(
        &mut self,
        owner: &mut StyleDocument,
        name: foundation::AtomicString,
        registration: crate::property_registry::PropertyRegistration,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.Query(owner.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        self.property_registry
            .RegisterProperty(name, registration)
            .map_err(DocumentStyleError::PropertyRegistration)?;
        // StyleEngine::PropertyRegistryChanged (style_engine.cc:3391-3399).
        // A script registration can replace an @property initial even if no
        // matched declaration or stylesheet changed.
        self.resolver_state.InvalidateMatchedPropertiesCache();
        owner.InvalidateStyle(StyleInvalidationScope::All);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn Diagnostics(&self) -> &[DocumentStyleError] {
        &self.diagnostics
    }

    fn RecordUserActionChange(&mut self, document: &StyleDocument, id: u64, pseudo: PseudoType) {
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
        owner: &mut StyleDocument,
        state: UserInteractionState,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.Query(owner.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let previous = self.selectors.borrow().interaction;
        if previous == state {
            return Ok(false);
        }
        if previous.hover_element != state.hover_element
            || previous.active_element != state.active_element
        {
            owner.SetUserActionTargets(state.hover_element, state.active_element);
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
                    self.RecordUserActionChange(owner, id, pseudo);
                    if pseudo == PseudoType::kPseudoFocus {
                        for related in [
                            PseudoType::kPseudoFocusVisible,
                            PseudoType::kPseudoSpatialNavigationFocus,
                            PseudoType::kPseudoActiveOption,
                        ] {
                            self.RecordUserActionChange(owner, id, related);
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
        owner: &StyleDocument,
        frame_focused_and_active: bool,
        page_is_active: bool,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.Query(owner.Root()).DocumentInfo().handle != self.document {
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
            for node in owner.Traverse(owner.Root(), StyleRelation::FocusedElements).Iter() {
                let id = owner.Query(node).node.Id();
                self.RecordUserActionChange(owner, id, PseudoType::kPseudoFocus);
                self.RecordUserActionChange(
                    owner,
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
    /// hidden `testing` door; production uses the active UA sheets).
    pub(crate) fn UpdateWith<'a>(
        &mut self,
        owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        self.UpdateWithEnvironment(owner, media, ua, None)
    }

    pub(crate) fn UpdateWithEnvironment<'a>(
        &mut self,
        owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        let dirty = self.ReadEnvironment(owner)?;
        let impact = self.UpdateForStyleRequest(owner, media, ua.into(), environment_variables, None)?;
        self.inputs.ClearDirty(dirty);
        Ok(impact)
    }

    /// Element::EnsureComputedStyle: after normal style update, resolve only the
    /// missing flat-tree ancestor chain of a script-query target. Ensured styles
    /// are query caches, not layout styles, and are invalidated by normal recalc.
    pub(crate) fn EnsureComputedStyle<'a>(
        &mut self,
        document: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        node: usize,
    ) -> Result<(), DocumentStyleError> {
        self.EnsureAttached()?;
        if document.Query(document.Root()).DocumentInfo().handle != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        if !ConnectedElement(document, node) || document.Query(node).style.is_some() {
            return Ok(());
        }
        let mut top = node;
        while let Some(parent) = FlatTreeStyleParentElement(document, top) {
            if document.Query(parent).style.is_some() {
                break;
            }
            top = parent;
        }
        if FlatTreeStyleParentElement(document, top).is_none()
            && document.Traverse(top, StyleRelation::Parent).First() != Some(document.Root())
        {
            return Ok(());
        }
        // Like Blink, callers first update the document's normal lifecycle.
        // Detached mutations may leave DOM facts pending without dirtying the
        // active style tree; the embedding need not schedule a lifecycle for them.
        debug_assert!(!document.GetDirtyTraverser().GlobalInputsChanged());
        self.UpdateForStyleRequest(document, media, ua.into(), None, Some(node))?;
        Ok(())
    }
}

/// CSSStyleSheet::DidMutate -> StyleEngine::UpdateActiveStyle: the sheets
/// CSSOM rule edits changed in place (`cssom_rules`' live StyleSheetContents)
/// are committed once, here, before the active sheets and their RuleSets are
/// read, however many edits script made since the last update.
fn CommitCSSOMEdits(document: &mut StyleDocument) {
    if !CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) {
        return;
    }
    if document.StyleSheets().HasPendingEdits() {
        let mut trace = browser_tracing::span("style_rules", "StyleEngine.CommitCSSOMEdits");
        let mut committed = 0;
        document.SetStyleSheet(StyleSheetUpdate::LiveEdits(&mut |sheet| {
            committed += 1;
            crate::cssom_rules::MaterializeLiveEdits(sheet)
        }));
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
        document_owner: &mut StyleDocument,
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
        document_owner.SetComputedStyle(document_owner.Root(), ComputedStyleChange::Viewport(propagated));
    }

    /// cpp: style_engine.cc:4195-4238 StyleEngine::UpdateStyleAndLayoutTree (from
    /// Document::UpdateStyleAndLayoutTree): UpdateActiveStyle, InvalidateStyle,
    /// then RecalcStyle, whose end hands the reattach roots to Layout
    /// (RebuildLayoutTree). The new active-sheet owners are committed once the
    /// recalc succeeded.
    pub(super) fn UpdateForStyleRequest(
        &mut self,
        document_owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: UserAgentStyleSheetInput<'_>,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        ensure_target: Option<usize>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        let mut update_trace = browser_tracing::span("style", "StyleEngine.Update");
        let (active, invalidation_trace, global_invalidation) =
            self.UpdateActiveStyle(document_owner, media, ua, environment_variables)?;
        let document = &*document_owner;
        // An ensured script read only visits the missing chain. It cannot
        // consume a pending document-wide invalidation.
        let revision = ensure_target.is_none().then(|| document.GetDirtyTraverser().Revision());
        let active_sheets = &active.active_sheets;
        let active_sheet_scopes = &active.active_sheet_scopes;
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
        if invalidation.root.is_empty() {
            if let Some(dependencies) = self.container_dependencies.first_mut() {
                dependencies.invalidated.clear();
            }
            self.interaction_invalidation.clear();
            let rule_sets_built = active.rule_sets_built;
            self.CommitActiveStyle(active, media);
            self.UpdateViewportStyle(document_owner, media);
            self.last_stats = StyleUpdateStats { rule_sets_built, ..Default::default() };
            if let Some(revision) = revision {
                document_owner.ClearDirty(document_owner.Root(), DirtyType::StyleChanges(revision));
            }
            if ensure_target.is_none() {
                // No element recalc, but the active @keyframes rules or the
                // animated elements' connection may have changed.
                self.UpdatePendingCSSAnimations(document_owner, media, environment_variables);
            }
            return Ok(StyleUpdateImpact::default());
        }
        let impact = self.RecalcElements(
            document_owner,
            media,
            environment_variables,
            ensure_target,
            &active,
            &invalidation,
            invalidation_trace,
            &mut update_trace,
        ).inspect_err(|_| invalidation.root.Abort(document_owner))?;
        self.CommitActiveStyle(active, media);
        if let Some(revision) = revision {
            document_owner.ClearDirty(document_owner.Root(), DirtyType::StyleChanges(revision));
        }
        if ensure_target.is_none() {
            // PostStyleUpdateScope: the marked elements' CSSAnimationUpdates
            // against the committed styles and active @keyframes rules.
            self.UpdatePendingCSSAnimations(document_owner, media, environment_variables);
        }
        Ok(impact)
    }

}
