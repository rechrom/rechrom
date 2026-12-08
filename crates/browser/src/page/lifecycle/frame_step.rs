//! The per-frame step of the rendering lifecycle: Document::
//! UpdateStyleAndLayout for one frame's Document, the same for the main
//! frame and every iframe (LocalFrameView::
//! UpdateStyleAndLayoutIfNeededRecursive runs it for each local frame, the
//! parent first, core/frame/local_frame_view.cc). The frame's size reaches
//! its LocalFrameView from its owner, style recalc completes the
//! CSSFontSelector's font loads, the scroll offsets the frame's
//! ScrollableAreas took refresh their paint properties, and layout runs to
//! its target with its font and container-query loops. The rendering update
//! and every synchronous Document::UpdateStyleAndLayout* reader take this
//! same step.
use super::*;
use dom::DOMLayoutMutations;
use layout::lifecycle::{ScrollLayoutUpdate, Until};
use layout::mutation::LayoutMutation;

/// MediaValues' frame facts (media_values.cc MediaValues::Calculate*) for a
/// frame whose LocalFrameView size and Page settings `constraints` carries,
/// with the Page's color-scheme and forced-colors settings. StyleEngine
/// computes its MediaValuesCachedData and LayoutTheme metrics from them
/// (`StyleMutation::FrameMediaChanged`, MediaValuesCachedData::FromFrame).
/// Kept: the frame's facts still travel in its ConstraintSpace until the
/// LocalFrameView holds them (R11 ConstraintSpace removal, unfinished).
pub(crate) fn FrameMediaFactsFor(
    constraints: &ConstraintSpace,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
) -> style::media_queries::FrameMediaFacts {
    let scrollbar_theme = constraints.scrollbar_theme.as_ref();
    let viewport = constraints.viewport.as_ref();
    style::media_queries::FrameMediaFacts {
        viewport_width: constraints.available_size.width,
        viewport_height: constraints.available_size.height,
        // LocalFrame::DevicePixelRatio multiplies the screen scale by
        // LayoutZoomFactor; ConstraintSpace stores that product.
        device_pixel_ratio: constraints.device_pixel_ratio as f32,
        layout_zoom_factor: constraints.layout_zoom_factor as f32,
        printing: constraints.printing,
        preferred_color_scheme,
        forced_colors,
        prefers_reduced_motion: constraints.prefers_reduced_motion,
        scrollbar_theme_auto_thickness: scrollbar_theme.map_or(0, |theme| theme.auto_thickness),
        scrollbar_theme_thin_thickness: scrollbar_theme.map_or(0, |theme| theme.thin_thickness),
        scrollbar_theme_uses_overlay_scrollbars: scrollbar_theme
            .is_some_and(|theme| theme.uses_overlay_scrollbars),
        visual_viewport_supplies_scrollbars: viewport
            .is_some_and(|viewport| viewport.visual_viewport_supplies_scrollbars),
        hide_scrollbars: viewport.is_some_and(|viewport| viewport.hide_scrollbars),
        // LayoutThemeDefault::ClampedMenuListArrowPaddingSize
        // (layout_theme_default.cc:91-121): the web theme's scrollbar
        // up-arrow width; 0 when the theme has no such part.
        scrollbar_up_arrow_width_dip: constraints
            .control_theme
            .scrollbar_up_arrow
            .map_or(0, |size| size.width),
    }
}

/// What the scroll step of a frame's layout did with the offsets its
/// ScrollableAreas took since the last lifecycle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameScrollUpdate {
    /// No scroller moved.
    None,
    /// Layout kept its resident geometry and refreshed only the scrolled
    /// areas' paint properties (PaintLayerScrollableArea::UpdateScrollOffset
    /// -> SetNeedsPaintPropertyUpdate).
    Retained,
    /// The scroll needed layout (a pending layout input, a non-resident
    /// scroller, a cull-rect refresh that relaid out): the ordinary layout
    /// below runs.
    Layout,
}

impl PageState {
    /// Document::UpdateStyleAndLayoutTree's style half (document.cc:
    /// 2630-2670) for `frame`'s Document `doc`: the attribute lifecycle and
    /// the form-control validity first, then StyleEngine::Update over the
    /// live Document. A style update that consumed a provisional font
    /// metric completes the Document's CSSFontSelector loads through the
    /// Page's platform font provider and runs again (CSSFontSelector::
    /// FontsNeedUpdate). The CSSAnimationUpdates the recalc computed per
    /// element are applied to the Document's animations after it
    /// (PostStyleUpdateScope::ApplyAnimations).
    pub(crate) fn UpdateFrameStyle(&self, frame: &LocalFrame, doc: &FrameDocument) {
        // document.cc:2633-2636: a retained, stopped Document has no live
        // View to update after its Window/DocumentLoader is replaced.
        if !doc.document.borrow().GetDocument().IsActive() {
            return;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.ResolveStyles");
        // HTMLInputElement::InitializeTypeInParsing completes after the
        // parser installed the element's initial attributes and before the
        // first style recalc observes its UA shadow tree or value; the
        // owners are released before the callback constructs the InputType.
        dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
        if let Some(interaction) = self.FrameTree().FocusInteraction(frame.state.Identity()) {
            interaction::forms::RefreshControlValidity(
                &doc.document.Handle(),
                &interaction.FormControlState(),
            )
            .expect("Page installs native constraint-validation collaborators before Style");
        }
        {
            // Document::SetFocusedElement / SetHoverElement /
            // SetActiveElement marked the DOM; StyleEngine receives the same
            // state (Element::PseudoStateChanged) and dirties only on change.
            let interaction = *doc.interaction_state.borrow();
            let _ = doc.style.borrow_mut().Apply(
                &mut doc.document.borrow_mut(),
                style::mutation::StyleMutation::InteractionStateChanged(interaction),
            );
        }
        // Document::NeedsLayoutTreeUpdate: the lifecycle state and the
        // Document's pending style changes say whether style is dirty; a
        // clean Document runs no recalc (StyleEngine::Update would skip the
        // tree as well).
        let clean = {
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            let pending = document.StyleState();
            document.Lifecycle().GetState() >= dom::document_lifecycle::LifecycleState::StyleClean
                && !pending.all_dirty
                && pending.changes.is_empty()
        };
        trace.set("cache_hit", clean as u8 as f64);
        if clean {
            return;
        }
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.EnsureStateAtMost(dom::document_lifecycle::LifecycleState::StyleClean);
        lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InStyleRecalc);
        let mut font_style_retries = 0;
        loop {
            let style_complete;
            {
                let interaction = *doc.interaction_state.borrow();
                let mut style_engine = doc.style.borrow_mut();
                let mut document = doc.document.borrow_mut();
                document.GetDocumentMut().UpdateSVGUseInstances();
                // Blink style resolution allocates ComputedStyle and its
                // rare data on the document's cppgc heap before Layout
                // begins; the owner-thread heap boundary is this assembly's.
                let mut heap_scope = foundation::LayoutHeapScope::new();
                style_complete = match style_engine.Update(&mut document) {
                    Ok(_) => true,
                    Err(style::DocumentStyleError::FontPending) => false,
                    Err(error) => panic!("StyleEngine update failed: {error}"),
                };
                heap_scope.DeferCollection();
                drop(heap_scope);
                if style_complete {
                    // Source: core/paint/image_painter.cc:73-86. The focused
                    // HTMLAreaElement takes part in image-map focus painting
                    // without a LayoutObject; its query-only style is
                    // resolved before its LayoutImage's input is exported.
                    if let Some(area) = interaction.focused_element.filter(|area| {
                        area.Index(document.GetDocument()).is_some_and(|node| {
                            document.GetDocument().Node(node).IsHTMLElement("area")
                        })
                    }) {
                        let area_id = area.Id();
                        let mut heap_scope = foundation::LayoutHeapScope::new();
                        style_engine
                            .UpdateForElement(&mut document, area)
                            .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
                        heap_scope.DeferCollection();
                        if document.GetDocument().ImageMapAreaHasPotentialPath(area_id) {
                            document
                                .GetDocumentMut()
                                .InvalidateImageMapPaintOwnerForAreaId(area_id);
                        }
                    }
                }
            }
            // HTML DidRecalcStyle runs after the DOM/style borrows are
            // released and before attachment; no script runs here.
            if style_complete {
                dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
            }
            // CSSFontSelector::WillUseFontData reaches FontCache
            // synchronously in Chromium. Style recorded pure misses; the
            // Page completes them now. Only a consumed metric (ex, ch, a
            // measured width) needs another style pass.
            let metrics_pending = doc.style.borrow_mut().TakeFontMetricsPending();
            let font_completion = self.CompleteSystemFontQueries(doc);
            if !style_complete && !font_completion.changed {
                panic!("native custom style has no usable font after completing its source queries");
            }
            if style_complete && (!font_completion.changed || !metrics_pending) {
                trace.set("font_style_retries", font_style_retries as f64);
                break;
            }
            font_style_retries += 1;
            let invalidated = doc
                .document
                .borrow_mut()
                .GetDocumentMut()
                .InvalidateStylesForFontMetrics();
            trace.set("font_metric_style_invalidations", invalidated as f64);
        }
        {
            let document = doc.document.borrow();
            let stats = &document.GetDocument().StyleState().stats;
            trace.set("resolved_nodes", stats.resolved_nodes as f64);
            trace.set("changed_nodes", stats.changed_nodes as f64);
            trace.set("rule_sets_built", stats.rule_sets_built as f64);
        }
        lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::StyleClean);
        // PostStyleUpdateScope::ApplyAnimations -> CSSAnimations::
        // MaybeApplyPendingUpdate: the elements whose animation list or
        // @keyframes rule changed in this recalc start, update or cancel
        // their CSS animations. A first sample takes part in the animation
        // cascade, so the Document is restyled once more; an unchanged
        // definition produces no Document mutation, so this converges.
        if self.ApplyPendingCSSAnimationUpdate(frame, doc) {
            self.UpdateFrameStyle(frame, doc);
        }
    }

    /// CSSAnimations::MaybeApplyPendingUpdate for `doc`'s pending
    /// CSSAnimationUpdate (css_animations.cc), then the compositor half
    /// (CompositorAnimations: cancel or restart the cc KeyframeModels whose
    /// animation changed). Returns whether the Document's animated style
    /// changed.
    fn ApplyPendingCSSAnimationUpdate(&self, frame: &LocalFrame, doc: &FrameDocument) -> bool {
        let update = doc.style.borrow_mut().TakePendingAnimationUpdate();
        if update.IsEmpty() {
            return false;
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyCSSAnimationUpdate");
        let output = {
            let mut animations = doc.animation_engine.borrow_mut();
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

    /// FontCache's platform lookups for the misses `doc`'s style and
    /// layout recorded (FontEngine::CompleteSystemQueries through the
    /// Page's one platform provider). The frame's ConstraintSpace keeps
    /// the canonical catalog Layout reads until Layout reads it only from
    /// its FontEngineHandle.
    fn CompleteSystemFontQueries(&self, doc: &FrameDocument) -> font_engine::system::FontCompletion {
        let Some(engine) = doc.constraints.borrow().font_engine.clone() else {
            return Default::default();
        };
        let completion = engine
            .with_mut(|engine| engine.CompleteSystemQueries(&mut **self.system_fonts.borrow_mut()))
            .expect("host font response must match its pending request and version");
        if completion.changed {
            doc.constraints.borrow_mut().fonts = engine.with_mut(|engine| engine.ResolvedFaces());
        }
        completion
    }

    /// LayoutEmbeddedContent::UpdateGeometry -> FrameView::SetFrameRect /
    /// LocalFrameView::SetLayoutSizeInternal for `frame`: the content-box
    /// size its owner's LayoutObject has in the parent's layout becomes the
    /// frame's viewport, followed by Document::
    /// MediaQueryAffectingValueChanged(kViewport). A frame without an owner
    /// element is the local root, whose viewport the host sets. Returns
    /// whether the size changed; None while the owner has no LayoutObject
    /// (a display:none iframe has no LocalFrameView size).
    fn UpdateFrameViewSize(&self, frame: &LocalFrame, doc: &FrameDocument) -> Option<bool> {
        let Some(owner) = frame.state.Owner() else {
            return Some(false);
        };
        // The parent LayoutView's objects read their nodes on the parent
        // document's sequence (LayoutObject::GetNode).
        let size = self.FrameTree().WithParentLayout(frame, |layout| {
            layout
                .Query()
                .Output()
                .and_then(|output| output.Node(owner.Id()))
                .and_then(|node| node.EmbeddedChildFrameSize())
        })?;
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        let changed = doc.view.size.replace(size) != size;
        if !changed && doc.layout.borrow().Query().Output().is_some() {
            return Some(false);
        }
        let media = {
            let mut constraints = doc.constraints.borrow_mut();
            constraints.available_size = layout::values::Size {
                width: size.width() as f64,
                height: size.height() as f64,
            };
            constraints.viewport = Some(layout::values::ViewportGeometry {
                size: layout::values::IntSize {
                    width: size.width(),
                    height: size.height(),
                },
                ..Default::default()
            });
            FrameMediaFactsFor(
                &constraints,
                self.preferred_color_scheme.get(),
                self.forced_colors.get(),
            )
        };
        // LocalFrameView::SetLayoutSizeInternal -> Document::
        // MediaQueryAffectingValueChanged(kViewport): the frame's
        // StyleEngine takes the new MediaValues (and ignores an unchanged
        // value).
        let invalidation = doc.style.borrow_mut().Apply(
            &mut doc.document.borrow_mut(),
            style::mutation::StyleMutation::FrameMediaChanged(&media),
        );
        if changed || invalidation.style {
            lifecycle.ScheduleVisualUpdate();
        }
        Some(changed)
    }

    /// The scroll step of `doc`'s layout: the scrollers whose resident
    /// PaintLayerScrollableArea took a new offset since the last lifecycle
    /// (ScrollableArea::SetScrollOffset / DidCompositorScroll, which
    /// enqueued their scroll events and marked them
    /// SetNeedsPaintPropertyUpdate; paint_layer_scrollable_area.cc:427-509).
    /// No offset is replayed: Layout refreshes only those areas' paint
    /// properties on its resident result (O(scrollers)), unless another
    /// pending input needs layout, and the local root's Paint then updates
    /// the scroll translations directly (PaintArtifactCompositor::
    /// DirectlyUpdateScrollOffsetTransform). An offset cc already applied
    /// needs no Paint at all when nothing else changed.
    fn UpdateFrameScrollOffsets(&self, doc: &FrameDocument) -> FrameScrollUpdate {
        if !doc.document.HasPendingScrollUpdates() {
            return FrameScrollUpdate::None;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateFrameScrollOffsets");
        trace.set("pending_scrolls", doc.document.PendingScrollUpdateCount() as f64);
        let document::PendingScrollUpdates {
            updates,
            compositor_owned,
        } = doc.document.TakePendingScrollUpdates();
        let scrollers: Vec<u64> = updates.iter().map(|update| update.node_id).collect();
        let style_impact = doc.document.borrow().GetStyleImpact();
        // A pending tree or layout change replaces the resident geometry;
        // the offsets are already on their areas, so that layout covers
        // them (PaintLayerScrollableArea::UpdateScrollOffset never
        // invalidates layout).
        let resident_paint_current = doc.layout.borrow().GetLayoutResult().is_some_and(|result| {
            PaintFragmentCursor::TryFromHandle(result.Handle()).is_some()
        });
        if style_impact.layout || style_impact.reattach || !resident_paint_current {
            trace.set("impact_rejected", 1.0);
            doc.document.borrow_mut().InvalidateLayoutGeometry();
            doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
            return FrameScrollUpdate::Layout;
        }
        // CullRectUpdater's admission (cull_rect_updater.cc,
        // CullRect::HasScrolledEnough), per scroller through its own box.
        let admission = {
            let owner = doc.document.borrow();
            self.paint_engine.borrow().ScrollCullRectAdmission(
                &doc.layout.borrow(),
                owner.GetDocument(),
                &scrollers,
            )
        };
        let Some(admission) = admission.filter(|admission| admission.all_resident) else {
            trace.set("scroller_not_resident", 1.0);
            doc.document.borrow_mut().InvalidateLayoutGeometry();
            doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
            return FrameScrollUpdate::Layout;
        };
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.EnsureStateAtMost(dom::document_lifecycle::LifecycleState::StyleClean);
        lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InPerformLayout);
        let scroll = {
            // CullRectUpdater may rebuild paint properties while scrolling;
            // cppgc does not collect when that call returns.
            let mut heap_scope = foundation::LayoutHeapScope::new();
            heap_scope.DeferCollection();
            let owner = doc.document.borrow();
            doc.layout
                .borrow_mut()
                .Update(
                    owner.GetDocument(),
                    Until::Scroll {
                        offset_only: true,
                        refresh_cull_rect: admission.refresh_cull_rect,
                    },
                )
                .scroll
                .expect("Until::Scroll reports its scroll outcome")
        };
        lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::AfterPerformLayout);
        lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
        // Why the retained-geometry direct path was not taken
        // (layout::lifecycle::ScrollLayoutFallback discriminant).
        trace.set("scroll_layout_fallback", scroll.FallbackTraceValue());
        let Some(update) = scroll.update else {
            lifecycle.ScheduleLayout();
            doc.document.borrow_mut().InvalidateLayoutGeometry();
            return FrameScrollUpdate::Layout;
        };
        let retained = update == ScrollLayoutUpdate::RetainedGeometry;
        trace.set("retained_geometry", retained as u8 as f64);
        let other_work_pending = !style_impact.IsEmpty() || {
            let owner = doc.document.borrow();
            let pending = owner.GetDocument().StyleState();
            pending.all_dirty || !pending.changes.is_empty()
        };
        if !retained {
            // A cull-rect refresh relaid out paint inputs: Paint re-records
            // what the new rect admits.
            if style_impact.IsEmpty() {
                doc.document.borrow_mut().InvalidatePaint();
            }
            return FrameScrollUpdate::Retained;
        }
        if !self.IsMainDocument(doc) || other_work_pending {
            // The update's PrePaint walk visits the areas' dirty paint
            // properties (the local root's Paint walks a child
            // LocalFrameView; pending style or paint work records anyway).
            return FrameScrollUpdate::Retained;
        }
        if compositor_owned {
            // cc's active tree already shows the offset
            // (SyncedScrollOffset retires the reflected delta when the
            // BeginMainFrame finishes): the resident geometry and the
            // committed artifact stay current.
            trace.set("compositor_geometry_only", 1.0);
            CommitRetainedPaintLifecycle(&lifecycle);
            return FrameScrollUpdate::Retained;
        }
        // PaintLayerScrollableArea::UpdateScrollOffset's dirty scroll
        // translation: Paint's next Update applies the offset directly and
        // records nothing when that succeeds.
        let _consumed_by_paint = self.ApplyPaintMutation(paint::PaintMutation::ScrollOffsetChanged);
        FrameScrollUpdate::Retained
    }

    /// Whether `doc`'s resident layout result is current for `purpose`
    /// after its style step, so no layout runs: the lifecycle never left
    /// LayoutClean (a layout input rewinds it, LocalFrameView::
    /// SetNeedsLayout), no element or text input a LayoutObject reads is
    /// pending, and the result is paint-ready when PrePaint consumes it.
    fn FrameLayoutCurrent(&self, doc: &FrameDocument, purpose: LayoutUpdateKind) -> bool {
        let owner = doc.document.borrow();
        let document = owner.GetDocument();
        if document.Lifecycle().GetState() < dom::document_lifecycle::LifecycleState::LayoutClean
            || document.HasPendingGeometryInputs()
        {
            return false;
        }
        let layout = doc.layout.borrow();
        match purpose {
            // Geometry for a synchronous reader: the Document's impact stays
            // accumulated until Paint commits, so only the lifecycle and the
            // pending element inputs decide.
            LayoutUpdateKind::Layout => layout.Query().Output().is_some(),
            // PrePaint consumes the resident result's paint inputs: any
            // impact since the last Paint or a geometry-only result (a forced
            // layout to LayoutClean) still needs Layout's paint-input step.
            LayoutUpdateKind::Paint => {
                owner.GetStyleImpact().IsEmpty()
                    && layout.GetLayoutResult().is_some_and(|result| {
                        PaintFragmentCursor::TryFromHandle(result.Handle()).is_some()
                    })
            }
        }
    }

    // cpp: local_frame_view.cc LocalFrameView::UpdateLayout; style_engine.cc:
    // 3865-3950 and container_query_evaluator.cc:369-385 for the container
    // queries. LocalFrameView::UpdateLayout for `frame`'s Document `doc`:
    // Document::UpdateStyleAndLayoutTree's layout-tree stage, then Layout to
    // `purpose` with Layout choosing its scope (paint-only inputs, clean
    // early return, provisional font pass). Chromium interleaves a sized
    // container's descendant style recalc with its layout; this assembly
    // lays out the whole document, so style and layout repeat until the
    // published container sizes are unchanged. Returns whether layout
    // advanced.
    fn UpdateFrameLayout(&self, frame: &LocalFrame, doc: &FrameDocument, purpose: LayoutUpdateKind) -> bool {
        // Source: PaintLayerScrollableArea::UserInputScrollable. Fullscreen is
        // DOM state; Layout owns the scrollbar policy. Only the document-level
        // fact crosses (Fullscreen::FullscreenElementChanged).
        let fullscreen_blocks_layout_view_scroll = {
            let owner = doc.document.borrow();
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
        doc.constraints
            .borrow_mut()
            .fullscreen_element_blocks_layout_view_scroll = fullscreen_blocks_layout_view_scroll;
        let mut observed_container_sizes = HashSet::new();
        let mut updated = false;
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        loop {
            #[cfg(test)]
            doc.full_layout_lifecycles
                .set(doc.full_layout_lifecycles.get() + 1);
            loop {
                lifecycle.EnsureStateAtMost(dom::document_lifecycle::LifecycleState::StyleClean);
                {
                    // LayoutObjectTreeBuilder::Attach creates the object
                    // before HTMLInputElement::AttachLayoutTree runs: the
                    // tree is synchronized first, then the borrows are
                    // released for the attachment callbacks, and Layout
                    // consumes the same attached tree afterwards.
                    let _trace = browser_tracing::span("layout", "Page.SynchronizeLayoutTree");
                    let mut layout = doc.layout.borrow_mut();
                    let mut document = doc.document.borrow_mut();
                    // Kept: the frame's ConstraintSpace still carries its
                    // environment to Layout (R11 ConstraintSpace removal,
                    // unfinished); Layout rejects an unchanged space.
                    document.EmitConstraints(&doc.constraints.borrow(), |owner, mutation| {
                        layout.Apply(owner, mutation);
                    });
                    document.UpdateLayoutTree(&mut layout, &doc.interaction_state.borrow());
                }
                dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
                lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InPerformLayout);
                let mut font_passes = 0usize;
                loop {
                    let result = {
                        let mut heap_scope = foundation::LayoutHeapScope::new();
                        heap_scope.DeferCollection();
                        let owner = doc.document.borrow();
                        doc.layout
                            .borrow_mut()
                            .Update(owner.GetDocument(), Until::Settled(purpose))
                    };
                    updated |= result.updated;
                    if !result.font_pending {
                        break;
                    }
                    // FontCache answers inside Blink's layout; here the
                    // provisional pass recorded its misses and published
                    // nothing. Complete them and let Layout finish on the
                    // same resident result, reshaping what changed.
                    font_passes += 1;
                    let completion = self.CompleteSystemFontQueries(doc);
                    if completion.changed {
                        let owner = doc.document.borrow();
                        let mut layout = doc.layout.borrow_mut();
                        layout.Apply(owner.GetDocument(), LayoutMutation::FontFallbackChanged);
                        if completion.bindings_changed {
                            layout.Apply(owner.GetDocument(), LayoutMutation::FontCatalogChanged);
                        }
                    }
                }
                browser_tracing::instant(
                    "layout",
                    "Page.LayoutFontPasses",
                    &[("passes", font_passes as f64)],
                );
                lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::AfterPerformLayout);
                lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
                doc.view.DidLayout();
                // FontFaceSetDocument's ready font responses (MemoryCache
                // included), applied at the host boundary before the layout
                // is exposed; an outstanding load never waits here.
                let mut font_trace =
                    browser_tracing::span("lifecycle", "Page.PollPendingFontsAfterLayout");
                let completed = self.PollFrameFontsAfterLayout(frame, doc);
                font_trace.set("completed", completed as f64);
                if completed == 0 {
                    break;
                }
                let _relayout = doc.layout.borrow_mut().Apply(
                    doc.document.borrow().GetDocument(),
                    LayoutMutation::InvalidateLayoutForFontUpdates,
                );
            }
            // LocalFrameView::EnqueueScrollEvents: the scroll events the
            // layout's clamping and anchoring queued.
            self.EnqueueFrameLayoutScrollEvents(doc);
            if !doc.style.borrow().Query().HasContainerQueries() {
                return updated;
            }
            let sizes = {
                let _document_lease = LeaseLayoutDocument(&doc.document);
                doc.layout.borrow().Query().ContainerQuerySizes()
            };
            let changed = {
                let mut container_trace =
                    browser_tracing::span("lifecycle", "Page.PublishContainerSizes");
                container_trace.set("containers", sizes.len() as f64);
                let mut published = sizes.iter().map(|size| (size.node_id, size.width, size.height));
                // The cited gap (style_engine.cc:3865): Blink calls
                // UpdateStyleAndLayoutTreeForContainer from layout; here
                // style runs again when the published sizes dirtied it.
                let changed = !doc
                    .style
                    .borrow_mut()
                    .Apply(
                        &mut doc.document.borrow_mut(),
                        style::mutation::StyleMutation::ContainerSizesChangedForNodes(&mut published),
                    )
                    .is_empty();
                container_trace.set("changed", changed as u8 as f64);
                changed
            };
            if !changed {
                return updated;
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

    /// LocalFrameView::EnqueueScrollEvents after `doc`'s layout: Layout's
    /// clamping and scroll anchoring moved these areas
    /// (PaintLayerScrollableArea::UpdateScrollOffset with kClamping /
    /// kAnchoring); their scroll events are queued on the frame's own
    /// Document. This is no new scroll request and invalidates nothing; an
    /// earlier queued update of the same area is superseded.
    fn EnqueueFrameLayoutScrollEvents(&self, doc: &FrameDocument) {
        let moved = doc.layout.borrow().Scroll().TakeScrollEventTargets();
        for node_id in moved {
            let is_element = {
                let owner = doc.document.borrow();
                let document = owner.GetDocument();
                document.FindNodeById(node_id).is_some_and(|index| {
                    document.Node(index).Type() == DOMNodeType::kElement
                })
            };
            if !is_element {
                continue;
            }
            doc.document.DropPendingScrollUpdate(node_id);
            doc.document.EnqueueScrollEventForScroller(node_id);
        }
    }

    /// FontFaceSetDocument's ready font responses for `doc`, applied after
    /// its layout. Each frame's ResourceFetcher reports to its own frame's
    /// resource host: the local root's is the Page, a child frame schedules
    /// its own visual update.
    fn PollFrameFontsAfterLayout(&self, frame: &LocalFrame, doc: &FrameDocument) -> usize {
        let Some(resources) = doc.Resources() else {
            return 0;
        };
        if self.IsMainDocument(doc) {
            resources.PollPendingFonts(&mut LayoutFontResourceClient { state: self })
        } else {
            resources.PollPendingFonts(&mut FrameLayoutFontClient { frame })
        }
    }

    /// The animated paint styles this animation batch sampled for the
    /// local root (`LayoutMutation::PaintStyle` on the nodes Paint holds as
    /// deferred property updates), on the resident result. Returns whether
    /// the result is current for PrePaint without layout.
    fn UpdateAnimatedPaintInputs(&self, doc: &FrameDocument) -> bool {
        if !self.IsMainDocument(doc) {
            return false;
        }
        let impact = doc.document.borrow().GetStyleImpact();
        if !impact.paint || impact.layout || impact.reattach {
            return false;
        }
        let nodes = self.paint_engine.borrow().AnimationTargetedNodes().to_vec();
        if nodes.is_empty() {
            return false;
        }
        let owner = doc.document.borrow();
        owner.UpdateAnimatedPaintInputs(&mut doc.layout.borrow_mut(), &nodes)
    }

    /// Document::UpdateStyleAndLayout's per-Document body for `frame`'s
    /// Document `doc`, the same for the main frame and every iframe: the
    /// frame's size from its owner, style, the scroll step, and layout
    /// unless the resident result is still current for `purpose`. Returns
    /// whether layout ran; None while an iframe's owner has no LayoutObject.
    pub(crate) fn UpdateFrameStyleAndLayout(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        purpose: LayoutUpdateKind,
    ) -> Option<bool> {
        let mut trace = browser_tracing::span("layout", "Page.UpdateFrameStyleAndLayout");
        let size_changed = self.UpdateFrameViewSize(frame, doc)?;
        self.UpdateFrameStyle(frame, doc);
        let scroll = self.UpdateFrameScrollOffsets(doc);
        trace.set("scroll_retained", (scroll == FrameScrollUpdate::Retained) as u8 as f64);
        let current = !size_changed
            && (self.FrameLayoutCurrent(doc, purpose)
                || (purpose == LayoutUpdateKind::Paint && self.UpdateAnimatedPaintInputs(doc)));
        trace.set("cache_hit", current as u8 as f64);
        if current {
            // The retained geometry is the LayoutClean result PrePaint
            // starts from.
            let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
            if lifecycle.GetState() == dom::document_lifecycle::LifecycleState::StyleClean {
                lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
            }
            return Some(false);
        }
        // Layout decides whether its resident result advanced (its clean
        // early return keeps it).
        let updated = self.UpdateFrameLayout(frame, doc, purpose);
        if updated {
            // Hit testing proves a child LayoutView's prepared revision
            // against this counter (PreparedLayoutViewLifecycle::
            // PreparedRevision).
            doc.view.revision.set(doc.view.revision.get().wrapping_add(1));
        }
        Some(updated)
    }

    /// LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive from frame
    /// `parent` down, in tree order: a frame whose lifecycle updates are
    /// throttled is skipped with its subtree; every other frame runs
    /// UpdateFrameStyleAndLayout after its parent, then its children.
    pub(crate) fn UpdateChildFramesStyleAndLayout(
        &self,
        parent: u64,
        purpose: LayoutUpdateKind,
    ) -> io::Result<()> {
        let tree = self.FrameTree().clone();
        for frame in tree.Children(parent) {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            if doc.view.ShouldSkipLifecycle(&doc) {
                continue;
            }
            // An owner without a LayoutObject gives the frame no size; its
            // view is neither laid out nor painted.
            if self.UpdateFrameStyleAndLayout(&frame, &doc, purpose).is_none() {
                continue;
            }
            if doc.layout.borrow().GetLayoutResult().is_none() {
                return Err(io::Error::other("child LayoutView result required"));
            }
            self.UpdateChildFramesStyleAndLayout(frame.state.Identity(), purpose)?;
        }
        Ok(())
    }

    /// LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive from the local
    /// root: the main frame's step, then every child frame's in tree order.
    pub(crate) fn UpdateStyleAndLayoutRecursive(&self, purpose: LayoutUpdateKind) -> io::Result<()> {
        let tree = self.FrameTree().clone();
        let main = tree.main_frame.clone();
        let doc = self.MainDocument();
        self.UpdateFrameStyleAndLayout(&main, &doc, purpose);
        if doc.layout.borrow().GetLayoutResult().is_none() {
            return Err(io::Error::other("the local root's LayoutView has no result"));
        }
        self.UpdateChildFramesStyleAndLayout(tree.root, purpose)
    }
}

/// DocumentLifecycle after a rendering update whose Paint had nothing to
/// record for the Document (its committed PaintArtifact stays current, or
/// PaintArtifactCompositor updated the scroll or animation properties
/// directly): the Document reaches kPaintClean through the phases it
/// skipped (LocalFrameView::RunPrePaintLifecyclePhase /
/// RunPaintLifecyclePhase advance it once per update).
pub(super) fn CommitRetainedPaintLifecycle(lifecycle: &dom::document_lifecycle::DocumentLifecycle) {
    use dom::document_lifecycle::LifecycleState::*;
    if lifecycle.GetState() == StyleClean {
        lifecycle.AdvanceTo(LayoutClean);
    }
    if matches!(lifecycle.GetState(), LayoutClean | CompositingInputsClean) {
        lifecycle.AdvanceTo(InPrePaint);
        lifecycle.AdvanceTo(PrePaintClean);
    }
    if lifecycle.GetState() == PrePaintClean {
        lifecycle.AdvanceTo(InPaint);
        lifecycle.AdvanceTo(PaintClean);
    }
}

/// MediaValuesCachedData for a frame (MediaValuesCachedData::FromFrame over
/// the frame's FrameMediaFacts), for the resource selectors that evaluate
/// media against a frame's ConstraintSpace.
pub(crate) fn MediaValuesForLayout(
    constraints: &ConstraintSpace,
    preferred_color_scheme: style::PreferredColorScheme,
    forced_colors: style::media_queries::forced_colors::ForcedColors,
) -> style::media_queries::MediaValuesCachedData {
    style::media_queries::MediaValuesCachedData::FromFrame(&FrameMediaFactsFor(
        constraints,
        preferred_color_scheme,
        forced_colors,
    ))
}
