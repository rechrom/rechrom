//! The per-frame step: Document::UpdateStyleAndLayout for one frame's
//! Document, the main frame's and every iframe's, the parent first
//! (LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive).
use super::*;
use dom::document_lifecycle::LifecycleState;
use dom::DOMLayoutMutations;
use layout::lifecycle::{DocumentLease, ScrollLayoutUpdate, WithPageStyles};
use layout::mutation::LayoutMutation;
use style::mutation::{StyleChangeSet, StyleFrameUpdate, StyleTreeUpdate};

/// Document::NeedsLayoutTreeUpdate's style half is clean. A pending use
/// instance update is NeedsFullLayoutTreeUpdate's `use_elements_needing_
/// update_` term (document.cc), so UpdateStyleAndLayoutTree runs
/// UpdateUseShadowTreesIfNeeded even when no style is dirty.
pub(super) fn StyleClean(document: &Document) -> bool {
    let pending = document.StyleState();
    document.Lifecycle().GetState() >= LifecycleState::StyleClean
        && !pending.all_dirty
        && pending.changes.is_empty()
        && !document.NeedsSVGUseInstanceUpdate()
}

/// PrePaint can walk `doc`'s resident LayoutView result.
pub(super) fn HasPaintReadyLayoutResult(doc: &DocumentEngines) -> bool {
    doc.Layout()
        .borrow()
        .Fragments()
        .is_some_and(|tree| tree.Root().is_some())
}

impl LocalFrame {
    /// Update only this frame, without visiting its ancestors or children.
    /// Return None if the frame is detached or its owner has no geometry.
    pub(crate) fn UpdateStyleAndLayout(&self, purpose: LayoutUpdateKind) -> Option<bool> {
        let page = self.Page()?;
        let _frame = browser_tracing::timeline::enter(self.state.Identity(), page.MainFrame().state.Identity());
        let mut trace = browser_tracing::span("layout", "Page.UpdateFrameStyleAndLayout");
        let generation = self.generation.get();
        let size_changed = self.UpdateViewSize()?;
        self.UpdateStyle();
        if self.generation.get() != generation {
            return None;
        }
        self.UpdateScrollOffsets();
        let (updated, laid_out) = self.UpdateLayout(purpose, size_changed)?;
        trace.set("cache_hit", (!updated && !laid_out) as u8 as f64);
        if laid_out {
            self.DidPerformLayout();
        }
        self.ClearFocusedElementIfNeeded();
        Some(updated)
    }

    fn DidPerformLayout(&self) {
        let Some(doc) = self.CurrentDocument() else { return };
        // LocalFrameView::PerformPostLayoutTasks (local_frame_view.cc:
        // 1914). Forced layouts count, scroll-only updates do not.
        if let Some(resources) = doc.Resources() {
            resources.UpdateImagePriorities(doc.Layout());
        }
        // PreparedLayoutViewLifecycle::PreparedRevision: a new resident
        // layout result. Publishing a layout-clean result's PrePaint
        // inputs keeps the geometry a measurement already read.
        self.layout_revision.set(self.layout_revision.get().wrapping_add(1));
    }

    /// A synchronous read needs the geometry of the embedding frames,
    /// not the target's siblings (Document::UpdateStyleAndLayout).
    pub(super) fn UpdateStyleAndLayoutForRead(&self) -> io::Result<()> {
        if let Some(parent) = self.Parent() {
            parent.UpdateStyleAndLayoutForRead()?;
        }
        if self.document.borrow().is_none() {
            return Err(io::Error::other("detached frame Document"));
        }
        match self.UpdateStyleAndLayout(LayoutUpdateKind::Layout) {
            // A display:none owner has no geometry. Its document still needs
            // current style (frame_view.cc:282-305, document.cc:3143-3157).
            None => self.UpdateStyle(),
            Some(true) => {
                if let Some(page) = self.Page() {
                    page.ScheduleFrame();
                }
            }
            Some(false) => {}
        }
        Ok(())
    }

    /// Blink LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive
    /// (local_frame_view.cc:3380-3412). Update the parent before taking a
    /// snapshot of its children. Layout can change the set of live frames.
    pub(super) fn UpdateStyleAndLayoutIfNeededRecursive(
        &self,
        purpose: LayoutUpdateKind,
    ) -> io::Result<()> {
        let Some(doc) = self.CurrentDocument() else {
            return Ok(());
        };
        if !doc.document.borrow().GetDocument().IsActive()
            || (!self.IsLocalRoot() && self.ShouldSkipLifecycle(&doc))
        {
            return Ok(());
        }
        if self.UpdateStyleAndLayout(purpose).is_none() || !self.IsCurrentRuntime(&doc) {
            return Ok(());
        }
        // Measurements read the resident LayoutView. Only fragment consumers
        // require publication of the borrowed LayoutPaintOutput.
        let ready = {
            let engine = self.LayoutEngine();
            let layout = engine.borrow();
            match purpose {
                LayoutUpdateKind::Layout => layout.Query().Output().is_some(),
                LayoutUpdateKind::Paint => layout.Fragments().is_some(),
            }
        };
        if !ready {
            return Err(io::Error::other("a laid-out LocalFrameView has no LayoutView result"));
        }
        for child in self.Children() {
            child.UpdateStyleAndLayoutIfNeededRecursive(purpose)?;
        }
        Ok(())
    }

    /// Keep document and print-style borrows scoped to one pass. The image
    /// callbacks below may borrow the document again.
    fn PerformLayout(
        &self,
        purpose: LayoutUpdateKind,
        inputs_current: bool,
    ) -> Option<layout::lifecycle::LayoutUpdateResult> {
        let doc = self.CurrentDocument()?;
        let (result, page_images) = {
            let mut heap_scope = foundation::LayoutHeapScope::new();
            heap_scope.DeferCollection();
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            let mut print_style = self.View().print_params.get()
                .map(|_| doc.Style().borrow_mut());
            let printing = print_style.is_some();
            let mut pages = None;
            if let Some(style) = print_style.as_mut() {
                style.UpdateFrame(StyleFrameUpdate::PrintPageStyles { document, result: &mut pages });
            }
            // Always enter the installed engine. Only Layout knows whether
            // it can reuse the current geometry.
            let run = || self.LayoutEngine().borrow_mut().Layout();
            let mut result = match pages.as_deref() {
                Some(styles) => WithPageStyles(document, styles, run),
                None => {
                    let _lease = DocumentLease::new(document);
                    run()
                }
            };
            if purpose == LayoutUpdateKind::Paint
                && !result.font_pending
                && (!inputs_current || result.updated || result.laid_out)
            {
                result.updated |= self.LayoutEngine().borrow_mut()
                    .UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint;
            }
            // Clean updates reuse the existing page objects and
            // do not resolve a new set of margin styles.
            let images = (result.laid_out && printing).then(|| {
                pages.as_mut().map_or_else(Vec::new, |p| p.TakePageImageSources())
            });
            (result, images)
        };
        if let Some(sources) = page_images {
            doc.document.Apply(document::DocumentInput::PageImageSources(sources));
        }
        Some(result)
    }

    /// CSSSegmentedFontFace::WillUseFontData (css_segmented_font_face.cc:
    /// 146-157). Shaping can first select a web font during this layout.
    fn PollLayoutFonts(&self, doc: &DocumentEngines) -> bool {
        let (Some(resources), Some(current)) = (doc.Resources(), self.CurrentDocument()) else {
            return false;
        };
        let allowance = if self.Loader().HasResourceCompletionAllowance() { usize::MAX } else { 0 };
        resources.PollPendingFontsWithBudget(&mut current.LayoutResourceClient(), allowance) != 0
    }

    /// LocalFrameView::EnqueueScrollEvents for the areas layout clamping and
    /// anchoring moved (UpdateScrollOffset with kClamping / kAnchoring).
    fn EnqueueFrameLayoutScrollEvents(&self, doc: &DocumentEngines) {
        // The same UpdateScrollOffset calls already asked ScrollingCoordinator
        // to write their offsets into the main cc ScrollTree
        // (paint_layer_scrollable_area.cc:478-482); forward them now that
        // the layout which moved the areas returned.
        self.UpdateCompositorScrollOffsets(doc);
        use layout::mutation::ScrollUpdate;
        let mut moved = Vec::new();
        doc.Layout().borrow_mut().UpdateScroll(ScrollUpdate::TakeEvents(&mut moved));
        if !moved.is_empty() {
            doc.document.DidLayoutScroll(&moved);
        }
    }
}

impl DocumentEngines {
    /// Consume scroll updates in order before the document publishes tree work.
    fn SynchronizeFrameLayoutInputs(&self, is_local_root: bool) {
        let trace = browser_tracing::span("layout", "Page.SynchronizeLayoutTree");
        let mut update = self.document.GetUpdate();
        while let Some(scroll) = update.scroll_changed {
            self.ApplyScrollUpdate(scroll, is_local_root);
            update = self.document.GetUpdate();
        }
        self.UpdateLayoutFrameInputs(update.fullscreen_scroll_block_changed);
        if update.tree_changed {
            self.UpdateLayoutTree();
        }
        drop(trace);
        dom::attribute_lifecycle::DrainAttributeLifecycle(&self.document.Handle());
    }

    /// Resource changes can arrive without a DOM edit.
    fn UpdateLayoutFrameInputs(&self, fullscreen_scroll_block_changed: Option<bool>) {
        if let Some(blocks_layout_view_scroll) = fullscreen_scroll_block_changed {
            self.UpdateFrame(LayoutMutation::FullscreenElementChanged {
                blocks_layout_view_scroll,
            });
        }
        self.UpdateFrame(LayoutMutation::FontCatalogChanged);
        if let Some(resources) = self.Resources() {
            self.UpdateFrame(LayoutMutation::ImagesChanged(resources.Images()));
        }
    }

    fn UpdateLayoutTree(&self) {
        let mut layout = self.Layout().borrow_mut();
        let mut owner = self.document.borrow_mut();
        owner.UpdateLayoutTree(&mut *layout, &self.interaction_state.borrow());
        let document = owner.GetDocument();
        // LayoutObject::FirstLineStyleWithoutFallback (layout_object.cc:4497-4548).
        layout.UpdateTree(document, layout::mutation::LayoutTreeUpdate::ResolveFirstLineStyles(
            &mut |request| {
                let mut trace = browser_tracing::span("style", "StyleEngine.StyleForFirstLine");
                let mut result = Ok(None);
                self.Style().borrow_mut().UpdateTree(StyleTreeUpdate::FirstLine {
                    document, request, result: &mut result,
                });
                result.unwrap_or_else(|_| {
                    trace.set("unresolved", 1.0);
                    None
                })
            },
        ));
    }
}

impl LocalFrame {
    /// Document::UpdateStyleAndLayoutTree's style half (document.cc:
    /// 2630-2670) for `frame`'s Document `doc`: `do { UpdateStyle(); } while
    /// (post_style_update_scope.Apply());` (document.cc:2646-2662). A recalc
    /// that consumed a provisional font metric runs again once FontCache
    /// answered (CSSFontSelector::FontsNeedUpdate).
    pub(crate) fn UpdateStyle(&self) {
        let Some(doc) = self.CurrentDocument() else { return };
        if doc.style.is_none() {
            return;
        }
        let Some(page) = self.Page() else { return };
        // Document::NeedsStyleAndLayoutTreeUpdate / UpdateStyle
        // (document.cc:2457,2782). Even a clean tree can have a compositor
        // animation whose document-side value was sampled on an older frame.
        page.UpdateAnimationTimingIfNeeded(self, &doc);
        loop {
            let Some(changes) = self.UpdateStyleOnce(&doc) else { return };
            // PostStyleUpdateScope::Apply (post_style_update_scope.cc:44-56).
            // ApplyAnimations: Blink applies a new animation's first
            // interpolations within the same resolve; here they join the
            // animation cascade through the Document, so the Document is
            // restyled once more. That restyle is an animation style change
            // for the sampled elements (Element::SetNeedsAnimationStyleRecalc,
            // element.cc:7349-7366): it starts and cancels no transition, so
            // the update it leaves is empty and the loop ends.
            if animation::CSS_ANIMATIONS_ENABLED && self.ApplyPendingCSSAnimationUpdate(&doc, changes.animation) {
                continue;
            }
            // Document::RemoveFinishedTopLayerElements drops the closed
            // dialogs and popovers whose `overlay` computed to none; a
            // removal updates style again before the layout tree.
            if doc.document.Update(document::DocumentUpdate::FinishTopLayer) {
                continue;
            }
            return;
        }
    }

    /// One `UpdateStyle()` of UpdateFrameStyle's loop. Returns None when
    /// the Document has nothing to restyle (or no live View), which ends
    /// the loop without PostStyleUpdateScope::Apply.
    fn UpdateStyleOnce(&self, doc: &DocumentEngines) -> Option<StyleChangeSet> {
        // document.cc:2633-2636: a retained, stopped Document has no live
        // View to update after its Window/DocumentLoader is replaced.
        if !doc.document.borrow().GetDocument().IsActive() {
            return None;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ResolveStyles");
        // HTMLInputElement::InitializeTypeInParsing before the first recalc.
        dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
        if let Some(interaction) = doc.Interaction() {
            interaction.Query().RefreshControlValidity(&doc.document.Handle())
                .expect("Page installs native constraint-validation collaborators before Style");
        }
        // Element::PseudoStateChanged; StyleEngine dirties only on change.
        let interaction = *doc.interaction_state.borrow();
        let _ = doc.Style().borrow_mut().UpdateTree(
            StyleTreeUpdate::InteractionStateChanged(interaction),
        );
        if StyleClean(doc.document.borrow().GetDocument()) {
            return None;
        }
        // Document::UpdateStyleAndLayoutTree, after the clean early return.
        use browser_tracing::timeline as tl;
        let mut update = browser_tracing::span("blink,devtools.timeline", "UpdateLayoutTree");
        let before = update.is_recording().then(tl::style_count);
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
        lifecycle.AdvanceTo(LifecycleState::InStyleRecalc);
        let mut changes = StyleChangeSet::default();
        loop {
            doc.document.Apply(document::DocumentInput::PrepareStyle);
            {
                let mut heap_scope = foundation::LayoutHeapScope::new();
                let pass = doc.Style().borrow_mut().RecalcStyle()
                    .unwrap_or_else(|error| panic!("StyleEngine update failed: {error}"));
                changes.Merge(pass);
                heap_scope.DeferCollection();
            }
            if !changes.font_pending {
                // A focused image-map area paints without a LayoutObject.
                if let Some(area) = interaction.focused_element.filter(|area| {
                    let owner = doc.document.borrow();
                    area.Index(owner.GetDocument()).is_some_and(|node| {
                        owner.GetDocument().Node(node).IsHTMLElement("area")
                    })
                }) {
                    let mut heap_scope = foundation::LayoutHeapScope::new();
                    doc.EnsureComputedStyle(area)
                        .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
                    heap_scope.DeferCollection();
                    doc.document.Apply(document::DocumentInput::FocusedArea(area.Id()));
                }
                dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
            }
            let font_completion = self.CompleteSystemFontQueries(doc);
            if changes.font_pending && !font_completion.changed {
                panic!("native custom style has no usable font after completing its source queries");
            }
            if !changes.font_pending && (!font_completion.changed || !changes.font_metrics_pending) {
                break;
            }
            doc.Style().borrow_mut().UpdateFrame(StyleFrameUpdate::FontsNeedUpdate);
        }
        if self.View().print_params.get().is_some() {
            // @page rules can be inserted or removed without invalidating
            // a single element. A clean lifecycle skips this notification.
            doc.Layout().borrow_mut().UpdateFrame(layout::mutation::FrameUpdate::Input(
                doc.document.borrow().GetDocument(),
                LayoutMutation::PageStyleChanged,
            ));
        }
        lifecycle.AdvanceTo(LifecycleState::StyleClean);
        update.set_args(&|| tl::json!({
            "beginData":{"frame":self.state.Identity().to_string()},
            "elementCount":tl::style_count().wrapping_sub(before.unwrap())
        }));
        Some(changes)
    }

    /// CSSAnimations::MaybeApplyPendingUpdate (css_animations.cc) and its
    /// compositor half. Returns whether the animated style changed.
    fn ApplyPendingCSSAnimationUpdate(&self, doc: &DocumentEngines, update: animation::CSSAnimationUpdate) -> bool {
        let Some(page) = self.Page() else { return false };
        if update.IsEmpty() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyCSSAnimationUpdate");
        let output = {
            let mut animations = doc.animation.borrow_mut();
            let output = animations
                .ApplyMutation(animation::AnimationMutation::ApplyCSSAnimationUpdate(update))
                .unwrap_or_else(|_| dom::error::invalid_argument("CSS animation update failed"));
            animations.UpdateCompositorAnimations(&|time| page.compositor_executor.TimeTicks(time));
            output
        };
        let changed = !output.document.is_empty();
        page.ApplyFrameAnimationOutput(self, doc, output);
        changed
    }

    /// FontCache's platform lookups for the misses `doc` recorded, through
    /// the Page's one platform provider.
    fn CompleteSystemFontQueries(&self, doc: &DocumentEngines) -> font_engine::system::FontCompletion {
        let (Some(engine), Some(page)) = (doc.FontEngine(), self.Page()) else {
            return Default::default();
        };
        engine
            .with_mut(|engine| engine.CompleteSystemQueries(&mut **page.system_fonts.borrow_mut()))
            .expect("host font response must match its pending request and version")
    }

    /// LayoutEmbeddedContent::UpdateGeometry -> LocalFrameView::
    /// SetLayoutSizeInternal and MediaQueryAffectingValueChanged(kViewport)
    /// for a child `frame` (the local root's viewport is the host's).
    /// Returns whether the size changed; None while the owner has no
    /// LayoutObject.
    fn UpdateViewSize(&self) -> Option<bool> {
        let doc = self.CurrentDocument()?;
        let page = self.Page()?;
        let Some(owner) = self.state.Owner() else {
            return Some(page.UpdatePageDefinedViewportConstraints(self, &doc));
        };
        // The parent publishes the embedding box before visiting this frame.
        let size = {
            let parent = self.Parent()?.CurrentDocument()?;
            let _lease = LeaseLayoutDocument(&parent.document);
            let layout = parent.Layout().borrow();
            let query = layout.Query();
            query.Output()?.Node(owner.Id())?.EmbeddedChildFrameSize()?
        };
        // LayoutEmbeddedContent::UpdateGeometry (layout_embedded_content.cc:
        // 433-481) supplies a pixel-snapped frame rect. The view keeps those
        // physical pixels. Our Layout input and Window viewport take CSS
        // pixels (LocalDOMWindow::innerHeight/innerWidth, local_dom_window.cc:
        // 1764-1779). The zoom can change even when the snapped rect doesn't.
        let environment = page.FrameEnvironment();
        let zoom = environment.layout_zoom_factor;
        let css_size = layout::values::Size {
            width: f64::from(size.width()) / zoom,
            height: f64::from(size.height()) / zoom,
        };
        let changed = self.View().size.replace(size) != size || self.View().LayoutSize() != css_size;
        if !changed && self.LayoutEngine().borrow().Query().Output().is_some() {
            return Some(false);
        }
        let width = css_size.width.round() as i32;
        let height = css_size.height.round() as i32;
        self.SetLayoutSize(
            css_size,
            Some(layout::values::ViewportGeometry {
                size: layout::values::IntSize { width, height },
                ..Default::default()
            }),
        );
        if let Some(window) = doc.Window() {
            window.ResizeViewport(f64::from(width), f64::from(height), environment.device_pixel_ratio);
        }
        let media = self.MediaFacts(&page);
        let invalidation = doc.Style().borrow_mut().UpdateFrame(
            StyleFrameUpdate::FrameMediaChanged(&media),
        );
        if changed || invalidation.style {
            doc.document.borrow().GetDocument().Lifecycle().ScheduleVisualUpdate();
        }
        Some(changed)
    }

    /// The scroll step of `frame`'s layout: the areas that took an offset
    /// (SetNeedsPaintPropertyUpdate; paint_layer_scrollable_area.cc:
    /// 427-509) refresh only their paint properties on the resident result
    /// (O(scrollers)), and the local root's Paint updates the scroll
    /// translations directly (DirectlyUpdateScrollOffsetTransform), also for
    /// an offset cc already applied.
    fn UpdateScrollOffsets(&self) {
        let Some(doc) = self.CurrentDocument() else { return };
        if !doc.document.HasPendingScrollUpdates() {
            return;
        }
        let Some(page) = self.Page() else { return };
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateFrameScrollOffsets");
        trace.set("pending_scrolls", doc.document.PendingScrollUpdateCount() as f64);
        let document::PendingScrollUpdates { updates: scrollers, compositor_owned } =
            doc.document.TakePendingScrollUpdates();
        let style_impact = doc.document.borrow().GetStyleImpact();
        // The offsets sit on their areas: a layout covers them.
        let relayout = || {
            doc.document.borrow_mut().InvalidateLayoutGeometry();
            doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        };
        if page.paint.is_none() || style_impact.layout || style_impact.reattach || !HasPaintReadyLayoutResult(&doc) {
            return relayout();
        }
        // CullRect::HasScrolledEnough (cull_rect_updater.cc) per scroller.
        let admission = {
            let owner = doc.document.borrow();
            page.PaintEngine().borrow().ScrollCullRectAdmission(
                &*doc.Layout().borrow(),
                owner.GetDocument(),
                &scrollers,
            )
        };
        let Some(admission) = admission.filter(|admission| admission.all_resident) else {
            return relayout();
        };
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
        lifecycle.AdvanceTo(LifecycleState::InPerformLayout);
        let scroll = {
            let mut heap_scope = foundation::LayoutHeapScope::new();
            heap_scope.DeferCollection();
            let owner = doc.document.borrow();
            use layout::lifecycle::{ScrollLayoutFallback, ScrollLayoutResult};
            let mut result = ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
            doc.Layout().borrow_mut().UpdateFrame(layout::mutation::FrameUpdate::ScrollPaint {
                document: owner.GetDocument(),
                offset_only: true,
                refresh_cull_rect: admission.refresh_cull_rect,
                result: &mut result,
            });
            result
        };
        lifecycle.AdvanceTo(LifecycleState::AfterPerformLayout);
        lifecycle.AdvanceTo(LifecycleState::LayoutClean);
        trace.set("scroll_layout_fallback", scroll.FallbackTraceValue());
        let Some(update) = scroll.update else {
            return relayout();
        };
        if update != ScrollLayoutUpdate::RetainedGeometry {
            // A cull-rect refresh: Paint re-records what the new rect admits.
            if style_impact.IsEmpty() {
                doc.document.borrow_mut().InvalidatePaint();
            }
            return;
        }
        // Only the local root's PaintArtifactCompositor updates scroll
        // translations directly; otherwise the update's PrePaint visits them.
        if !self.IsLocalRoot() || !style_impact.IsEmpty() || !StyleClean(doc.document.borrow().GetDocument()) {
            return;
        }
        // An offset cc already applied (`compositor_owned`) still updates the
        // main thread's ScrollTranslation: PaintLayerScrollableArea::
        // UpdateScrollOffset marks the paint properties for every scroll
        // type (paint_layer_scrollable_area.cc:447-449), and main-thread
        // readers of the property trees (hit testing, GeometryMapper) see
        // the new offset only after PrePaint applied it. A composited scroll
        // invalidates no paint, so Paint updates only those translations
        // (DirectlyUpdateScrollOffsetTransform); a main-thread offset may
        // need the retained-coverage repaint proof.
        let mutation = if compositor_owned {
            paint::PaintMutation::CompositorScrollOffsetChanged { scrollers }
        } else {
            paint::PaintMutation::ScrollOffsetChanged
        };
        let _consumed_by_paint = page.ApplyPaintMutation(mutation);
    }

    /// Page knows whether it has sent all inputs. Only Layout knows
    /// whether the resident geometry needs a pass.
    fn FrameInputsCurrent(&self, doc: &DocumentEngines, purpose: LayoutUpdateKind) -> bool {
        let owner = doc.document.borrow();
        let document = owner.GetDocument();
        if document.Lifecycle().GetState() < LifecycleState::LayoutClean
            || document.HasPendingGeometryInputs()
        {
            return false;
        }
        match purpose {
            LayoutUpdateKind::Layout => true,
            LayoutUpdateKind::Paint => {
                owner.GetStyleImpact().IsEmpty() && HasPaintReadyLayoutResult(doc)
            }
        }
    }

    // cpp: local_frame_view.cc LocalFrameView::UpdateLayout; style_engine.cc:
    // 3865-3950, container_query_evaluator.cc:369-385. The layout-tree
    // stage, then Layout to `purpose`; style and layout repeat until the
    // container sizes are unchanged. Returns whether layout advanced.
    /// Returns (updated, laid_out): whether the resident result advanced
    /// toward `purpose`, and whether LocalFrameView::UpdateLayout ran.
    fn UpdateLayout(
        &self,
        purpose: LayoutUpdateKind,
        size_changed: bool,
    ) -> Option<(bool, bool)> {
        let current = self.CurrentDocument()?;
        let doc = &current;
        // A custom scrollbar hovered, pressed or enabled since the last
        // layout (CustomScrollbar::SetHoveredPart / SetPressedPart /
        // SetEnabled -> UpdateScrollbarPart, custom_scrollbar.cc:86-135)
        // resolves its part styles now; a thickness change makes the
        // resident result stale, a style change only repaints.
        if self.UpdateCustomScrollbarStyles(doc) {
            doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        }
        let mut inputs_current = !size_changed
            && (self.FrameInputsCurrent(doc, purpose)
                || (purpose == LayoutUpdateKind::Paint && self.UpdateAnimatedPaintInputs(doc)));
        let mut observed_container_sizes = HashSet::new();
        let mut print_viewport_adjusted = false;
        let mut updated = false;
        let mut laid_out = false;
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        loop {
            // A layout lifecycle counts only when Layout performed work:
            // LocalFrameView::UpdateLayout runs only while NeedsLayout();
            // a pass that found nothing dirty is Blink's skipped layout, and
            // publishing a layout-clean result's PrePaint inputs (after a
            // Document::UpdateStyleAndLayout measurement) is not a layout.
            #[cfg(test)]
            let mut pass_updated = false;
            loop {
                if !self.IsCurrentRuntime(&current) { return None; }
                if !inputs_current {
                    lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
                    doc.SynchronizeFrameLayoutInputs(self.IsLocalRoot());
                    if !self.IsCurrentRuntime(&current) { return None; }
                    lifecycle.AdvanceTo(LifecycleState::InPerformLayout);
                }
                let Some((changed, did_layout)) = self.LayoutUntilStable(doc, purpose, inputs_current) else {
                    return Some((false, false));
                };
                inputs_current = false;
                updated |= changed;
                laid_out |= did_layout;
                #[cfg(test)]
                {
                    pass_updated |= did_layout;
                }
                lifecycle.AdvanceTo(LifecycleState::AfterPerformLayout);
                lifecycle.AdvanceTo(LifecycleState::LayoutClean);
                self.DidLayout();
                if !self.PollLayoutFonts(doc) {
                    break;
                }
                doc.UpdateFrame(LayoutMutation::InvalidateLayoutForFontUpdates);
            }
            #[cfg(test)]
            if pass_updated {
                doc.full_layout_lifecycles
                    .set(doc.full_layout_lifecycles.get() + 1);
            }
            // ForceLayoutForPagination corrects the initial estimate once,
            // after the first page's name and content size are known.
            if !print_viewport_adjusted && self.UpdatePrintViewport(doc) {
                print_viewport_adjusted = true;
                self.UpdateStyle();
                continue;
            }
            if laid_out {
                // LocalFrameView::PerformPostLayoutTasks (local_frame_view.cc:
                // 1921-1925), run by UpdateLayout after a layout that did work
                // (local_frame_view.cc:3517-3523), forced layouts included:
                // the local root's hover state is dirty for the next
                // BeginMainFrame (MouseEventManager::MarkHoverStateDirty).
                if self.Page().is_some_and(|page| page.InteractionEngine().is_some_and(|engine| {
                    engine.MayUpdateHoverWhenContentUnderMouseChanged(page.MainFrame().state.Identity())
                })) {
                    browser_tracing::instant("input", "Page.HoverDirtyAfterLayout", &[]);
                }
                // PaintLayerScrollableArea::UpdateAfterLayout ->
                // UpdateScrollMarkers (paint_layer_scrollable_area.cc:1146):
                // a laid-out scroller's group chooses again at the next
                // post-layout snapshot.
                doc.document.Apply(document::DocumentInput::AfterLayout);
            }
            self.EnqueueFrameLayoutScrollEvents(doc);
            if !doc.Style().borrow().Query().NeedsContainerSizes() {
                return Some((updated, laid_out));
            }
            let sizes = {
                let _document_lease = LeaseLayoutDocument(&doc.document);
                doc.Layout().borrow().Query().ContainerQuerySizes()
            };
            // The cited gap (style_engine.cc:3865): Blink calls
            // UpdateStyleAndLayoutTreeForContainer from layout.
            let mut published = sizes.iter().map(|size| (size.node_id, size.width, size.height));
            let changed = !doc
                .Style()
                .borrow_mut()
                .UpdateTree(
                    StyleTreeUpdate::ContainerSizesChangedForNodes(&mut published),
                )
                .is_empty();
            if !changed {
                return Some((updated, laid_out));
            }
            let signature = sizes
                .iter()
                .map(|size| (size.node_id, size.width.to_bits(), size.height.to_bits()))
                .collect::<Vec<_>>();
            if !observed_container_sizes.insert(signature) {
                std::panic::panic_any(foundation::UnsupportedLayout::new(
                    "container query style/layout did not converge (style_engine.cc:3865)",
                ));
            }
            lifecycle.ScheduleVisualUpdate();
            self.UpdateStyle();
        }
    }

    /// Retry only the layout pass for pending font queries, page scale or
    /// scrollbar thickness. A clean engine returns None on the first pass.
    fn LayoutUntilStable(
        &self,
        doc: &DocumentEngines,
        purpose: LayoutUpdateKind,
        mut inputs_current: bool,
    ) -> Option<(bool, bool)> {
        let mut updated = false;
        let mut laid_out = false;
        // Bounds the custom scrollbar relayouts below: a thickness
        // change can add or remove the other axis's scrollbar once.
        let mut custom_scrollbar_passes = 0;
        loop {
            let result = self.PerformLayout(purpose, inputs_current)?;
            if inputs_current {
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                // Even a clean document always enters Layout(). Reuse
                // preserves PaintClean and skips post-layout work.
                if !result.updated && !result.font_pending && !result.laid_out {
                    if lifecycle.GetState() == LifecycleState::StyleClean {
                        lifecycle.AdvanceTo(LifecycleState::LayoutClean);
                    }
                    return None;
                }
                inputs_current = false;
                lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
                lifecycle.AdvanceTo(LifecycleState::InPerformLayout);
            }
            updated |= result.updated;
            laid_out |= result.laid_out;
            if result.font_pending {
                // FontCache answers inside Blink's layout; here the
                // provisional pass recorded misses and Layout finishes
                // on the same resident result.
                let completion = self.CompleteSystemFontQueries(doc);
                if completion.changed {
                    doc.UpdateFrame(LayoutMutation::FontFallbackChanged);
                    if completion.bindings_changed {
                        doc.UpdateFrame(LayoutMutation::FontCatalogChanged);
                    }
                }
                continue;
            }
            // Blink: document.cc:3183-3185 Document::LayoutUpdated calls
            // ChromeClient::MainFrameLayoutUpdated (WebViewImpl::
            // ResizeAfterLayout) only for the main frame.
            if self.IsMainFrame() && self.Page().is_some_and(|page| page.RefreshPageScaleFactor()) {
                continue;
            }
            // Scrollbars this layout created (or restyled) resolve
            // their ::-webkit-scrollbar parts; Blink does it inside
            // the same layout (PaintLayerScrollableArea::
            // SetHasVerticalScrollbar -> CreateScrollbar ->
            // CustomScrollbar::UpdateScrollbarParts), so a thickness
            // change lays the box out again before LayoutClean.
            if custom_scrollbar_passes < 4 && self.UpdateCustomScrollbarStyles(doc) {
                custom_scrollbar_passes += 1;
                continue;
            }
            return Some((updated, laid_out));
        }
    }

    // Blink core/frame/local_frame_view.cc:3586-3638 and
    // core/layout/pagination_utils.cc:208-243. The selected pagination
    // root has already handled named retries and unusable margins. Read
    // the accepted first area before post-layout work or container queries.
    fn UpdatePrintViewport(&self, doc: &DocumentEngines) -> bool {
        let Some(params) = self.View().print_params.get() else {
            return false;
        };
        let Some(area) = doc.Layout().borrow().Query().Output()
            .and_then(|output| output.StitchedPageContentRect(0))
        else {
            return false;
        };
        // Blink local_frame_view.cc:942-956,998-1002. Printed
        // viewport lengths already use unzoomed CSS pixels.
        let size = layout::values::Size {
            width: area.size.width.ToDouble(),
            height: area.size.height.ToDouble(),
        };
        let initial = &self.View().print_initial_containing_block;
        if initial.get().unwrap_or(params.default_page_size) == size {
            return false;
        }
        initial.set(Some(size));
        if let Some(page) = self.Page() {
            self.ApplyFrameMediaFacts(&page.FrameStyleEnvironment());
        }
        true
    }

    /// CustomScrollbar::UpdateScrollbarParts' style requests
    /// (custom_scrollbar.cc:137-288) and PaintLayerScrollableArea::
    /// UpdateScrollCornerStyle for `doc`: Blink's Layout asks Style for each
    /// `::-webkit-scrollbar*` part synchronously when a custom scrollbar is
    /// created, restyled, hovered or pressed; here Layout marks those
    /// scrollbars pending, Style resolves each part with the scrollbar's live
    /// facts (StyleEngine::StyleForScrollbarPart) and the styles return to the
    /// same Scrollbar owner (LayoutMutation::CustomScrollbarStyles). Returns
    /// whether a scrollbar thickness changed, so the frame needs layout again
    /// (custom_scrollbar.cc:189-203).
    fn UpdateCustomScrollbarStyles(&self, doc: &DocumentEngines) -> bool {
        let requests = {
            let _document_lease = LeaseLayoutDocument(&doc.document);
            doc.Layout().borrow().Query().PendingCustomScrollbarStyleRequests()
        };
        if requests.is_empty() {
            return false;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateCustomScrollbarStyles");
        trace.set("requests", requests.len() as f64);
        let mut needs_layout = false;
        // The part styles are managed ComputedStyles, as every style the
        // StyleEngine builds inside its Update heap scope.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        for request in requests {
            let resolved = {
                let mut style_engine = doc.Style().borrow_mut();
                let mut resolve = |part| {
                    let mut result = Ok(None);
                    style_engine.UpdateTree(StyleTreeUpdate::Scrollbar {
                        node: request.style_source_node_id, part, result: &mut result,
                    });
                    result
                };
                match request.scrollbar {
                    Some(state) => layout::mutation::CUSTOM_SCROLLBAR_PARTS
                        .iter()
                        .map(|&part| resolve(Some((part, state))).map(|style| (part, style)))
                        .collect::<Result<Vec<_>, _>>(),
                    None => resolve(None)
                        .map(|style| vec![(foundation::scrollbar_part::ScrollbarPart::kNoPart, style)]),
                }
            };
            // A request Style cannot answer keeps the scrollbar's current
            // parts rather than dropping them as unstyled.
            let Ok(resolved) = resolved else {
                trace.set("unresolved", 1.0);
                continue;
            };
            let styles = resolved
                .iter()
                .map(|(part, style)| (*part, style.as_ref().map(|style| unsafe { &*style.Get() })))
                .collect::<Vec<_>>();
            let invalidation = {
                let owner = doc.document.borrow();
                doc.Layout().borrow_mut().UpdateFrame(layout::mutation::FrameUpdate::Input(
                    owner.GetDocument(),
                    LayoutMutation::CustomScrollbarStyles { request, styles: &styles },
                ))
            };
            needs_layout |= invalidation.layout;
            // The part owners keep the styles (Member); `resolved` roots them
            // until Layout took them.
            drop(styles);
            drop(resolved);
        }
        heap_scope.DeferCollection();
        drop(heap_scope);
        needs_layout
    }

    /// The local root's sampled animated paint styles on the nodes its Paint
    /// holds as deferred property updates. Returns whether the resident
    /// result is current for PrePaint without layout.
    fn UpdateAnimatedPaintInputs(&self, doc: &DocumentEngines) -> bool {
        if !self.IsLocalRoot() {
            return false;
        }
        let impact = doc.document.borrow().GetStyleImpact();
        if !impact.paint || impact.layout || impact.reattach {
            return false;
        }
        let Some(page) = self.Page() else { return false };
        let Some(paint) = &page.paint else { return false };
        let paint = paint.paint().borrow();
        let nodes = paint.AnimationTargetedNodes();
        if nodes.is_empty() {
            return false;
        }
        let owner = doc.document.borrow();
        owner.UpdateAnimatedPaintInputs(&mut *doc.Layout().borrow_mut(), nodes)
    }

    /// LocalFrameView::UpdateStyleAndLayout's tail (local_frame_view.cc:
    /// 3510-3514): "Once all of the layout is finished, update the focused
    /// element": Document::ClearFocusedElementIfNeeded of `frame`'s
    /// Document, which Interaction's Document focus owner answers.
    fn ClearFocusedElementIfNeeded(&self) {
        let Some(page) = self.Page() else { return };
        if let Some(engine) = page.InteractionEngine() {
            engine.ClearFocusedElementIfNeeded(self.state.Identity());
        }
    }
}

// Kept: dom::persistent_document::ScrollMarkerLayout, the LayoutObject /
// ScrollableArea reads of ScrollMarkerGroupData::ChooseMarkerRecursively
// (scroll_marker_group_data.cc:83-125,450-614); impl here over the frame's
// LayoutEngine, whose scroll view answers by node id.
struct FrameScrollMarkerLayout<'a>(&'a dyn layout::lifecycle::ILayoutEngine);

impl dom::persistent_document::ScrollMarkerLayout for FrameScrollMarkerLayout<'_> {
    fn IsScrollContainer(&self, node_id: u64) -> bool {
        self.0.Query().IsScrollContainer(node_id)
    }
    fn Scroller(&self, node_id: u64) -> Option<dom::persistent_document::ScrollMarkerScrollerFacts> {
        use dom::persistent_document::{ScrollMarkerChooserAxis, ScrollMarkerScrollerFacts};
        let scroller = self.0.Query().ScrollMarkerScroller(node_id)?;
        let axis = |minimum: f64, maximum: f64, visible: f64, offset: f64| ScrollMarkerChooserAxis {
            min_position: minimum as f32,
            max_position: maximum as f32,
            scrollport_length: visible as f32,
            intended_position: offset as f32,
        };
        Some(ScrollMarkerScrollerFacts {
            horizontal_writing_mode: scroller.horizontal_writing_mode,
            x: axis(
                scroller.minimum.x,
                scroller.maximum.x,
                scroller.visible_width,
                scroller.offset.x,
            ),
            y: axis(
                scroller.minimum.y,
                scroller.maximum.y,
                scroller.visible_height,
                scroller.offset.y,
            ),
        })
    }
    fn ScrollTargetOffset(&self, scroller_id: u64, target_id: u64) -> Option<(f64, f64)> {
        self.0
            .Query()
            .ScrollMarkerTargetOffset(scroller_id, target_id)
            .map(|offset| (offset.x, offset.y))
    }
}

impl PageState {
    /// LocalFrame::UpdatePostLayoutSnapshotClients for `doc`'s scroll-marker
    /// groups (ScrollMarkerGroupData::UpdateSnapshot, scroll_marker_group_
    /// data.cc:676-691): choose over the resident layout while the Document
    /// is leased to Layout, then apply the pending markers. Returns whether a
    /// group applied one, so style and layout run again
    /// (LocalFrameView::RunSnapshotPostLayoutStateSteps, local_frame_view.cc:
    /// 2668-2700).
    pub(crate) fn UpdateFrameScrollMarkerSnapshots(&self, doc: &DocumentEngines) -> bool {
        if !doc.document.borrow().GetDocument().HasScrollMarkerGroupData() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.UpdateScrollMarkerSnapshots");
        let choices = {
            let _document_lease = LeaseLayoutDocument(&doc.document);
            let owner = doc.document.borrow();
            let layout = doc.Layout().borrow();
            owner
                .GetDocument()
                .ChooseScrollMarkerSnapshots(&FrameScrollMarkerLayout(&*layout))
        };
        doc.document.Update(document::DocumentUpdate::ScrollMarkers(choices))
    }

    fn ScrollTimelineSnapshots(doc: &DocumentEngines) -> Vec<Option<animation::ScrollTimelineSnapshot>> {
        let animations = doc.animation.borrow();
        let sources = animations.ScrollTimelineSources();
        if sources.is_empty() {
            return Vec::new();
        }
        let _document_lease = LeaseLayoutDocument(&doc.document);
        let layout = doc.Layout().borrow();
        let scroll = layout.Query();
        sources
            .iter()
            .map(|source| {
                let offsets = scroll.ScrollTimelineOffsets(
                    source.node_id,
                    source.scroller,
                    source.axis,
                    source.view_inset.as_ref(),
                )?;
                Some(animation::ScrollTimelineSnapshot {
                    current: offsets.current,
                    extent: offsets.extent,
                    view: offsets.view.map(|view| animation::ViewTimelineOffsets {
                        start: view.start,
                        end: view.end,
                        entry_crossing_distance: view.entry_crossing_distance,
                        exit_crossing_distance: view.exit_crossing_distance,
                    }),
                })
            })
            .collect()
    }

    // cpp: document_animations.cc:222-247, local_frame.cc:4413-4423.
    // The layout retry can move a scroller again (e.g. scroll anchoring).
    // Service the new time next frame, never in a same-frame layout loop.
    pub(super) fn ScheduleNextServiceForPostLayoutSnapshotClients(
        &self,
        clients: Vec<Rc<LocalFrame>>,
    ) {
        for frame in clients {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let snapshots = Self::ScrollTimelineSnapshots(&doc);
            if doc.animation.borrow().ShouldScheduleScrollTimelineService(&snapshots) {
                frame.ScheduleAnimation();
            }
        }
    }

    /// LocalFrame::UpdatePostLayoutSnapshotClients (local_frame_view.cc:
    /// 2668-2700), ScrollSnapshotTimeline::UpdateSnapshot. Release Layout
    /// before applying samples.
    fn UpdateFrameScrollTimelines(
        &self,
        frame: &LocalFrame,
        doc: &DocumentEngines,
        snapshots: Vec<Option<animation::ScrollTimelineSnapshot>>,
    ) -> bool {
        let output = doc
            .animation
            .borrow_mut()
            .ApplyMutation(animation::AnimationMutation::UpdateScrollTimelines(
                snapshots,
            ))
            .unwrap_or_else(|_| dom::error::invalid_argument("scroll timeline update failed"));
        let changed = !output.document.is_empty();
        self.ApplyFrameAnimationOutput(frame, doc, output);
        changed
    }

    /// LocalFrameView::RunSnapshotPostLayoutStateSteps' post-layout
    /// clients over every frame (ForAllNonThrottledLocalFrameViews,
    /// local_frame_view.cc:2693-2699). Returns whether the lifecycle must
    /// repeat style and layout.
    pub(super) fn RunPostLayoutSnapshotSteps(&self, clients: &mut Vec<Rc<LocalFrame>>) -> bool {
        let mut re_run_lifecycles = false;
        for frame in self.MainFrame().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if !frame.IsLocalRoot() && frame.ShouldSkipLifecycle(&doc) {
                continue;
            }
            if doc.Layout().borrow().Fragments().is_none() {
                continue;
            }
            let snapshots = Self::ScrollTimelineSnapshots(&doc);
            if !snapshots.is_empty() {
                re_run_lifecycles |= self.UpdateFrameScrollTimelines(&frame, &doc, snapshots);
                clients.push(frame);
            }
            re_run_lifecycles |= self.UpdateFrameScrollMarkerSnapshots(&doc);
        }
        re_run_lifecycles
    }

    /// LocalFrameView::ExecutePendingScrollMarkerSelectionUpdates (local_
    /// frame_view.cc:2815,5648-5657) of every frame, after layout is clean:
    /// each group whose selected marker changed scrolls it into view in the
    /// group box's own scroller (ScrollMarkerPseudoElement::ScrollIntoView,
    /// scroll_marker_pseudo_element.cc:166-217); the frame's scroll owner
    /// routes each result. Returns whether an area moved.
    pub(crate) fn ExecutePendingScrollMarkerSelectionUpdates(&self) -> bool {
        let mut scrolled = false;
        for frame in self.MainFrame().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if !frame.IsLocalRoot() && frame.ShouldSkipLifecycle(&doc) {
                continue;
            }
            let updates = doc.document.TakeScrollMarkerUpdates();
            for (group, marker, apply_snap_alignment) in updates {
                let result = {
                    let _document_lease = LeaseLayoutDocument(&doc.document);
                    use layout::mutation::ScrollUpdate;
                    let mut result = None;
                    doc.Layout().borrow_mut().UpdateScroll(
                        ScrollUpdate::Marker(group, marker, apply_snap_alignment, &mut result),
                    );
                    result
                };
                if let Some(result) = result {
                    scrolled |= result.DidScroll();
                    frame.ApplyNativeScrollResult(&doc, result);
                }
            }
        }
        scrolled
    }
}

/// A rendering update whose Paint recorded nothing for the Document
/// advances it to kPaintClean through the phases it skipped
/// (RunPrePaintLifecyclePhase / RunPaintLifecyclePhase).
pub(super) fn CommitRetainedPaintLifecycle(lifecycle: &dom::document_lifecycle::DocumentLifecycle) {
    use LifecycleState as S;
    if lifecycle.GetState() == S::StyleClean {
        lifecycle.AdvanceTo(S::LayoutClean);
    }
    if matches!(lifecycle.GetState(), S::LayoutClean | S::CompositingInputsClean) {
        lifecycle.AdvanceTo(S::InPrePaint);
        lifecycle.AdvanceTo(S::PrePaintClean);
    }
    if lifecycle.GetState() == S::PrePaintClean {
        lifecycle.AdvanceTo(S::InPaint);
        lifecycle.AdvanceTo(S::PaintClean);
    }
}
