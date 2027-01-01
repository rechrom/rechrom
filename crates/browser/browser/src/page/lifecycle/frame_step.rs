//! The per-frame step: Document::UpdateStyleAndLayout for one frame's
//! Document, the main frame's and every iframe's, the parent first
//! (LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive).
use super::*;
use dom::document_lifecycle::LifecycleState;
use dom::DOMLayoutMutations;
use layout::lifecycle::{ScrollLayoutUpdate, Until};
use layout::mutation::LayoutMutation;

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
pub(super) fn HasPaintReadyLayoutResult(doc: &FrameDocument) -> bool {
    doc.Layout()
        .borrow()
        .GetLayoutResult()
        .is_some_and(|result| PaintFragmentCursor::TryFromHandle(result.Handle()).is_some())
}

impl PageState {
    /// Document::UpdateStyleAndLayoutTree's style half (document.cc:
    /// 2630-2670) for `frame`'s Document `doc`: `do { UpdateStyle(); } while
    /// (post_style_update_scope.Apply());` (document.cc:2646-2662). A recalc
    /// that consumed a provisional font metric runs again once FontCache
    /// answered (CSSFontSelector::FontsNeedUpdate).
    pub(super) fn ResolveFrameStyle(&self, frame: &LocalFrame, doc: &FrameDocument) {
        // Document::NeedsStyleAndLayoutTreeUpdate / UpdateStyle
        // (document.cc:2457,2782). Even a clean tree can have a compositor
        // animation whose document-side value was sampled on an older frame.
        self.UpdateAnimationTimingIfNeeded(frame, doc);
        loop {
            if !self.UpdateFrameStyleOnce(frame, doc) {
                return;
            }
            // PostStyleUpdateScope::Apply (post_style_update_scope.cc:44-56).
            // ApplyAnimations: Blink applies a new animation's first
            // interpolations within the same resolve; here they join the
            // animation cascade through the Document, so the Document is
            // restyled once more. That restyle is an animation style change
            // for the sampled elements (Element::SetNeedsAnimationStyleRecalc,
            // element.cc:7349-7366): it starts and cancels no transition, so
            // the update it leaves is empty and the loop ends.
            if animation::CSS_ANIMATIONS_ENABLED && self.ApplyPendingCSSAnimationUpdate(frame, doc) {
                continue;
            }
            // Document::RemoveFinishedTopLayerElements drops the closed
            // dialogs and popovers whose `overlay` computed to none; a
            // removal updates style again before the layout tree.
            if doc.engines.document.Update(document::DocumentUpdate::FinishTopLayer) {
                continue;
            }
            return;
        }
    }

    /// One `UpdateStyle()` of UpdateFrameStyle's loop. Returns false when
    /// the Document has nothing to restyle (or no live View), which ends
    /// the loop without PostStyleUpdateScope::Apply.
    fn UpdateFrameStyleOnce(&self, frame: &LocalFrame, doc: &FrameDocument) -> bool {
        // document.cc:2633-2636: a retained, stopped Document has no live
        // View to update after its Window/DocumentLoader is replaced.
        if !doc.engines.document.borrow().GetDocument().IsActive() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ResolveStyles");
        // HTMLInputElement::InitializeTypeInParsing before the first recalc.
        dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.engines.document.Handle());
        if let Some(interaction) = self.FrameTree().FocusInteraction(frame.state.Identity()) {
            interaction.Query().RefreshControlValidity(&doc.engines.document.Handle())
                .expect("Page installs native constraint-validation collaborators before Style");
        }
        // Element::PseudoStateChanged; StyleEngine dirties only on change.
        let interaction = *doc.interaction_state.borrow();
        let _ = doc.Style().borrow_mut().Apply(
            &mut doc.engines.document.borrow_mut(),
            style::mutation::StyleMutation::InteractionStateChanged(interaction),
        );
        if StyleClean(doc.engines.document.borrow().GetDocument()) {
            return false;
        }
        // Document::UpdateStyleAndLayoutTree, after the clean early return.
        use browser_tracing::timeline as tl;
        let mut update = browser_tracing::span("blink,devtools.timeline", "UpdateLayoutTree");
        let before = update.is_recording().then(tl::style_count);
        let lifecycle = doc.engines.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
        lifecycle.AdvanceTo(LifecycleState::InStyleRecalc);
        loop {
            let style_complete = {
                let mut style_engine = doc.Style().borrow_mut();
                doc.engines.document.Apply(document::DocumentInput::PrepareStyle);
                let mut document = doc.engines.document.borrow_mut();
                let mut heap_scope = foundation::LayoutHeapScope::new();
                let complete = match style_engine.Update(&mut document) {
                    Ok(_) => true,
                    Err(style::DocumentStyleError::FontPending) => false,
                    Err(error) => panic!("StyleEngine update failed: {error}"),
                };
                heap_scope.DeferCollection();
                drop(heap_scope);
                // core/paint/image_painter.cc:73-86: the focused
                // HTMLAreaElement paints its focus ring without a LayoutObject.
                if let Some(area) = interaction.focused_element.filter(|area| {
                    complete
                        && area.Index(document.GetDocument()).is_some_and(|node| {
                            document.GetDocument().Node(node).IsHTMLElement("area")
                        })
                }) {
                    let area_id = area.Id();
                    let mut heap_scope = foundation::LayoutHeapScope::new();
                    style_engine
                        .UpdateForElement(&mut document, area)
                        .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
                    heap_scope.DeferCollection();
                    drop(document);
                    doc.engines.document.Apply(document::DocumentInput::FocusedArea(area_id));
                }
                complete
            };
            // HTML DidRecalcStyle, before attachment.
            if style_complete {
                dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.engines.document.Handle());
            }
            // CSSFontSelector::WillUseFontData: only a consumed metric (ex,
            // ch, a measured width) needs another pass.
            let metrics_pending = doc.Style().borrow_mut().TakeFontMetricsPending();
            let font_completion = self.CompleteSystemFontQueries(doc);
            if !style_complete && !font_completion.changed {
                panic!("native custom style has no usable font after completing its source queries");
            }
            if style_complete && (!font_completion.changed || !metrics_pending) {
                break;
            }
            // CSSFontSelector::FontsNeedUpdate -> StyleEngine::FontsNeedUpdate.
            let _ = doc.Style().borrow_mut().Apply(
                &mut doc.engines.document.borrow_mut(),
                style::mutation::StyleMutation::FontsNeedUpdate,
            );
        }
        if doc.view.print_params.get().is_some() {
            // @page rules can be inserted or removed without invalidating
            // a single element. A clean lifecycle skips this notification.
            doc.Layout().borrow_mut().Apply(
                doc.engines.document.borrow().GetDocument(),
                LayoutMutation::PageStyleChanged,
            );
        }
        lifecycle.AdvanceTo(LifecycleState::StyleClean);
        update.set_args(&|| tl::json!({
            "beginData":{"frame":frame.state.Identity().to_string()},
            "elementCount":tl::style_count().wrapping_sub(before.unwrap())
        }));
        true
    }

    /// CSSAnimations::MaybeApplyPendingUpdate (css_animations.cc) and its
    /// compositor half. Returns whether the animated style changed.
    fn ApplyPendingCSSAnimationUpdate(&self, frame: &LocalFrame, doc: &FrameDocument) -> bool {
        let update = doc.Style().borrow_mut().TakePendingAnimationUpdate();
        if update.IsEmpty() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyCSSAnimationUpdate");
        let output = {
            let mut animations = doc.engines.animation.borrow_mut();
            let output = animations
                .ApplyMutation(animation::AnimationMutation::ApplyCSSAnimationUpdate(update))
                .unwrap_or_else(|_| dom::error::invalid_argument("CSS animation update failed"));
            animations.UpdateCompositorAnimations(&|time| self.compositor_executor.TimeTicks(time));
            output
        };
        let changed = !output.document.is_empty();
        self.ApplyFrameAnimationOutput(frame, doc, output);
        changed
    }

    /// FontCache's platform lookups for the misses `doc` recorded, through
    /// the Page's one platform provider.
    fn CompleteSystemFontQueries(&self, doc: &FrameDocument) -> font_engine::system::FontCompletion {
        let Some(engine) = doc.FontEngine() else {
            return Default::default();
        };
        engine
            .with_mut(|engine| engine.CompleteSystemQueries(&mut **self.system_fonts.borrow_mut()))
            .expect("host font response must match its pending request and version")
    }

    /// LayoutEmbeddedContent::UpdateGeometry -> LocalFrameView::
    /// SetLayoutSizeInternal and MediaQueryAffectingValueChanged(kViewport)
    /// for a child `frame` (the local root's viewport is the host's).
    /// Returns whether the size changed; None while the owner has no
    /// LayoutObject.
    fn UpdateFrameViewSize(&self, frame: &LocalFrame, doc: &FrameDocument) -> Option<bool> {
        let Some(owner) = frame.state.Owner() else {
            return Some(self.UpdatePageDefinedViewportConstraints(frame, doc));
        };
        let size = self.FrameTree().WithParentLayout(frame, |layout| {
            layout
                .Query()
                .Output()
                .and_then(|output| output.Node(owner.Id()))
                .and_then(|node| node.EmbeddedChildFrameSize())
        })?;
        // LayoutEmbeddedContent::UpdateGeometry (layout_embedded_content.cc:
        // 433-481) supplies a pixel-snapped frame rect. The view keeps those
        // physical pixels. Our Layout input and Window viewport take CSS
        // pixels (LocalDOMWindow::innerHeight/innerWidth, local_dom_window.cc:
        // 1764-1779). The zoom can change even when the snapped rect doesn't.
        let environment = self.FrameEnvironment();
        let zoom = environment.layout_zoom_factor;
        let css_size = layout::values::Size {
            width: f64::from(size.width()) / zoom,
            height: f64::from(size.height()) / zoom,
        };
        let changed = doc.view.size.replace(size) != size || doc.view.layout_size.get() != css_size;
        if !changed && doc.Layout().borrow().Query().Output().is_some() {
            return Some(false);
        }
        let width = css_size.width.round() as i32;
        let height = css_size.height.round() as i32;
        doc.SetLayoutSize(
            css_size,
            Some(layout::values::ViewportGeometry {
                size: layout::values::IntSize { width, height },
                ..Default::default()
            }),
        );
        if let Some(window) = doc.Window() {
            window.ResizeViewport(f64::from(width), f64::from(height), environment.device_pixel_ratio);
        }
        let media = doc.MediaFacts(self);
        let invalidation = doc.Style().borrow_mut().Apply(
            &mut doc.engines.document.borrow_mut(),
            style::mutation::StyleMutation::FrameMediaChanged(&media),
        );
        if changed || invalidation.style {
            doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleVisualUpdate();
        }
        Some(changed)
    }

    /// The scroll step of `frame`'s layout: the areas that took an offset
    /// (SetNeedsPaintPropertyUpdate; paint_layer_scrollable_area.cc:
    /// 427-509) refresh only their paint properties on the resident result
    /// (O(scrollers)), and the local root's Paint updates the scroll
    /// translations directly (DirectlyUpdateScrollOffsetTransform), also for
    /// an offset cc already applied.
    fn UpdateFrameScrollOffsets(&self, frame: &LocalFrame, doc: &FrameDocument) {
        if !doc.engines.document.HasPendingScrollUpdates() {
            return;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateFrameScrollOffsets");
        trace.set("pending_scrolls", doc.engines.document.PendingScrollUpdateCount() as f64);
        let document::PendingScrollUpdates { updates: scrollers, compositor_owned } =
            doc.engines.document.TakePendingScrollUpdates();
        let style_impact = doc.engines.document.borrow().GetStyleImpact();
        // The offsets sit on their areas: a layout covers them.
        let relayout = || {
            doc.engines.document.borrow_mut().InvalidateLayoutGeometry();
            doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        };
        if self.paint.is_none() || style_impact.layout || style_impact.reattach || !HasPaintReadyLayoutResult(doc) {
            return relayout();
        }
        // CullRect::HasScrolledEnough (cull_rect_updater.cc) per scroller.
        let admission = {
            let owner = doc.engines.document.borrow();
            self.PaintEngine().borrow().ScrollCullRectAdmission(
                &*doc.Layout().borrow(),
                owner.GetDocument(),
                &scrollers,
            )
        };
        let Some(admission) = admission.filter(|admission| admission.all_resident) else {
            return relayout();
        };
        let lifecycle = doc.engines.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
        lifecycle.AdvanceTo(LifecycleState::InPerformLayout);
        let scroll = {
            let mut heap_scope = foundation::LayoutHeapScope::new();
            heap_scope.DeferCollection();
            let owner = doc.engines.document.borrow();
            let until = Until::Scroll { offset_only: true, refresh_cull_rect: admission.refresh_cull_rect };
            doc.Layout().borrow_mut().Update(owner.GetDocument(), until).scroll.expect("Until::Scroll reports its outcome")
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
                doc.engines.document.borrow_mut().InvalidatePaint();
            }
            return;
        }
        // Only the local root's PaintArtifactCompositor updates scroll
        // translations directly; otherwise the update's PrePaint visits them.
        if !frame.IsLocalRoot() || !style_impact.IsEmpty() || !StyleClean(doc.engines.document.borrow().GetDocument()) {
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
        let _consumed_by_paint = self.ApplyPaintMutation(mutation);
    }

    /// `doc`'s resident layout result is current for `purpose`: still
    /// LayoutClean (LocalFrameView::SetNeedsLayout rewinds it), no pending
    /// element input, and for PrePaint paint-ready with no impact.
    fn FrameLayoutCurrent(&self, doc: &FrameDocument, purpose: LayoutUpdateKind) -> bool {
        let owner = doc.engines.document.borrow();
        let document = owner.GetDocument();
        if document.Lifecycle().GetState() < LifecycleState::LayoutClean
            || document.HasPendingGeometryInputs()
        {
            return false;
        }
        match purpose {
            LayoutUpdateKind::Layout => doc.Layout().borrow().Query().Output().is_some(),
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
    fn UpdateFrameLayout(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        purpose: LayoutUpdateKind,
    ) -> (bool, bool) {
        // PaintLayerScrollableArea::UserInputScrollable. Kept: read here, not
        // sent by Fullscreen::FullscreenElementChanged (R11 gap).
        let fullscreen_blocks_layout_view_scroll = {
            let owner = doc.engines.document.borrow();
            let document = owner.GetDocument();
            let document_element = document
                .Node(document.Root())
                .Children()
                .iter()
                .copied()
                .find(|&child| document.Node(child).Type() == DOMNodeType::kElement);
            document
                .FullscreenElement()
                .is_some_and(|fullscreen| Some(fullscreen) != document_element)
        };
        let mut observed_container_sizes = HashSet::new();
        let mut print_viewport_adjusted = false;
        let mut updated = false;
        let mut laid_out = false;
        let lifecycle = doc.engines.document.borrow().GetDocument().Lifecycle().clone();
        loop {
            // A layout lifecycle counts only when Layout performed work:
            // LocalFrameView::UpdateLayout runs only while NeedsLayout();
            // a pass that found nothing dirty is Blink's skipped layout, and
            // publishing a layout-clean result's PrePaint inputs (after a
            // Document::UpdateStyleAndLayout measurement) is not a layout.
            #[cfg(test)]
            let mut pass_updated = false;
            loop {
                lifecycle.EnsureStateAtMost(LifecycleState::StyleClean);
                {
                    // LayoutObjectTreeBuilder::Attach, then the attachment
                    // callbacks with the borrows released.
                    let _trace = browser_tracing::span("layout", "Page.SynchronizeLayoutTree");
                    let mut layout = doc.Layout().borrow_mut();
                    let mut document = doc.engines.document.borrow_mut();
                    layout.Apply(
                        document.GetDocument(),
                        LayoutMutation::FullscreenElementChanged {
                            blocks_layout_view_scroll: fullscreen_blocks_layout_view_scroll,
                        },
                    );
                    layout.Apply(document.GetDocument(), LayoutMutation::FontCatalogChanged);
                    // ImageResourceContent::NotifyObservers. Kept: the
                    // fetcher does not yet notify Layout itself (R11 gap).
                    if let Some(resources) = doc.Resources() {
                        layout.Apply(
                            document.GetDocument(),
                            LayoutMutation::ImagesChanged(resources.Images()),
                        );
                    }
                    document.UpdateLayoutTree(&mut *layout, &doc.interaction_state.borrow());
                    // Blink layout_object.cc:4497-4548. Style supplies the
                    // uncached cascade to Layout synchronously, after the
                    // in-flow children and anonymous wrappers are known.
                    let document = document.GetDocument();
                    layout.Apply(document, LayoutMutation::ResolveFirstLineStyles(&mut |request| {
                        let mut trace = browser_tracing::span("style", "StyleEngine.StyleForFirstLine");
                        doc.Style().borrow_mut().StyleForFirstLine(document, request)
                            .unwrap_or_else(|_| {
                                trace.set("unresolved", 1.0);
                                None
                            })
                    }));
                }
                dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.engines.document.Handle());
                lifecycle.AdvanceTo(LifecycleState::InPerformLayout);
                // Bounds the custom scrollbar relayouts below: a thickness
                // change can add or remove the other axis's scrollbar once.
                let mut custom_scrollbar_passes = 0;
                loop {
                    let (result, page_images) = {
                        let mut heap_scope = foundation::LayoutHeapScope::new();
                        heap_scope.DeferCollection();
                        let owner = doc.engines.document.borrow();
                        let document = owner.GetDocument();
                        let mut print_style = doc.view.print_params.get()
                            .map(|_| doc.Style().borrow_mut());
                        let printing = print_style.is_some();
                        let mut pages = print_style.as_mut()
                            .and_then(|style| style.PrintPageStyles(document));
                        let until = match pages.as_deref() {
                            Some(styles) => Until::Paginated(purpose, styles),
                            None => Until::Settled(purpose),
                        };
                        let result = doc.Layout().borrow_mut().Update(document, until);
                        // Clean updates reuse the existing page objects and
                        // do not resolve a new set of margin styles.
                        let images = (result.laid_out && printing).then(|| {
                            pages.as_mut().map_or_else(Vec::new, |p| p.TakePageImageSources())
                        });
                        (result, images)
                    };
                    if let Some(sources) = page_images {
                        doc.engines.document.Apply(document::DocumentInput::PageImageSources(sources));
                    }
                    updated |= result.updated;
                    laid_out |= result.laid_out;
                    #[cfg(test)]
                    {
                        pass_updated |= result.laid_out;
                    }
                    if result.font_pending {
                        // FontCache answers inside Blink's layout; here the
                        // provisional pass recorded misses and Layout finishes
                        // on the same resident result.
                        let completion = self.CompleteSystemFontQueries(doc);
                        if completion.changed {
                            let owner = doc.engines.document.borrow();
                            let mut layout = doc.Layout().borrow_mut();
                            layout.Apply(owner.GetDocument(), LayoutMutation::FontFallbackChanged);
                            if completion.bindings_changed {
                                layout.Apply(owner.GetDocument(), LayoutMutation::FontCatalogChanged);
                            }
                        }
                        continue;
                    }
                    // Blink: document.cc:3183-3185 Document::LayoutUpdated calls
                    // ChromeClient::MainFrameLayoutUpdated (WebViewImpl::
                    // ResizeAfterLayout) only for the main frame.
                    if frame.IsMainFrame() && self.RefreshPageScaleFactor(doc) {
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
                    break;
                }
                lifecycle.AdvanceTo(LifecycleState::AfterPerformLayout);
                lifecycle.AdvanceTo(LifecycleState::LayoutClean);
                doc.view.DidLayout();
                // CSSSegmentedFontFace::WillUseFontData (css_segmented_font_face.cc:
                // 146-157) can first select a face while shaping this line. Start
                // that request now so an otherwise clean frame has pending work.
                // Only FontResource::NotifyFinished needs a loader task turn.
                let completed = match (doc.Resources(), frame.CurrentDocument()) {
                    (Some(resources), Some(current)) => {
                        let allowance = if frame.Loader().HasResourceCompletionAllowance() {
                            usize::MAX
                        } else {
                            0
                        };
                        resources.PollPendingFontsWithBudget(
                            &mut current.LayoutResourceClient(),
                            allowance,
                        )
                    }
                    _ => 0,
                };
                if completed == 0 {
                    break;
                }
                let _relayout = doc.Layout().borrow_mut().Apply(
                    doc.engines.document.borrow().GetDocument(),
                    LayoutMutation::InvalidateLayoutForFontUpdates,
                );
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
                self.UpdateFrameStyle(frame, doc);
                continue;
            }
            if laid_out {
                // LocalFrameView::PerformPostLayoutTasks (local_frame_view.cc:
                // 1921-1925), run by UpdateLayout after a layout that did work
                // (local_frame_view.cc:3517-3523), forced layouts included:
                // the local root's hover state is dirty for the next
                // BeginMainFrame (MouseEventManager::MarkHoverStateDirty).
                if self.InteractionEngine().is_some_and(|engine| {
                    engine.MayUpdateHoverWhenContentUnderMouseChanged(self.FrameTree().root)
                }) {
                    browser_tracing::instant("input", "Page.HoverDirtyAfterLayout", &[]);
                }
                // PaintLayerScrollableArea::UpdateAfterLayout ->
                // UpdateScrollMarkers (paint_layer_scrollable_area.cc:1146):
                // a laid-out scroller's group chooses again at the next
                // post-layout snapshot.
                doc.engines.document.Apply(document::DocumentInput::AfterLayout);
            }
            self.EnqueueFrameLayoutScrollEvents(doc);
            if !doc.Style().borrow().Query().NeedsContainerSizes() {
                return (updated, laid_out);
            }
            let sizes = {
                let _document_lease = LeaseLayoutDocument(&doc.engines.document);
                doc.Layout().borrow().Query().ContainerQuerySizes()
            };
            // The cited gap (style_engine.cc:3865): Blink calls
            // UpdateStyleAndLayoutTreeForContainer from layout.
            let mut published = sizes.iter().map(|size| (size.node_id, size.width, size.height));
            let changed = !doc
                .Style()
                .borrow_mut()
                .Apply(
                    &mut doc.engines.document.borrow_mut(),
                    style::mutation::StyleMutation::ContainerSizesChangedForNodes(&mut published),
                )
                .is_empty();
            if !changed {
                return (updated, laid_out);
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
            self.UpdateFrameStyle(frame, doc);
        }
    }

    // Blink core/frame/local_frame_view.cc:3586-3638 and
    // core/layout/pagination_utils.cc:208-243. The selected pagination
    // root has already handled named retries and unusable margins. Read
    // the accepted first area before post-layout work or container queries.
    fn UpdatePrintViewport(&self, doc: &FrameDocument) -> bool {
        let Some(params) = doc.view.print_params.get() else {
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
        let initial = &doc.view.print_initial_containing_block;
        if initial.get().unwrap_or(params.default_page_size) == size {
            return false;
        }
        initial.set(Some(size));
        doc.MediaQueryAffectingValueChanged(&self.FrameStyleEnvironment());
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
    fn UpdateCustomScrollbarStyles(&self, doc: &FrameDocument) -> bool {
        let requests = {
            let _document_lease = LeaseLayoutDocument(&doc.engines.document);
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
                let mut document = doc.engines.document.borrow_mut();
                let node = request.style_source_node_id;
                match request.scrollbar {
                    // CustomScrollbar::UpdateScrollbarParts' parts, in order.
                    Some(state) => layout::mutation::CUSTOM_SCROLLBAR_PARTS
                        .iter()
                        .map(|&part| {
                            style_engine
                                .StyleForScrollbarPart(&mut document, node, part, state)
                                .map(|style| (part, style))
                        })
                        .collect::<Result<Vec<_>, _>>(),
                    None => style_engine
                        .StyleForScrollCorner(&mut document, node)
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
                let owner = doc.engines.document.borrow();
                doc.Layout().borrow_mut().Apply(
                    owner.GetDocument(),
                    LayoutMutation::CustomScrollbarStyles { request, styles: &styles },
                )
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

    /// LocalFrameView::EnqueueScrollEvents for the areas layout clamping and
    /// anchoring moved (UpdateScrollOffset with kClamping / kAnchoring).
    fn EnqueueFrameLayoutScrollEvents(&self, doc: &FrameDocument) {
        // The same UpdateScrollOffset calls already asked ScrollingCoordinator
        // to write their offsets into the main cc ScrollTree
        // (paint_layer_scrollable_area.cc:478-482); forward them now that
        // the layout which moved the areas returned.
        doc.UpdateCompositorScrollOffsets();
        let moved = doc.Layout().borrow().Scroll().TakeScrollEventTargets();
        if !moved.is_empty() {
            doc.engines.document.DidLayoutScroll(&moved);
        }
    }

    /// The local root's sampled animated paint styles on the nodes its Paint
    /// holds as deferred property updates. Returns whether the resident
    /// result is current for PrePaint without layout.
    fn UpdateAnimatedPaintInputs(&self, frame: &LocalFrame, doc: &FrameDocument) -> bool {
        if !frame.IsLocalRoot() {
            return false;
        }
        let impact = doc.engines.document.borrow().GetStyleImpact();
        if !impact.paint || impact.layout || impact.reattach {
            return false;
        }
        let Some(paint) = &self.paint else { return false };
        let paint = paint.paint().borrow();
        let nodes = paint.AnimationTargetedNodes();
        if nodes.is_empty() {
            return false;
        }
        let owner = doc.engines.document.borrow();
        owner.UpdateAnimatedPaintInputs(&mut *doc.Layout().borrow_mut(), nodes)
    }

    /// Document::UpdateStyleAndLayout's body for `frame`'s Document `doc`:
    /// size, style, the scroll step, and layout unless the resident result
    /// is current. Returns whether layout ran; None while an iframe's owner
    /// has no LayoutObject.
    pub(crate) fn UpdateFrameStyleAndLayout(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        purpose: LayoutUpdateKind,
    ) -> Option<bool> {
        let _frame = browser_tracing::timeline::enter(frame.state.Identity(), self.FrameTree().root);
        let mut trace = browser_tracing::span("layout", "Page.UpdateFrameStyleAndLayout");
        let size_changed = self.UpdateFrameViewSize(frame, doc)?;
        self.UpdateFrameStyle(frame, doc);
        self.UpdateFrameScrollOffsets(frame, doc);
        // A custom scrollbar hovered, pressed or enabled since the last
        // layout (CustomScrollbar::SetHoveredPart / SetPressedPart /
        // SetEnabled -> UpdateScrollbarPart, custom_scrollbar.cc:86-135)
        // resolves its part styles now; a thickness change makes the
        // resident result stale, a style change only repaints.
        if self.UpdateCustomScrollbarStyles(doc) {
            doc.engines.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        }
        let current = !size_changed
            && (self.FrameLayoutCurrent(doc, purpose)
                || (purpose == LayoutUpdateKind::Paint && self.UpdateAnimatedPaintInputs(frame, doc)));
        trace.set("cache_hit", current as u8 as f64);
        if current {
            let lifecycle = doc.engines.document.borrow().GetDocument().Lifecycle().clone();
            if lifecycle.GetState() == LifecycleState::StyleClean {
                lifecycle.AdvanceTo(LifecycleState::LayoutClean);
            }
            self.ClearFocusedElementIfNeeded(frame);
            return Some(false);
        }
        let (updated, laid_out) = self.UpdateFrameLayout(frame, doc, purpose);
        if laid_out {
            // LocalFrameView::PerformPostLayoutTasks (local_frame_view.cc:
            // 1914). Forced layouts count, scroll-only updates do not.
            if let Some(resources) = doc.Resources() {
                resources.UpdateImagePriorities(doc.Layout());
            }
            // PreparedLayoutViewLifecycle::PreparedRevision: a new resident
            // layout result. Publishing a layout-clean result's PrePaint
            // inputs keeps the geometry a measurement already read.
            doc.view.revision.set(doc.view.revision.get().wrapping_add(1));
        }
        self.ClearFocusedElementIfNeeded(frame);
        Some(updated)
    }

    /// LocalFrameView::UpdateStyleAndLayout's tail (local_frame_view.cc:
    /// 3510-3514): "Once all of the layout is finished, update the focused
    /// element": Document::ClearFocusedElementIfNeeded of `frame`'s
    /// Document, which Interaction's Document focus owner answers.
    fn ClearFocusedElementIfNeeded(&self, frame: &LocalFrame) {
        if let Some(engine) = self.InteractionEngine() {
            engine.ClearFocusedElementIfNeeded(frame.state.Identity());
        }
    }

    /// LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive from the local
    /// root.
    pub(crate) fn UpdateStyleAndLayoutRecursive(&self, purpose: LayoutUpdateKind) -> io::Result<()> {
        let tree = self.FrameTree().clone();
        self.UpdateFrameSubtreeStyleAndLayout(&tree, &tree.main_frame, purpose)
    }

    /// `frame`'s step, then its children's; a throttled child frame or one
    /// whose owner has no LayoutObject is skipped with its subtree.
    fn UpdateFrameSubtreeStyleAndLayout(
        &self,
        tree: &FrameTree,
        frame: &Rc<LocalFrame>,
        purpose: LayoutUpdateKind,
    ) -> io::Result<()> {
        let Some(doc) = frame.CurrentDocument() else {
            return Ok(());
        };
        // The local root's throttling is the rendering gate
        // (Document::RenderingHasBegun).
        if !frame.IsLocalRoot() && doc.view.ShouldSkipLifecycle(&doc) {
            return Ok(());
        }
        if self.UpdateFrameStyleAndLayout(frame, &doc, purpose).is_none() {
            return Ok(());
        }
        // Measurements read the resident LayoutView. Only fragment consumers
        // require publication of the borrowed LayoutPaintOutput.
        let ready = {
            let layout = doc.Layout().borrow();
            match purpose {
                LayoutUpdateKind::Layout => layout.Query().Output().is_some(),
                LayoutUpdateKind::Paint => layout.GetLayoutResult().is_some(),
            }
        };
        if !ready {
            return Err(io::Error::other("a laid-out LocalFrameView has no LayoutView result"));
        }
        for child in tree.Children(frame.state.Identity()) {
            self.UpdateFrameSubtreeStyleAndLayout(tree, &child, purpose)?;
        }
        Ok(())
    }
}

// Kept: dom::persistent_document::ScrollMarkerLayout, the LayoutObject /
// ScrollableArea reads of ScrollMarkerGroupData::ChooseMarkerRecursively
// (scroll_marker_group_data.cc:83-125,450-614); impl here over the frame's
// LayoutEngine, whose scroll view answers by node id.
struct FrameScrollMarkerLayout<'a>(&'a dyn layout::lifecycle::ILayoutEngine);

impl dom::persistent_document::ScrollMarkerLayout for FrameScrollMarkerLayout<'_> {
    fn IsScrollContainer(&self, node_id: u64) -> bool {
        self.0.Scroll().IsScrollContainer(node_id)
    }
    fn Scroller(&self, node_id: u64) -> Option<dom::persistent_document::ScrollMarkerScrollerFacts> {
        use dom::persistent_document::{ScrollMarkerChooserAxis, ScrollMarkerScrollerFacts};
        let scroller = self.0.Scroll().ScrollMarkerScroller(node_id)?;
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
            .Scroll()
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
    pub(crate) fn UpdateFrameScrollMarkerSnapshots(&self, doc: &FrameDocument) -> bool {
        if !doc.engines.document.borrow().GetDocument().HasScrollMarkerGroupData() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.UpdateScrollMarkerSnapshots");
        let choices = {
            let _document_lease = LeaseLayoutDocument(&doc.engines.document);
            let owner = doc.engines.document.borrow();
            let layout = doc.Layout().borrow();
            owner
                .GetDocument()
                .ChooseScrollMarkerSnapshots(&FrameScrollMarkerLayout(&*layout))
        };
        doc.engines.document.Update(document::DocumentUpdate::ScrollMarkers(choices))
    }

    fn ScrollTimelineSnapshots(doc: &FrameDocument) -> Vec<Option<animation::ScrollTimelineSnapshot>> {
        let animations = doc.engines.animation.borrow();
        let sources = animations.ScrollTimelineSources();
        if sources.is_empty() {
            return Vec::new();
        }
        let _document_lease = LeaseLayoutDocument(&doc.engines.document);
        let layout = doc.Layout().borrow();
        let scroll = layout.Scroll();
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
            if doc.engines.animation.borrow().ShouldScheduleScrollTimelineService(&snapshots) {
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
        doc: &FrameDocument,
        snapshots: Vec<Option<animation::ScrollTimelineSnapshot>>,
    ) -> bool {
        let output = doc
            .engines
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
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if !frame.IsLocalRoot() && doc.view.ShouldSkipLifecycle(&doc) {
                continue;
            }
            if doc.Layout().borrow().GetLayoutResult().is_none() {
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
        for frame in self.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if !frame.IsLocalRoot() && doc.view.ShouldSkipLifecycle(&doc) {
                continue;
            }
            let updates = doc.engines.document.TakeScrollMarkerUpdates();
            for (group, marker, apply_snap_alignment) in updates {
                let result = {
                    let _document_lease = LeaseLayoutDocument(&doc.engines.document);
                    doc.Layout()
                        .borrow_mut()
                        .ScrollMut()
                        .ScrollSelectedScrollMarkerIntoView(group, marker, apply_snap_alignment)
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
