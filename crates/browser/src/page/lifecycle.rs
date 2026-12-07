//! The Page's rendering lifecycle entry points, one place for the calls the
//! engines ask for. `FrameLifecycleHost` is the frame view (Blink LocalFrameView) each bound Document's
//! `DocumentLifecycle` reaches for Document::UpdateStyleAndLayout* (Blink
//! LocalFrameView): every frame, the main frame included, runs the same
//! per-frame style and layout step, its ancestors first.

use super::*;
use super::frame_api::FrameDocumentRef;
use super::local_frame::LocalFrame;
use std::rc::Rc;

/// The Layout step: layout-tree attachment, layout to a stage, paint-data
/// publication and the scroll-only layout path the lifecycle runs.
pub(crate) mod layout_step;
/// The Style step: media values, font metrics, style environment and the
/// style bindings the lifecycle installs.
pub(crate) mod style_step;
/// The font route: FontPending completed through the platform provider.
pub(crate) mod font_step;

/// The frame view (Blink LocalFrameView) of one frame and its Document, the
/// main frame's included. Every frame runs the same Document::
/// UpdateStyleAndLayout* steps (`PageState::UpdateFrameStyle`,
/// `PageState::UpdateStyleAndLayoutForFrame`), its ancestors first.
pub(super) struct FrameLifecycleHost(FrameDocumentRef);

impl FrameLifecycleHost {
    /// LocalFrame::SetView for the Document `lifecycle` belongs to: the view
    /// of `frame` bound to that Document.
    pub(super) fn Install(
        frame: FrameDocumentRef,
        lifecycle: &dom::document_lifecycle::DocumentLifecycle,
    ) {
        lifecycle.SetUpdateHost(Rc::new(Self(frame)));
    }

    /// Document::UpdateStyleAndLayout for `frame`'s current Document.
    fn UpdateStyleAndLayoutForFrame(frame: &LocalFrame) {
        if let Some(page) = frame.Page() {
            page.UpdateStyleAndLayoutForFrameOrFail(frame.state.Identity());
        }
    }
}

#[allow(non_snake_case)]
impl dom::document_lifecycle::DocumentUpdateHost for FrameLifecycleHost {
    fn UpdateStyleAndLayoutTree(&self) {
        // Document::UpdateStyleAndLayoutTree is style and layout-tree only
        // (document.cc:2630-2670): it runs no layout, so it also serves a
        // display:none iframe. Only the frame's current Document updates.
        let Some((frame, doc)) = self.0.CurrentOwners() else {
            return;
        };
        if let Some(page) = frame.Page() {
            page.UpdateFrameStyle(&frame, &doc);
        }
    }
    fn UpdateStyleAndLayout(&self) {
        let Some((frame, _)) = self.0.CurrentOwners() else {
            return;
        };
        Self::UpdateStyleAndLayoutForFrame(&frame);
    }
    // Document::UpdateStyleAndLayoutForNode (document.cc): a detached node
    // has no LayoutObject and must not flush its Document's lifecycle.
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        let Some((frame, doc)) = self.0.CurrentOwners() else {
            return;
        };
        let connected = {
            let owner = doc.document.borrow();
            let tree = owner.GetDocument();
            tree.IsActive()
                && tree
                    .FindNodeById(node_id)
                    .is_some_and(|index| tree.IsConnectedToDocument(index))
        };
        if connected {
            Self::UpdateStyleAndLayoutForFrame(&frame);
        }
    }
}

/// LocalFrameView::UpdateLifecycleToPrePaintClean for the root document: the
/// read barrier hit testing takes before its resident layer query. Commits a
/// pending LayoutSelection, publishes paint data and runs PrePaint over the
/// root and child frames; records no display list and publishes no frame.
/// `None` when the document has no layout to prepare.
#[allow(non_snake_case)]
pub(super) fn UpdateLifecycleToPrePaintClean(state: &Rc<PageState>) -> Option<()> {
    // LocalFrameView's pre-paint lifecycle commits FrameSelection's
    // pending LayoutSelection before context-menu queries read the native
    // per-LayoutText selection bits and endpoint offsets.
    let pending_selection = state
        .main.Current().editing
        .selections
        .layout_selection
        .borrow()
        .HasPendingSelection();
    if pending_selection {
        let selection = PageMouseFrameGeometry::CurrentSelection(&state);
        let current_main = state.main.Current();
        let document = current_main.document.borrow();
        interaction::embedder::editing::CommitLayoutSelectionForFocus(
            document.GetDocument(),
            &mut state.main.Current().layout.borrow_mut(),
            selection,
            false,
        );
    }
    let resident_hit_test_ready = {
        let current_main = state.main.Current();
        let layout = current_main.layout.borrow();
        layout
            .GetLayoutResult()
            .and_then(|result| PaintFragmentCursor::TryFromHandle(result.Handle()))
            .is_some_and(|fragments| {
                // PrePaint clears the flags of every object it visits
                // (pre_paint_tree_walk.cc:1584-1585), so a descendant
                // hit-test bit left on the LayoutView means a resident
                // node below changed its layout or wheel-handler region
                // after the last walk. Run PrePaint first, as
                // UpdateLifecycleToPrePaintClean would.
                !fragments
                    .PaintData()
                    .paint
                    .LivePrePaintInvalidation()
                    .is_some_and(|bits| bits.descendant_hit_test_inputs())
                    && state
                        .paint_engine
                        .borrow()
                        .Query()
                        .ResidentHitTest(fragments)
                        .is_some()
            })
    };
    // LayoutView::HitTest updates the same LocalFrameView lifecycle to
    // PrePaintClean before its resident layer query. This records no
    // display list and publishes no CompositorFrame.
    if state.DocumentLifecycle().GetState()
        < dom::document_lifecycle::LifecycleState::PrePaintClean
        || state.FrameTree().NeedsLifecycle()
        || !resident_hit_test_ready
    {
        let current_main = state.main.Current();
        let mut layout = current_main.layout.borrow_mut();
        if !crate::page::lifecycle::layout_step::PublishPaintDataWithEngine(
            &mut layout,
            &mut state.main.Current().document.borrow_mut(),
            &state.main.Current().interaction_state.borrow(),
        ) {
            return None;
        }
        drop(layout);
        // LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive for the
        // child frames, in tree order, then the frames PrePaint walks.
        state
            .UpdateChildFramesStyleAndLayout(state.FrameTree().root, LayoutUpdateKind::Paint)
            .ok()?;
        let children = state.FrameTree().CollectPaintFrames().ok()?;
        {
            let current_main = state.main.Current();
            let layout = current_main.layout.borrow();
            // LayoutView::GetPhysicalFragment(0), borrowed for this PrePaint.
            let output = layout
                .GetLayoutResult()
                ?;
            let child_layouts = children
                .iter()
                .map(|child| child.runtime.layout.borrow())
                .collect::<Vec<_>>();
            let child_outputs =
                super::local_frame::FrameTree::ChildLayoutResults(&child_layouts);
            let child_documents =
                super::local_frame::FrameTree::ChildDocuments(&children);
            let views = super::local_frame::FrameTree::PaintInputs(
                &output,
                &layout,
                &children,
                &child_layouts,
                &child_outputs,
                &child_documents,
            );
            let current_main = state.main.Current();
            let dom = current_main.document.borrow();
            state.SyncVisualViewportPaintState();
            // The PrePaint below consumes the dirty bits Paint marks for
            // the new blocking wheel targets; nothing is scheduled.
            let _consumed_by_pre_paint = state.ApplyPaintMutation(
                paint::PaintMutation::BlockingWheelEventHandlersChanged(
                    super::local_frame_scroll::InteractionScrollOwner::Main(&state)
                        .BlockingWheelTargets(),
                ),
            );
            // PublishPaintDataWithEngine drains the pending typed layout
            // mutations before proving that the resident geometry can be
            // retained. That drain is allowed to schedule layout and
            // rewind the Document from LayoutClean to StyleClean. Only
            // advance the retained-geometry lifecycle after every input
            // refresh has completed and the paint output exists.
            if state.DocumentLifecycle().GetState()
                == dom::document_lifecycle::LifecycleState::StyleClean
            {
                state
                    .DocumentLifecycle()
                    .AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
            }
            // LocalFrameView::UpdateAllLifecyclePhasesExceptPaint: a
            // kPrePaintClean read barrier; no Paint continues this walk.
            let lifecycle = PagePaintLifecycle(state.DocumentLifecycle());
            state.paint_engine.borrow_mut().Update(
                paint::PaintUpdateInput {
                    layout: &output,
                    dom: dom.GetDocument(),
                    frames: Some(views.as_slice()),
                    editing: Default::default(),
                    lifecycle: Some(&lifecycle),
                    document: None,
                },
                paint::Until::PrePaint,
            );
        }
        drop(children);
    }
    Some(())
}

/// The Page's lifecycle update for one rendering opportunity
/// (LocalFrameView::UpdateLifecyclePhases and the browser's frame update):
/// style, layout, paint and the commit to the compositor, in pipeline order.
/// BeginMainFrame (page/begin_frame.rs) and every synchronous update call it.
impl Page {
    // cpp: browser/browser.cc:1731-1745
    pub(super) fn UpdateFrameAndStartVisibleDeferredImages(&mut self) -> io::Result<()> {
        self.UpdateFrameIfNeeded()?;
        let _trace = browser_tracing::span("lifecycle", "Page.StartVisibleDeferredImages");
        self.StartVisibleDeferredImages()?;
        Ok(())
    }

    pub(super) fn UpdateFrameIfNeeded(&mut self) -> io::Result<()> {
        // An ordinary task with a BeginFrameSource does not run the document
        // lifecycle: it only schedules the rendering opportunity
        // (Document::ScheduleLayoutTreeUpdate -> LocalFrameView::
        // ScheduleAnimation; third_party/blink/renderer/core/dom/
        // document.cc:2500-2521, core/frame/local_frame_view.cc:3906-3914). The post-lifecycle
        // steps below belong to that lifecycle update
        // (LocalFrameView::RunPostLifecycleSteps -> ComputeIntersections;
        // ValidationMessageClientImpl::UpdatePrePaint), so a deferred task
        // turn leaves them to the BeginMainFrame that runs it.
        let lifecycle_deferred = self.LifecycleDeferredForBeginFrame();
        self.UpdateFrameIfNeededInternal()?;
        if lifecycle_deferred {
            self.ScheduleDueIntersectionObservation();
            return Ok(());
        }
        self.RunResizeObserverSteps()?;
        // LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
        // DidLayout (local_frame_view.cc:1894-1920): document.fonts.ready.
        if let Some(scripts) = self.scripts.as_ref() {
            scripts.FontFaceSetDidLayout();
        }
        // LocalFrameView::RunPaintLifecyclePhase pushes the artifact of every
        // lifecycle update that painted, also outside BeginMainFrame.
        let artifact = self.CurrentPaintArtifact().map(|artifact| Arc::clone(&artifact));
        if let Some(artifact) = artifact {
            let _trace = browser_tracing::span("lifecycle", "Page.PushPaintArtifactToCompositor");
            self.state.PushPaintArtifactAfterLifecycle(&artifact)?;
        }
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateValidationMessage");
            self.state.UpdateValidationMessage();
        }
        let _trace = browser_tracing::span("lifecycle", "Page.UpdateIntersections");
        self.state.FrameTree().UpdateIntersections()
    }

    /// LocalFrameView::UpdateLifecyclePhasesInternal's ResizeObserver loop
    /// (local_frame_view.cc:2563-2610, 2636-2639): after the lifecycle,
    /// the root Window's NotifyResizeObservers delivers the observations
    /// deeper than the last delivered depth; a delivery may dirty style or
    /// layout, so the lifecycle runs again until nothing is delivered (the
    /// depth limit ends it, reporting the loop-limit error once and
    /// scheduling the next frame). Then the limit is cleared. The re-run
    /// lifecycle also paints (Blink repeats style, layout and pre-paint
    /// only).
    fn RunResizeObserverSteps(&mut self) -> io::Result<()> {
        if self.scripts.is_none() {
            return Ok(());
        }
        let _trace = browser_tracing::span("lifecycle", "Page.NotifyResizeObservers");
        loop {
            let steps = self.scripts.as_mut().unwrap().NotifyResizeObservers();
            match steps {
                webapi::dom_bindings::ResizeObserverSteps::Delivered => {
                    self.UpdateFrameIfNeededInternal()?;
                }
                webapi::dom_bindings::ResizeObserverSteps::LoopLimit => {
                    // LocalFrameView::ScheduleAnimation.
                    self.state.dirty.set(true);
                    self.state.scroll_only.set(false);
                    self.state.animation_begin_frame_requested.set(true);
                    self.RequestBeginFrameIfNeeded();
                    break;
                }
                webapi::dom_bindings::ResizeObserverSteps::Settled => break,
            }
        }
        if let Some(scripts) = self.scripts.as_ref() {
            scripts.ClearResizeObserverLimit();
        }
        Ok(())
    }

    /// IntersectionObserverController::ScheduleIntersectionObserverForDocument
    /// and a delayed observer's next update both end in
    /// LocalFrameView::ScheduleAnimation (intersection_observer_controller.cc,
    /// local_frame_view.cc). Once the domain's deadline is due and its posted
    /// observer tasks have run, request that rendering opportunity; the
    /// BeginMainFrame's post-lifecycle step computes the intersections.
    fn ScheduleDueIntersectionObservation(&mut self) {
        let domain = self.state.FrameTree();
        let Some(deadline) = domain.intersection_deadline.get() else {
            return;
        };
        if deadline > std::time::Instant::now() || !domain.intersection_tasks.borrow().is_empty() {
            return;
        }
        domain.intersection_deadline.set(None);
        self.state.animation_begin_frame_requested.set(true);
        self.RequestBeginFrameIfNeeded();
    }

    /// FrameCaret's appearance inputs changed outside the rendering lifecycle:
    /// caret_blink_timer_ fired (FrameCaret::CaretBlinkTimerFired), or the
    /// selection, focused element or drag caret moved
    /// (FrameSelection::DidSetSelectionDeprecated ->
    /// ScheduleVisualUpdateForPaintInvalidationIfNeeded;
    /// third_party/blink/renderer/core/editing/frame_caret.cc,
    /// frame_selection.cc). Only then does a deferred task turn update the
    /// caret; every other caret update belongs to the BeginMainFrame.
    fn CaretAppearanceNeedsUpdate(&self) -> bool {
        let current_main = self.state.main.Current();
        let editing = &current_main.editing;
        editing
            .caret
            .borrow()
            .NextBlinkDeadline()
            .is_some_and(|deadline| deadline <= std::time::Instant::now())
            || editing.selections.Revision() != self.selection_revision
            || self.state.main.Current().interaction_state.borrow().focused_element != self.caret_focused_node
            || editing.drag_caret.borrow().paint_state().is_some()
            || self.interaction.Query().DragCaretSelection().is_some()
    }

    // Blink's CancelAnimationOnCompositor / restart of a changed compositor
    // animation, synchronously on the main AnimationHost in this lifecycle.
    fn ApplyPendingPropertyAnimationRemovals(&mut self) -> io::Result<()> {
        let removals =
            std::mem::take(&mut *self.state.main.Current().pending_property_animation_removals.borrow_mut());
        let mut mutated = false;
        for identity in removals {
            mutated |= self.state.ApplySourcePropertyAnimation(
                layerize::commit::animation::PropertyAnimationMutation::Remove { identity },
            )?;
        }
        if mutated {
            self.DidMutateMainCompositor()?;
        }
        Ok(())
    }

    fn ApplyPendingPropertyAnimationReplacements(&mut self) -> io::Result<()> {
        let replacements = std::mem::take(
            &mut *self
                .state
                .main.Current().pending_property_animation_replacements
                .borrow_mut(),
        );
        let mut mutated = false;
        for replacement in replacements {
            mutated |= self.state.ApplySourcePropertyAnimation(replacement)?;
        }
        if mutated {
            self.DidMutateMainCompositor()?;
        }
        Ok(())
    }

    fn InstallCompositorPropertyAnimations(
        &mut self,
        bindings: &[paint::artifact::CompositedAnimationPropertyBinding],
    ) -> io::Result<()> {
        let mut trace =
            browser_tracing::span("animation", "Animation.InstallCompositorPropertyAnimations");
        let candidates = self.state.main.Current().animation_engine.borrow().CompositorCandidates();
        trace.set("bindings", bindings.len() as f64);
        trace.set("candidates", candidates.len() as f64);
        for candidate in &candidates {
            let mut transform = false;
            let mut opacity = false;
            for curve in &candidate.curves {
                match curve {
                    animation::CompositorPropertyCurve::Transform(_) => transform = true,
                    animation::CompositorPropertyCurve::Opacity(_) => opacity = true,
                }
            }
            browser_tracing::instant(
                "animation",
                "Animation.CompositorCandidate",
                &[
                    ("node_id", candidate.key.node_id as f64),
                    ("list_index", candidate.key.list_index as f64),
                    ("generation", candidate.generation as f64),
                    ("transform", transform as u8 as f64),
                    ("opacity", opacity as u8 as f64),
                ],
            );
        }
        for binding in bindings {
            browser_tracing::instant(
                "animation",
                "Animation.CompositorBinding",
                &[
                    ("node_id", binding.node_id as f64),
                    (
                        "property",
                        match binding.property {
                            paint::artifact::CompositedAnimationProperty::Transform => 1.0,
                            paint::artifact::CompositedAnimationProperty::Opacity => 2.0,
                        },
                    ),
                    ("element_id", binding.element_id.GetInternalValue() as f64),
                ],
            );
        }
        let mut planned = BTreeSet::new();
        let mut installed = Vec::new();
        let mut mutations = Vec::new();
        let mut missing_candidate = 0usize;
        let mut ambiguous_candidate = 0usize;
        let mut duplicate_binding = 0usize;
        let mut already_installed = 0usize;
        let mut unsupported_mutation = 0usize;
        for binding in bindings {
            let property = CompositedPropertyKey(binding.property);
            let mut matching = candidates.iter().filter(|candidate| {
                candidate.key.node_id == binding.node_id
                    && candidate
                        .curves
                        .iter()
                        .any(|curve| CompositedPropertyKey::FromCurve(curve) == property)
            });
            let Some(candidate) = matching.next() else {
                missing_candidate += 1;
                continue;
            };
            // Blink's effect stack owns composition when multiple animations
            // target one property. Until that translated owner is connected,
            // leave the ambiguous property on the document sequence.
            if matching.next().is_some() {
                ambiguous_candidate += 1;
                continue;
            }
            if !planned.insert((candidate.key, property)) {
                duplicate_binding += 1;
                continue;
            }
            let identity = CompositorAnimationIdentity(candidate.effect_id, property);
            if self
                .state
                .main.Current().compositor_driven_animations
                .borrow()
                .get(&(candidate.key, property))
                .is_some_and(|current| {
                    current.identity == identity
                        && current.generation == candidate.generation
                        && current.element_id == binding.element_id.GetInternalValue()
                })
            {
                already_installed += 1;
                continue;
            }
            let start_time = candidate.sample_time.map(|sample_time| {
                self.state
                    .compositor_executor.TimeTicks(sample_time)
                    - scroll_animation::TimeDelta::Microseconds(
                        (candidate.local_time * 1_000_000.0) as i64,
                    )
            });
            let Some((property, mutation)) =
                CompositorPropertyAnimationMutation(candidate, binding, start_time)
            else {
                unsupported_mutation += 1;
                continue;
            };
            mutations.push(mutation);
            installed.push((
                candidate.key,
                property,
                CompositorAnimationInstallation {
                    identity,
                    generation: candidate.generation,
                    element_id: binding.element_id.GetInternalValue(),
                },
            ));
        }
        trace.set("missing_candidate", missing_candidate as f64);
        trace.set("ambiguous_candidate", ambiguous_candidate as f64);
        trace.set("duplicate_binding", duplicate_binding as f64);
        trace.set("already_installed", already_installed as f64);
        trace.set("unsupported_mutation", unsupported_mutation as f64);
        // CompositorAnimations::StartAnimationOnCompositor on the main
        // AnimationHost in this lifecycle task; the KeyframeModels and the
        // property-tree element ids travel in the same commit.
        let mut applied = Vec::with_capacity(installed.len());
        for (mutation, installation) in mutations.into_iter().zip(installed) {
            if self.state.ApplySourcePropertyAnimation(mutation)? {
                applied.push(installation);
            }
        }
        if !applied.is_empty() {
            self.DidMutateMainCompositor()?;
        }
        trace.set("installed", applied.len() as f64);
        for (key, property, installation) in applied {
            self.state
                .main.Current().animation_engine
                .borrow_mut()
                .SetCompositorDriven(key, [property.CSSPropertyName().to_owned()]);
            self.state
                .main.Current().compositor_driven_animations
                .borrow_mut()
                .insert((key, property), installation);
        }
        Ok(())
    }

    pub(super) fn UpdateFrameIfNeededInternal(&mut self) -> io::Result<()> {
        if !self.external_compositor {
            // Single-thread compositing: the tasks posted to the in-process
            // compositor task runner run as main-thread tasks
            // (widget_input_handler_manager.cc:1257-1258).
            loop {
                let task = self.state.compositor_task_runner.borrow().TakeTask();
                match task {
                    Some(CompositorThreadTask::ImplInput(input)) => self.RouteImplInput(input)?,
                    Some(_) => unreachable!("only input-handler requests run in process"),
                    None => break,
                }
            }
        }
        if self
            .state
            .main_compositor_mutated_outside_lifecycle
            .replace(false)
        {
            self.DidMutateMainCompositor()?;
        }
        // Blink's lifecycle remains on the Oilpan-owning thread through
        // PrePaint and Paint. Caret geometry can reshape a text slice while
        // recording paint, so the managed allocation boundary cannot end at
        // LayoutDocumentWithEngine.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateFrameIfNeeded");
        trace.set("dirty", self.state.dirty.get() as u8 as f64);
        trace.set("presented", 0.0);
        // ScrollableArea::DidCompositorScroll commits the native offset before
        // the rendering lifecycle publishes its retained paint properties.
        // A caret geometry query in between would observe the newer DOM scalar
        // and force an unpublished LayoutResult, replacing the canonical
        // fragment owner for an otherwise property-only scroll. Defer only
        // that caret update until the typed scroll mutation has reached the
        // resident LayoutNG result; ordinary frames keep their existing order.
        let defer_caret_for_scroll = self.state.main.Current().document.HasPendingScrollUpdates();
        // FrameSelection::UpdateAppearance runs in the lifecycle
        // (LocalFrameView::PerformPostLayoutTasks -> FrameSelection::
        // DidLayout). A task turn whose lifecycle is deferred only services
        // the caret's own blink timer and selection/focus scheduling.
        if !defer_caret_for_scroll
            && (!self.LifecycleDeferredForBeginFrame() || self.CaretAppearanceNeedsUpdate())
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateCaret");
            self.UpdateCaret(false);
        }
        if self.DeferLifecycleForBeginFrame() {
            trace.set("deferred_for_begin_frame", 1.0);
            return Ok(());
        }
        if !self.state.dirty.get() {
            if let Some(frame) = &mut self.frame {
                frame.compositor_scroll_sequence = self.processed_compositor_scroll_sequence;
            }
            trace.set("clean", 1.0);
            return Ok(());
        }
        // Document::RenderingHasBegun (document.h:2147): once the first frame is
        // presented, Blink no longer consults the render-blocking or
        // renderable-root gates (a document-tree search for <body>), so a
        // presented Page neither evaluates nor traces them.
        let rendering_gate_needed = self.frame.is_none();
        let rendering_blocked = if rendering_gate_needed {
            let document_committed = self.loader_engine.Query().HasCommittedDocument();
            let render_blocking_resources = !self
                .state
                .main.Current().document
                .borrow()
                .GetDocument()
                .HaveRenderBlockingResourcesLoaded();
            let renderable_root = self.state.main.Current().document.HasRenderableRoot();
            trace.set("document_committed", document_committed as u8 as f64);
            trace.set(
                "render_blocking_resources",
                render_blocking_resources as u8 as f64,
            );
            if browser_tracing::enabled() {
                if let Some(manager) = self
                    .state
                    .main.Current().document
                    .borrow()
                    .GetDocument()
                    .GetRenderBlockingResourceManager()
                {
                    let (styles, scripts, font_preloads, imperative_fonts, expect_links) =
                        manager.borrow().DebugPendingCounts();
                    trace.set("render_blocking_styles", styles as f64);
                    trace.set("render_blocking_scripts", scripts as f64);
                    trace.set("render_blocking_font_preloads", font_preloads as f64);
                    trace.set("render_blocking_imperative_fonts", imperative_fonts as f64);
                    trace.set("render_blocking_expect_links", expect_links as u8 as f64);
                }
            }
            trace.set("renderable_root", renderable_root as u8 as f64);
            !document_committed || render_blocking_resources || !renderable_root
        } else {
            false
        };
        if rendering_blocked {
            self.state
                .FrameTree()
                .MainFrameView()
                .lifecycle_updates_throttled
                .set(true);
            trace.set("rendering_ready", 0.0);
            return Ok(());
        }
        self.state
            .FrameTree()
            .MainFrameView()
            .lifecycle_updates_throttled
            .set(false);
        trace.set("rendering_ready", 1.0);
        // Source: HTMLCanvasElement::Paint / CanvasRenderingContext::
        // PaintRenderingResultsToCanvas. Snapshot at the rendering-opportunity
        // boundary so Layout/Paint consume one immutable front buffer for the
        // complete lifecycle and never call back into WebAPI during replay.
        {
            let _trace = browser_tracing::span("lifecycle", "Page.SnapshotCanvasPaintResources");
            let canvases = self
                .state
                .main.Current().document
                .borrow()
                .GetDocument()
                .SnapshotCanvasPaintResources();
            self.state.constraints.borrow_mut().canvases = canvases.into();
        }
        let profile = browser_tracing::profile_input().then(std::time::Instant::now);
        // Resource completions are separate Page tasks. An offset-only input
        // must not synchronously decode images or dispatch unrelated load
        // listeners before presenting its already committed paint artifact.
        // Subsequent task turns continue polling those completions normally.
        let retained_input_only = (self.state.scroll_only.get()
            || self.state.paint_resources_dirty.get())
            && !self.state.FrameTree().NeedsLifecycle()
            && self.frame.is_some()
            && !self.editing_paint_dirty
            && !self.document_image_environment_dirty
            && self.state.main.Current().styles_resolved.get()
            && self.state.main.Current().document.borrow().GetStyleImpact().IsEmpty();
        trace.set("retained_input_only", retained_input_only as u8 as f64);
        if !retained_input_only {
            // Blink runs resource completion callbacks as ordinary tasks.
            // A rendering opportunity may discover references and resolve
            // already-applied style mutations, but it must not synchronously
            // poll/decode unrelated network completions. This keeps the
            // compositor active tree drawable while BeginMainFrame is busy.
            self.ResolveStylesAndLoadResources(0)?;
        }
        {
            let _trace = browser_tracing::span("lifecycle", "Page.ApplyPendingPropertyAnimations");
            self.ApplyPendingPropertyAnimationReplacements()?;
            self.ApplyPendingPropertyAnimationRemovals()?;
        }
        {
            let _trace = browser_tracing::span("lifecycle", "Page.SynchronizeNonVisualStyleOwners");
            self.state.SynchronizeNonVisualStyleOwners();
        }
        let resources_done = profile.map(|start| start.elapsed());
        let reused_recordings = self.state.ApplyPendingScrollUpdates(self.frame.as_mut());
        trace.set("scroll_records_reused", reused_recordings as u8 as f64);
        let scroll_done = profile.map(|start| start.elapsed());
        if defer_caret_for_scroll {
            self.UpdateCaret(false);
        }
        // A retained resource mutation may admit a document image after the
        // display list has already recorded its concrete use-site container.
        // Chromium resolves SVGImageForContainer before publishing that
        // PaintRecord. Do not take the resource-only fast path until every
        // recorded container has an exact producer-owned variant; the normal
        // Paint pass below will configure the missing variants and re-record.
        let document_image_update_requires_repaint = self
            .frame
            .as_ref()
            .is_some_and(|frame| !frame.document_image_records_complete);
        // A context can be created after the canvas element's first paint.
        // The retained display list then has no resource dependency to update;
        // run HTMLCanvasPainter once to install its DrawImage record. Clear
        // snapshots are included deliberately so the next draw can remain a
        // resource-only update.
        let canvas_update_requires_repaint = self.CurrentPaintArtifact().is_some_and(|artifact| {
            self.state
                .constraints
                .borrow()
                .canvases
                .iter()
                .any(|canvas| {
                    artifact
                        .image_dependencies
                        .dependencies(canvas.resource_id)
                        .is_empty()
                })
        });
        let paint_resource_update_requires_repaint =
            document_image_update_requires_repaint || canvas_update_requires_repaint;
        trace.set(
            "paint_resource_update_requires_repaint",
            paint_resource_update_requires_repaint as u8 as f64,
        );
        // A CSSOM flush already brought native geometry up to date even when
        // the document's frame impact remains pending until Paint commits.
        let revision = self
            .state
            .main.Current().document
            .borrow()
            .GetMeasurementGeometryRevision();
        let published_layout_revision = self.state.main.Current().layout_revision.get();
        let layout_revision_current = published_layout_revision == Some(revision);
        let layout_output_current = self.state.main.Current().layout.borrow().Query().Output().is_some();
        let measurement_trace = browser_tracing::span("lifecycle", "Page.MeasurementInputsMatch");
        let measurement_inputs_match = layout_revision_current
            && layout_output_current
            && crate::page::lifecycle::layout_step::MeasurementInputsMatch(
                &self.state.main.Current().layout.borrow(),
                &mut self.state.main.Current().document.borrow_mut(),
                &self.state.main.Current().interaction_state.borrow(),
            );
        drop(measurement_trace);
        let layout_geometry_current =
            layout_revision_current && layout_output_current && measurement_inputs_match;
        browser_tracing::instant(
            "lifecycle",
            "Page.LayoutGeometryDecision",
            &[
                ("document_revision", revision as f64),
                (
                    "published_revision",
                    published_layout_revision.unwrap_or(u64::MAX) as f64,
                ),
                (
                    "layout_revision_current",
                    layout_revision_current as u8 as f64,
                ),
                ("layout_output_current", layout_output_current as u8 as f64),
                (
                    "measurement_inputs_match",
                    measurement_inputs_match as u8 as f64,
                ),
            ],
        );
        trace.set(
            "resident_fragments_before_layout",
            self.state
                .main.Current().layout
                .borrow()
                .GetLayoutResult()
                .is_some() as u8 as f64,
        );
        browser_tracing::instant(
            "layout",
            "Page.LayoutFragmentOwnership",
            &[
                ("stage", 0.0),
                (
                    "resident",
                    self.state
                        .main.Current().layout
                        .borrow()
                        .GetLayoutResult()
                        .is_some() as u8 as f64,
                ),
            ],
        );
        let paint_only_style = layout_geometry_current
            || (self.frame.is_some() && {
                let impact = self.state.main.Current().document.borrow().GetStyleImpact();
                impact.paint && !impact.layout && !impact.reattach
            });
        trace.set("paint_only_style", paint_only_style as u8 as f64);
        let frame_present = self.frame.is_some();
        let presented_layout_current = self.PresentedFrameHasCurrentLayoutResult();
        let style_impact_empty = self.state.main.Current().document.borrow().GetStyleImpact().IsEmpty();
        let local_frame_lifecycle_pending = self.state.FrameTree().NeedsLifecycle();
        browser_tracing::instant(
            "lifecycle",
            "Page.FrameRetentionDecision",
            &[
                ("frame_present", frame_present as u8 as f64),
                (
                    "presented_layout_current",
                    presented_layout_current as u8 as f64,
                ),
                ("editing_paint_dirty", self.editing_paint_dirty as u8 as f64),
                (
                    "document_image_environment_dirty",
                    self.document_image_environment_dirty as u8 as f64,
                ),
                (
                    "layout_geometry_current",
                    layout_geometry_current as u8 as f64,
                ),
                ("style_impact_empty", style_impact_empty as u8 as f64),
                (
                    "paint_resource_repaint",
                    paint_resource_update_requires_repaint as u8 as f64,
                ),
                (
                    "local_frame_lifecycle_pending",
                    local_frame_lifecycle_pending as u8 as f64,
                ),
                ("scroll_records_reused", reused_recordings as u8 as f64),
                ("scroll_only", self.state.scroll_only.get() as u8 as f64),
            ],
        );
        // A child frame with pending style, layout or paint keeps the root
        // from retaining its artifact: the retained display list would skip
        // that frame's lifecycle (LocalFrameView::UpdateLifecyclePhases runs
        // every non-throttled local frame).
        if frame_present
            && presented_layout_current
            && !local_frame_lifecycle_pending
            && !self.editing_paint_dirty
            && !self.document_image_environment_dirty
            && layout_geometry_current
            && style_impact_empty
            && !paint_resource_update_requires_repaint
        {
            trace.set("frame_retained", 1.0);
            self.state.CommitRetainedPaintLifecycle();
            if self.state.paint_resources_dirty.get() {
                self.state.PublishPaintResources();
                trace.set("paint_resources_updated", 1.0);
            }
            // Keep the host's presentation/lifecycle contract while reusing
            // the existing fragments and display list for an ineffective edit.
            if let Some(start) = profile {
                eprintln!(
                    "page-lifecycle-profile resources_ms={:.3} scroll_layout_paint_ms={:.3} layout_ms=0 paint_ms=0 total_ms={:.3} reused=true scroll_records_reused={}",
                    resources_done.unwrap().as_secs_f64() * 1000.0,
                    (scroll_done.unwrap() - resources_done.unwrap()).as_secs_f64() * 1000.0,
                    start.elapsed().as_secs_f64() * 1000.0,
                    reused_recordings
                );
            }
            let frame = self.frame.as_mut().unwrap();
            self.state.MarkLayoutCurrent();
            frame.sequence += 1;
            frame.compositor_scroll_sequence = self.processed_compositor_scroll_sequence;
            self.state.scroll_only.set(false);
            self.state.dirty.set(false);
            self.state.main.Current().document.borrow_mut().DidCommitPaint();
            if let Some(scripts) = &mut self.scripts {
                scripts.DidPaint();
            }
            self.state.chrome_client.borrow_mut().DidPresentFrame(
                frame,
                &self
                    .state
                    .CurrentPaintArtifact()
                    .expect("committed frame has a PaintController artifact"),
            );
            trace.set("presented", 1.0);
            self.UpdateCursor();
            return Ok(());
        }
        // Geometry cleanliness authorizes reuse of native layout only. A
        // rendering update must materialize current paint inputs; no old
        // exported tree can stand in for changed SVG resources or style.
        let layout_output_reused = layout_geometry_current;
        trace.set("layout_output_reused", layout_output_reused as u8 as f64);
        let animation_paint_nodes = if paint_only_style {
            self.state
                .paint_engine
                .borrow()
                .AnimationTargetedNodes()
                .to_vec()
        } else {
            Vec::new()
        };
        // Keep Chromium's last committed fragment snapshot resident until DOM
        // synchronization classifies the mutation. Tree/constraint mutations
        // invalidate it inside LayoutEngine; a single subtree update retains
        // it so native layout can replace only that native fragment subtree.

        trace.set(
            "targeted_animation_paint",
            (!animation_paint_nodes.is_empty()) as u8 as f64,
        );
        let paint_only_current = paint_only_style && {
                let current_main = self.state.main.Current();
                let mut layout = current_main.layout.borrow_mut();
                if animation_paint_nodes.is_empty() {
                    crate::page::lifecycle::layout_step::PublishPaintDataWithEngine(
                        &mut layout,
                        &mut self.state.main.Current().document.borrow_mut(),
                        &self.state.main.Current().interaction_state.borrow(),
                    )
                } else {
                    crate::page::lifecycle::layout_step::RefreshTargetedPaintDataWithEngine(
                        &mut layout,
                        &self.state.main.Current().document.borrow(),
                        &animation_paint_nodes,
                    )
                }
            };
        trace.set(
            "paint_only_geometry_reused",
            paint_only_current as u8 as f64,
        );
        // LocalFrameView and LayoutObject share one resident FragmentData
        // lifecycle: the root fragment stays on Layout's LayoutView, and
        // PrePaint/Paint below borrow it (LayoutView::GetPhysicalFragment).
        let layout_advanced = if paint_only_current {
            true
        } else {
            trace.set("full_layout", 1.0);
            let layout_advanced = self
                .state
                .LayoutWithContainerQueries(LayoutUpdateKind::Paint);
            assert!(
                self.state.main.Current().layout.borrow().GetLayoutResult().is_some(),
                "successful layout has fragments"
            );
            layout_advanced
        };
        // A paint-only style update resolves at StyleClean, then
        // PublishPaintDataWithEngine proves that the resident LayoutResult is
        // still the current geometry and exports its refreshed paint inputs.
        // That successful proof is the retained-geometry equivalent of the
        // LayoutClean transition performed by LayoutWithContainerQueries.
        // Commit it before any late paint preparation can enter PrePaint.
        if self.state.DocumentLifecycle().GetState()
            == dom::document_lifecycle::LifecycleState::StyleClean
        {
            self.state
                .DocumentLifecycle()
                .AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
        }
        trace.set("layout_advanced", layout_advanced as u8 as f64);
        let layout_done = profile.map(|start| start.elapsed());
        if !layout_advanced
            && !self.state.FrameTree().NeedsLifecycle()
            && self.frame.is_some()
            && !self.editing_paint_dirty
            && !self.document_image_environment_dirty
            && !paint_resource_update_requires_repaint
        {
            // LayoutView::UpdateLayout proved the native tree and exported
            // FragmentData clean. Chromium does not run PrePaint/Paint again
            // for the duplicate viewport task; return the transferred owner
            // to LocalFrameView and keep its committed display list.
            trace.set("layout_clean_frame_retained", 1.0);
            self.state.CommitRetainedPaintLifecycle();
            let fragments = self.state.ResidentLayoutResultHandle();
            let frame = self.frame.as_mut().unwrap();
            frame.fragments = fragments;
            if self.state.paint_resources_dirty.get() {
                self.state.PublishPaintResources();
                trace.set("paint_resources_updated", 1.0);
            }
            if let Some(start) = profile {
                let elapsed = start.elapsed();
                eprintln!(
                    "page-lifecycle-profile resources_ms={:.3} scroll_layout_paint_ms={:.3} layout_ms={:.3} paint_ms=0 total_ms={:.3} reused=true layout_clean=true scroll_records_reused={}",
                    resources_done.unwrap().as_secs_f64() * 1000.0,
                    (scroll_done.unwrap() - resources_done.unwrap()).as_secs_f64() * 1000.0,
                    (layout_done.unwrap() - scroll_done.unwrap()).as_secs_f64() * 1000.0,
                    elapsed.as_secs_f64() * 1000.0,
                    reused_recordings
                );
            }
            self.state.MarkLayoutCurrent();
            frame.sequence += 1;
            frame.compositor_scroll_sequence = self.processed_compositor_scroll_sequence;
            self.state.scroll_only.set(false);
            self.state.dirty.set(false);
            self.state.main.Current().document.borrow_mut().DidCommitPaint();
            self.state.paint_resources_dirty.set(false);
            if let Some(scripts) = &mut self.scripts {
                scripts.DidPaint();
            }
            self.state.chrome_client.borrow_mut().DidPresentFrame(
                frame,
                &self
                    .state
                    .CurrentPaintArtifact()
                    .expect("committed frame has a PaintController artifact"),
            );
            trace.set("presented", 1.0);
            self.UpdateCursor();
            return Ok(());
        }
        self.ReconcileResponsiveAutoSizes()?;
        // The blocking wheel registry and the paint-resource notifications
        // set dirty bits on the resident LayoutObjects (through
        // LayoutMutation::EventRegistry and NotifyPaintResourcesChanged);
        // PrePaint reads them at each visit, so nothing is republished.
        self.state.main.Current().blocking_wheel_registry_dirty.set(false);
        let document_image_trace =
            browser_tracing::span("lifecycle", "Page.ConfigureDocumentImageContainers");
        self.ConfigureDocumentImageContainers()?;
        drop(document_image_trace);
        let editing_trace = browser_tracing::span("lifecycle", "Page.CommitEditingState");
        // LocalFrameView::RunPrePaintLifecyclePhase commits FrameSelection's
        // pending LayoutSelection after Layout and before fragment Paint input
        // is consumed. Synchronous pointer queries use the same commit as a
        // read barrier, but the last event in a drag has no following query;
        // keep the rendering lifecycle as the authoritative commit point.
        let pending_layout_selection = self
            .state
            .main.Current().editing
            .selections
            .layout_selection
            .borrow()
            .HasPendingSelection();
        if pending_layout_selection {
            let selection = PageMouseFrameGeometry::CurrentSelection(&self.state);
            let current_main = self.state.main.Current();
            let document = current_main.document.borrow();
            let committed =
                interaction::embedder::editing::CommitLayoutSelectionForFocus(
                    document.GetDocument(),
                    &mut self.state.main.Current().layout.borrow_mut(),
                    selection,
                    false,
                );
            trace.set("layout_selection_committed", committed as u8 as f64);
        }
        self.state.main.Current().document.borrow().EmitEditingState(
            self.state.main.Current().editing.clone(),
            |document, mutation| {
                self.state
                    .main.Current().layout
                    .borrow_mut()
                    .Apply(document, mutation);
            },
        );
        drop(editing_trace);
        let prepare_trace = browser_tracing::span("lifecycle", "Page.PreparePaintInputs");
        // EventHandlerRegistry's blocking wheel targets feed the PrePaint that
        // runs next in this lifecycle (PaintPropertyTreeBuilder reads
        // LocalFrameView's blocking wheel event handler state while building
        // hit-test data); that PrePaint consumes the dirty bits Paint marks,
        // so Page schedules nothing for them.
        let _consumed_by_pre_paint =
            self.state
                .ApplyPaintMutation(paint::PaintMutation::BlockingWheelEventHandlersChanged(
                    local_frame_scroll::InteractionScrollOwner::Main(&self.state)
                        .BlockingWheelTargets(),
                ));
        // LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive for the child
        // frames: the same per-frame step as the root's, in tree order, each
        // after its parent's layout supplied its size; then the non-throttled
        // frames Paint walks (ForAllNonThrottledLocalFrameViews).
        self.state
            .UpdateChildFramesStyleAndLayout(self.state.FrameTree().root, LayoutUpdateKind::Paint)?;
        let child_paint = self.state.FrameTree().CollectPaintFrames()?;
        drop(prepare_trace);
        // Chromium's deferred transform/opacity update is rejected whenever
        // the LayoutObject already needs a full paint-property update. A
        // document-image frame arriving while animation style is sampled is
        // the package-boundary equivalent: the retained PaintArtifact must
        // first publish the new image record, otherwise the direct property
        // update can animate a layer whose drawable content is still empty.
        // Such a frame reached Paint through `PaintMutation::ImageChanged`
        // when it arrived, and the invalidation its owners returned set
        // `paint_resources_dirty`; that dirty state is the whole gate.
        let direct_animation_update_admissible = !self.state.paint_resources_dirty.get();
        trace.set(
            "animation_direct_update_admissible",
            direct_animation_update_admissible as u8 as f64,
        );
        let direct_compositor_ready = direct_animation_update_admissible
            && !animation_paint_nodes.is_empty()
            && {
                // B5 gate: PaintArtifactCompositor::DirectlyUpdate* needs the
                // main half to hold a resident PaintArtifact, in both
                // presentation modes.
                let ready = self.state.HasResidentPaintArtifact();
                if child_paint.is_empty() {
                    trace.set("animation_paint_nodes", animation_paint_nodes.len() as f64);
                    trace.set("animation_child_paint", child_paint.len() as f64);
                    trace.set("animation_direct_compositor_ready", ready as u8 as f64);
                }
                ready
            };
        if !direct_compositor_ready {
            // LocalFrameView::RemoveAllPendingUpdates (local_frame_view.cc:
            // 5527): this update's Layout output is not the targeted
            // paint-data refresh of the pending nodes, a document-image frame
            // must reach the recording first, or PaintArtifactCompositor has
            // no artifact to update directly. The full PrePaint walk of this
            // update supersedes the pending set.
            let _superseded = self
                .state
                .ApplyPaintMutation(paint::PaintMutation::CancelDeferredPropertyUpdates);
        }
        // RunPaintLifecyclePhase with the PaintController held open: the
        // document-image containers this recording names are configured below
        // before the commit (Until::PaintRecorded). With pending deferred
        // updates Paint's PrePaint starts with
        // LocalFrameView::ExecuteAllPendingUpdates (pre_paint_tree_walk.cc:109)
        // and returns their values before recording.
        let mut recorded = self.state.RecordPaintKeepingCycleOpen(&child_paint);
        if let Some(update) = recorded.composited_animation_update.take() {
            // PaintArtifactCompositor::DirectlyUpdate* in this lifecycle task,
            // on the main half (S1b-8). A rejected node is not an error: as in
            // Blink, it keeps kChangedOnlySimpleValues and this lifecycle's
            // full Paint updates PAC (paint_property_tree_builder.cc;
            // local_frame_view.cc:2965-2975,3348).
            let directly_updated = self
                .state
                .DirectlyUpdateCompositedAnimationProperties(&update);
            self.DidMutateMainCompositor()?;
            trace.set(
                "composited_animation_direct_update_rejected",
                (!directly_updated) as u8 as f64,
            );
            if directly_updated {
                trace.set("composited_animation_property_update", 1.0);
                // Blink snapshots eligible keyframes once, binds them to the
                // compositor element id published by PrePaint, and lets cc
                // tick the active property tree thereafter. The first direct
                // update supplies that canonical binding; later BeginFrames
                // no longer sample the same property on the document thread.
                // The property values above were written first, so the same
                // commit carries both (animation_host.cc:485-518).
                self.InstallCompositorPropertyAnimations(&update.bindings)?;
                self.state.CommitRetainedPaintLifecycle();
                let fragments = self.state.ResidentLayoutResultHandle();
                let frame = self.frame.as_mut().unwrap();
                frame.fragments = fragments;
                frame.compositor_scroll_sequence = self.processed_compositor_scroll_sequence;
                self.state.MarkLayoutCurrent();
                self.state.main.Current().document.borrow_mut().DidCommitPaint();
                // Ends the rendering update in Paint too: the pending set and
                // the PrePaint retained for a continuation are dropped
                // (PaintMutation::CancelDeferredPropertyUpdates).
                self.state
                    .ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
                self.state.scroll_only.set(false);
                self.state.dirty.set(false);
                // PaintArtifactCompositor::DirectlyUpdateCompositedOpacityValue
                // and DirectlyUpdateTransform never enter Blink's paint
                // lifecycle.  In particular, they must not run the post-paint
                // IntersectionObserver/ResizeObserver update: doing so turns a
                // compositor-only animation into synchronous geometry queries
                // and a document-wide Layout paint-data publication every
                // frame.  The ordinary Paint paths below remain the sole
                // owners of PageScripts::DidPaint.
                self.UpdateCursor();
                return Ok(());
            }
            // Rejected: continue this rendering update's Paint from the
            // PrePaint that Paint retained.
            recorded = self.state.RecordPaintKeepingCycleOpen(&child_paint);
        }
        debug_assert!(recorded.composited_animation_update.is_none());
        let candidates_trace = browser_tracing::span("lifecycle", "Page.CompositorAnimationNodes");
        let compositor_animation_nodes = self
            .state
            .main.Current().animation_engine
            .borrow()
            .CompositorCandidates()
            .into_iter()
            .map(|candidate| candidate.key.node_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        drop(candidates_trace);
        let full_paint_animation_bindings;
        let paint_output = {
            trace.set("full_paint", 1.0);
            let paint_document_image_trace =
                browser_tracing::span("lifecycle", "Page.ConfigurePaintDocumentImageContainers");
            let document_image_requirements = self
                .state
                .paint_engine
                .borrow()
                .Artifact()
                .expect("successful paint has artifact")
                .DocumentImageContainerRequirements();
            let rerecord =
                self.ConfigurePaintDocumentImageContainers(document_image_requirements)?;
            drop(paint_document_image_trace);
            if rerecord {
                // Background, mask and border-image target sizes are owned by
                // Paint geometry. Re-record once after their typed SVG
                // variants arrive so every display item names its exact key.
                self.state.RecordPaintKeepingCycleOpen(&child_paint);
            }
            // End the held PaintController cycle (kPaintClean); its commit
            // validates the clients of the root and every child LayoutView.
            let update = self
                .state
                .UpdatePaintWithChildFrames(&child_paint, paint::Until::Paint);
            // The bindings of the compositor KeyframeModels to the property
            // nodes this Paint committed.
            full_paint_animation_bindings = self
                .state
                .paint_engine
                .borrow()
                .CompositedAnimationPropertyBindings(&compositor_animation_nodes);
            update
                .output
                .expect("Until::Paint commits the held recording")
        };
        let commit_trace = browser_tracing::span("lifecycle", "Page.CommitPaintToLayout");
        self.state
            .FrameTree()
            .CommitPaint(child_paint);
        let fragments = self.state.ResidentLayoutResultHandle();
        let artifact = paint_output.IntoArtifact();
        drop(commit_trace);
        self.state
            .MainWindowPerformanceTiming()
            .EventTimingSource()
            .OnPaintFinished();
        trace.set(
            "resident_fragments_after_paint",
            self.state
                .main.Current().layout
                .borrow()
                .GetLayoutResult()
                .is_some() as u8 as f64,
        );
        browser_tracing::instant(
            "layout",
            "Page.LayoutFragmentOwnership",
            &[
                ("stage", 1.0),
                (
                    "resident",
                    self.state
                        .main.Current().layout
                        .borrow()
                        .GetLayoutResult()
                        .is_some() as u8 as f64,
                ),
            ],
        );
        if let Some(start) = profile {
            let elapsed = start.elapsed();
            eprintln!(
                "page-lifecycle-profile resources_ms={:.3} scroll_layout_paint_ms={:.3} layout_ms={:.3} paint_ms={:.3} total_ms={:.3} reused=false layout_output_reused={}",
                resources_done.unwrap().as_secs_f64() * 1000.0,
                (scroll_done.unwrap() - resources_done.unwrap()).as_secs_f64() * 1000.0,
                (layout_done.unwrap() - scroll_done.unwrap()).as_secs_f64() * 1000.0,
                (elapsed - layout_done.unwrap()).as_secs_f64() * 1000.0,
                elapsed.as_secs_f64() * 1000.0,
                layout_output_reused
            );
        }
        let use_counter_trace = browser_tracing::span("lifecycle", "Page.CountPaintUseCounters");
        let document_image_records_complete = artifact.HasExactDocumentImageContainerRecords();
        self.state.CountPaintUseCounters(&artifact);
        // Layout's commit returned the committed artifact handle for these
        // inspections only; PaintEngine keeps the artifact (local_frame_view.cc:
        // 3185-3227), Page stores no reference to it.
        drop(artifact);
        drop(use_counter_trace);
        let frame = PageFrame {
            compositor_scroll_sequence: self.processed_compositor_scroll_sequence,
            sequence: self
                .frame
                .as_ref()
                .map_or(self.previous_document_frame_sequence + 1, |f| {
                    f.sequence + 1
                }),
            fragments,
            document_image_records_complete,
        };
        // Native geometry remains current after presentation. Bindings borrow
        // that output directly; no measurement holder retains the paint tree.
        self.state.MarkLayoutCurrent();
        self.frame = Some(frame);
        self.loader_engine.Apply(loader::LoaderMutation::DidBeginRendering).expect("loader input cannot fail");
        self.editing_paint_dirty = false;
        self.document_image_environment_dirty = false;
        // LocalFrameView::PerformPostLayoutTasks marks hover dirty. The
        // synthetic move is deliberately deferred to BeginFrame so script
        // cannot re-enter the layout that just completed.
        self.hover_state_dirty = self.cursor_position.is_some();
        let commit_trace = browser_tracing::span("lifecycle", "Page.DidCommitPaint");
        self.state.main.Current().document.borrow_mut().DidCommitPaint();
        self.state.paint_resources_dirty.set(false);
        self.state
            .ApplyAnimationMutation(animation::AnimationMutation::CommitPaint);
        self.state.scroll_only.set(false);
        self.state.dirty.set(false);
        drop(commit_trace);
        if let Some(scripts) = &mut self.scripts {
            let _trace = browser_tracing::span("lifecycle", "Page.ScriptsDidPaint");
            scripts.DidPaint();
        }
        {
            let _trace = browser_tracing::span("lifecycle", "Page.DidPresentFrame");
            let artifact = self
                .state
                .CurrentPaintArtifact()
                .expect("committed frame has a PaintController artifact");
            self.state
                .chrome_client
                .borrow_mut()
                .DidPresentFrame(self.frame.as_ref().unwrap(), &artifact);
        }
        // The complete PaintArtifact must enter the Page-domain compositor
        // before its KeyframeModels. This is the package-boundary form of
        // Chromium's single main-frame commit: the element ids above name the
        // property nodes in this exact artifact, never the retired tree.
        self.InstallCompositorPropertyAnimations(&full_paint_animation_bindings)?;
        trace.set("presented", 1.0);
        let _cursor_trace = browser_tracing::span("lifecycle", "Page.UpdateCursor");
        self.UpdateCursor();
        Ok(())
    }
}

/// Document::UpdateStyleAndLayout* for every frame's Document, the main
/// frame's included (Blink LocalFrameView::UpdateLifecyclePhases runs the
/// same steps for each local frame): style recalc, layout with container
/// queries, and the layout barriers synchronous readers take. The rendering
/// update and FrameLifecycleHost call them; the root wrappers
/// (`ResolveStyles`, `LayoutWithContainerQueries`, `EnsureLayoutOutput`) are
/// the same steps over the main frame.
impl PageState {
    /// Document::UpdateStyleAndLayoutTreeForElement (document.cc:2933-2954): the
    /// Page's one style update, then the element's ensured style when it is
    /// outside the flat tree (Element::EnsureComputedStyle).
    pub(super) fn UpdateStyleAndLayoutTreeForNode(&self, node: dom::Node) {
        self.ResolveStyles();
        let current_main = self.main.Current();
        let mut document = current_main.document.borrow_mut();
        let Some(element) = node.AsElement(document.GetDocument()) else {
            return;
        };
        let mut heap_scope = foundation::LayoutHeapScope::new();
        self.main.Current().style
            .borrow_mut()
            .UpdateForElement(&mut document, element)
            .unwrap_or_else(|error| panic!("computed style ensure failed: {error}"));
        heap_scope.DeferCollection();
    }

    // cpp: browser/browser.cc:1748-1758
    /// The main frame's style update (`UpdateFrameStyle` over the local
    /// root's Document).
    pub(super) fn ResolveStyles(&self) {
        let main_frame = self.FrameTree().main_frame.clone();
        self.UpdateFrameStyle(&main_frame, &self.main.Current());
    }

    /// Document::UpdateStyleAndLayoutTree's style half (document.cc:
    /// 2630-2670) for `frame`'s Document `doc`: StyleEngine::Update over the
    /// live Document, with the frame's form-control validity, interaction
    /// state and SVG <use> instances brought up to date first and the
    /// Page's CSSFontSelector completing announced font loads.
    pub(super) fn UpdateFrameStyle(&self, frame: &LocalFrame, doc: &FrameDocument) {
        // document.cc:2633-2636: a retained, stopped Document has no live View
        // to update after its Window/DocumentLoader is replaced.
        if !doc.document.borrow().GetDocument().IsActive() {
            return;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.ResolveStyles");
        // HTMLInputElement::InitializeTypeInParsing completes after the parser
        // has installed the element's initial attributes and before the first
        // style recalc can observe its UA shadow tree or control value. DOM
        // records that typed allocation fact while borrowed; release every
        // owner here before the source callback constructs the retained
        // InputType and may synchronously mutate the same document.
        dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
        if let Some(interaction) = self.FrameTree().FocusInteraction(frame.state.Identity()) {
            interaction::forms::RefreshControlValidity(
                &doc.document.Handle(),
                &interaction.FormControlState(),
            )
            .expect("Page installs native constraint-validation collaborators before Style");
        }
        // Document.cc:2786: update the dirty overscroll invoker registry before
        // active style. Initial documents have no native source graph yet.
        let has_native_style_changes = {
            let owner = doc.document.borrow();
            let pending = owner.GetDocument().StyleState();
            pending.all_dirty || !pending.changes.is_empty()
        };
        // Kept: `styles_resolved` is cleared by the Page's invalidation
        // routing (PageState::ApplyInvalidation), which only the local root's
        // Document reports to yet. A child Document's own pending style impact
        // stands in for it until its invalidations reach its frame
        // (R1 step 2); StyleEngine::Update itself skips a clean tree.
        let invalidations_routed = self.main.Is(doc);
        let cache_hit = doc.styles_resolved.get()
            && !has_native_style_changes
            && (invalidations_routed || doc.document.borrow().GetStyleImpact().IsEmpty());
        trace.set("cache_hit", cache_hit as u8 as f64);
        if cache_hit {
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
                // Document::SetFocusedElement / SetHoverElement /
                // SetActiveElement already marked the DOM; StyleEngine receives
                // the same state (Element::PseudoStateChanged). This runs inside
                // style recalc, so the Update below consumes its invalidation.
                let _ = style_engine.Apply(
                    &mut document,
                    style::mutation::StyleMutation::InteractionStateChanged(interaction),
                );
                document.GetDocumentMut().UpdateSVGUseInstances();
                // The frame's MediaValues, native theme and CSSFontSelector
                // already reached StyleEngine at their own change points
                // (AttachStyleEnvironment, MediaQueryAffectingValueChanged,
                // NativeThemeChanged); only the font selector's catalog is
                // refreshed here. Every frame's StyleEngine shares the main
                // Document's CSSFontSelector, over this frame's catalog.
                self.main.Current().StyleFontMetrics().Update(&doc.constraints.borrow());
                // Blink style resolution allocates ComputedStyle and its
                // rare-data on the document's cppgc heap before Layout begins.
                // Keep that owner-thread heap boundary in the browser assembly
                // layer; StyleEngine itself remains independent of the host
                // event loop and thread placement.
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
                    // HTMLAreaElement participates in image-map focus painting
                    // even though it has no LayoutObject and normally lives in a
                    // display:none subtree. Resolve its query-only style before
                    // exporting the associated LayoutImage's immutable input.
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

            // Native HTML DidRecalcStyle runs after releasing the canonical
            // DOM/style borrows and before attachment. Its option observers
            // register on the same document Agent; no script is run here.
            if style_complete {
                dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
            }

            // CSSFontSelector::WillUseFontData reaches FontCache synchronously
            // in Chromium. Keep Style and Layout platform-independent here:
            // Style emits pure misses and Page completes them before Layout.
            // Only metric-dependent CSS values require a style retry; an
            // ordinary font-family miss can enter Layout with its face ready.
            let metrics_pending = self.main.Current().StyleFontMetrics().TakeMetricsPending();
            let font_completion = self
                .system_fonts
                .borrow_mut()
                .CompletePass(&mut doc.constraints.borrow_mut());
            if !style_complete && !font_completion.changed {
                panic!(
                    "native custom style has no usable font after completing its source queries"
                );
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
            let state = document.GetDocument().StyleState();
            trace.set("document_nodes", document.GetDocument().NodeCount() as f64);
            trace.set("resolved_nodes", state.stats.resolved_nodes as f64);
            trace.set("changed_nodes", state.stats.changed_nodes as f64);
            trace.set("rule_sets_built", state.stats.rule_sets_built as f64);
            trace.set(
                "selector_dependency_sets_built",
                state.stats.rule_sets_built as f64,
            );
        }
        doc.styles_resolved.set(true);
        lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::StyleClean);
        // Virtual scrollbar styles depend on originating selectors/attributes
        // even when the element keeps its previous ComputedStyle identity.
        // A first sample participates in the animation cascade and therefore
        // needs one more style pass before Layout consumes the computed style.
        // An unchanged definition produces no Document mutation, so this
        // converges without polling or a page-specific delay.
        // Kept: the Page's DocumentAnimations sample only the local root's
        // Document (its animation engine and Page media); a child Document's
        // animations are not ticked yet.
        if invalidations_routed && self.SynchronizeCSSAnimations() {
            self.UpdateFrameStyle(frame, doc);
        }
    }

    /// The main frame's layout (`LayoutFrame` over the local root's
    /// Document).
    pub(super) fn LayoutWithContainerQueries(&self, purpose: LayoutUpdateKind) -> bool {
        let main_frame = self.FrameTree().main_frame.clone();
        self.LayoutFrame(&main_frame, &self.main.Current(), purpose)
    }

    // cpp: style_engine.cc:3865-3950; container_query_evaluator.cc:369-385.
    // LocalFrameView::UpdateLayout for `frame`'s Document `doc`. Chromium
    // interleaves descendant style recalc with the sized container's
    // layout. This assembly exports complete native layout batches, so advance
    // style/layout until the published content sizes are unchanged before any
    // measurement or paint consumes the batch. Returns whether layout
    // advanced.
    fn LayoutFrame(&self, frame: &LocalFrame, doc: &FrameDocument, purpose: LayoutUpdateKind) -> bool {
        // Source: PaintLayerScrollableArea::UserInputScrollable. Fullscreen is
        // retained by DOM, while Layout owns the scrollbar policy decision.
        // Publish only the document-level fact that crosses that boundary.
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
        let mut observed = std::collections::HashSet::new();
        let mut updated = false;
        let limit = doc.document.borrow().GetDocument().NodeCount() + 1;
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
        for _ in 0..limit {
            #[cfg(test)]
            doc.full_layout_lifecycles
                .set(doc.full_layout_lifecycles.get() + 1);
            let sizes = {
                loop {
                    lifecycle
                        .EnsureStateAtMost(dom::document_lifecycle::LifecycleState::StyleClean);
                    // LayoutObjectTreeBuilder::Attach creates the canonical
                    // object before HTMLInputElement::AttachLayoutTree runs.
                    // Synchronize that owner first, then release DOM/Layout
                    // borrows so the typed attachment callback can update the
                    // image loader and usage state synchronously. Layout must
                    // consume the same already-attached tree afterwards.
                    {
                        let mut layout = doc.layout.borrow_mut();
                        let mut document = doc.document.borrow_mut();
                        crate::page::lifecycle::layout_step::SynchronizeLayoutTreeWithEngine(
                            &mut layout,
                            &mut document,
                            &doc.interaction_state.borrow(),
                            &doc.constraints.borrow(),
                        );
                    }
                    dom::attribute_lifecycle::DrainAttributeLifecycle(&doc.document.Handle());
                    lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InPerformLayout);
                    updated |=
                        crate::page::lifecycle::font_step::LayoutWithSystemFontsAtStageAfterTreeSynchronization(
                            &mut doc.layout.borrow_mut(),
                            &mut doc.document.borrow_mut(),
                            &doc.interaction_state.borrow(),
                            &mut doc.constraints.borrow_mut(),
                            &mut self.system_fonts.borrow_mut(),
                            purpose,
                        );
                    lifecycle
                        .AdvanceTo(dom::document_lifecycle::LifecycleState::AfterPerformLayout);
                    lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
                    doc.view.DidLayout();
                    // Apply ready (including MemoryCache) font responses at
                    // the host boundary before exposing provisional layout.
                    // No layout/DOM borrow survives decoding or callbacks, and
                    // an outstanding network load never waits here.
                    let mut font_trace =
                        browser_tracing::span("lifecycle", "Page.PollPendingFontsAfterLayout");
                    let completed = self.PollFrameFontsAfterLayout(frame, doc);
                    font_trace.set("completed", completed as f64);
                    if completed == 0 {
                        break;
                    }
                    let _relayout = doc.layout.borrow_mut().Apply(
                        doc.document.borrow().GetDocument(),
                        layout::mutation::LayoutMutation::InvalidateLayoutForFontUpdates,
                    );
                }
                let layout = doc.layout.borrow();
                if !doc.style.borrow().Query().HasContainerQueries() {
                    drop(layout);
                    if self.ReflectFrameLayoutScrollOffsets(frame, doc) {
                        updated = true;
                        continue;
                    }
                    return updated;
                }
                let _document_lease = LeaseLayoutDocument(&doc.document);
                layout.Query().ContainerQuerySizes()
            };
            let changed = {
                let mut container_trace =
                    browser_tracing::span("lifecycle", "Page.PublishContainerSizes");
                container_trace.set("containers", sizes.len() as f64);
                let invalidation = crate::page::lifecycle::style_step::PublishContainerSizes(
                    &mut doc.style.borrow_mut(),
                    &mut doc.document.borrow_mut(),
                    &sizes,
                );
                // The cited gap (style_engine.cc:3865): Blink calls
                // UpdateStyleAndLayoutTreeForContainer from layout; Page
                // reruns style when the published sizes dirtied it.
                let changed = !invalidation.is_empty();
                container_trace.set("changed", changed as u8 as f64);
                changed
            };
            if !changed {
                if self.ReflectFrameLayoutScrollOffsets(frame, doc) {
                    updated = true;
                    continue;
                }
                return updated;
            }
            let signature = sizes
                .iter()
                .map(|s| (s.node_id, s.width.to_bits(), s.height.to_bits()))
                .collect::<Vec<_>>();
            if !observed.insert(signature) {
                break;
            }
            doc.styles_resolved.set(false);
            self.UpdateFrameStyle(frame, doc);
        }
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "container query style/layout did not converge (style_engine.cc:3865)",
        ));
    }

    /// FontFaceSetDocument's ready font responses for `doc`, applied after
    /// its layout. Each frame's ResourceFetcher reports to its own frame's
    /// resource host: the local root's is the Page, a child frame schedules
    /// its own visual update.
    fn PollFrameFontsAfterLayout(&self, frame: &LocalFrame, doc: &FrameDocument) -> usize {
        let Some(resources) = doc.Resources() else {
            return 0;
        };
        if self.main.Is(doc) {
            resources.PollPendingFonts(&mut LayoutFontResourceClient { state: self })
        } else {
            resources.PollPendingFonts(&mut FrameLayoutFontClient { frame })
        }
    }

    // Layout owns clamping after overflow/scrollbar changes and scroll
    // anchoring, on its resident ScrollableAreas. LocalFrameView::
    // EnqueueScrollEvents: enqueue the scroll events those changes queued
    // (PaintLayerScrollableArea::UpdateScrollOffset, kClamping/kAnchoring)
    // on `doc`, the frame's own Document; this is not a new scroll request
    // and must not invalidate the completed layout.
    fn ReflectFrameLayoutScrollOffsets(&self, frame: &LocalFrame, doc: &FrameDocument) -> bool {
        let moved = doc.layout.borrow().Scroll().TakeScrollEventTargets();
        for node_id in moved {
            let is_element = {
                let owner = doc.document.borrow();
                let document = owner.GetDocument();
                document.FindNodeById(node_id).is_some_and(|index| {
                    document.Node(index).Type() == dom::persistent_document::DOMNodeType::kElement
                })
            };
            if !is_element {
                continue;
            }
            // A queued request that predates this layout already moved the
            // area; never restore its superseded, unclamped offset.
            doc.document.DropPendingScrollUpdate(node_id);
            doc.document.EnqueueScrollEventForScroller(node_id);
        }
        // LocalFrameView.cc:2978 executes snap updates after converged
        // style/layout, before any Paint consumes this result. Instant scroll
        // effects use the existing mutation/lifecycle queue and repeat this
        // lifecycle when they invalidate native geometry.
        // Document.cc:3011-3025, before Paint can consume this Layout result.
        // Publish its existing measurement revision before finder reentry.
        doc.layout_revision
            .set(Some(doc.document.borrow().GetMeasurementGeometryRevision()));
        let snapshot_invalidated_style = !doc.styles_resolved.get();
        if snapshot_invalidated_style {
            self.UpdateFrameStyle(frame, doc);
        }
        snapshot_invalidated_style
    }

    /// LayoutEmbeddedContent::UpdateGeometry -> FrameView::SetFrameRect /
    /// LocalFrameView::SetLayoutSizeInternal for `frame`: the content-box
    /// size its owner's LayoutObject has in the parent's layout becomes the
    /// frame's viewport (written into its ConstraintSpace), followed by
    /// Document::MediaQueryAffectingValueChanged(kViewport). A frame without
    /// an owner element is the local root, whose viewport the host sets.
    /// Returns whether the size changed; None while the owner has no
    /// LayoutObject (a display:none iframe has no LocalFrameView size).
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
        if changed {
            lifecycle.ScheduleVisualUpdate();
        }
        if changed || doc.layout.borrow().Query().Output().is_none() {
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
            // LocalFrameView::SetLayoutSizeInternal -> Document::
            // MediaQueryAffectingValueChanged(kViewport): the frame size just
            // written reaches the frame's StyleEngine MediaValues
            // (StyleEngine ignores an unchanged value).
            let invalidation = crate::page::lifecycle::style_step::MediaQueryAffectingValueChanged(
                &mut doc.style.borrow_mut(),
                &mut doc.document.borrow_mut(),
                crate::page::lifecycle::style_step::MediaValuesForLayout(
                    &constraints,
                    self.preferred_color_scheme.get(),
                    self.forced_colors.get(),
                ),
            );
            if invalidation.style {
                doc.styles_resolved.set(false);
            }
        }
        Some(changed)
    }

    /// SelectionEditor's posted text-overflow layout invalidations for `doc`
    /// (LayoutMutation::Selection), applied before its layout. Returns
    /// whether layout was invalidated.
    fn ApplyFrameTextOverflowLayoutInvalidations(&self, doc: &FrameDocument) -> bool {
        let pending =
            std::mem::take(&mut *doc.pending_text_overflow_layout_invalidations.borrow_mut());
        if pending.is_empty() {
            return false;
        }
        let invalidated = {
            let mut layout = doc.layout.borrow_mut();
            let owner = doc.document.borrow();
            pending.into_iter().fold(false, |changed, node_id| {
                layout
                    .Apply(owner.GetDocument(), layout::mutation::LayoutMutation::Selection(
                        layout::queries::selection::SelectionMutation::InvalidateTextOverflowLayoutForNode {
                            node_id,
                        },
                    ))
                    .layout
                    || changed
            })
        };
        if invalidated {
            doc.document.borrow().GetDocument().Lifecycle().ScheduleLayout();
        }
        invalidated
    }

    /// Document::UpdateStyleAndLayout's per-Document body for `frame`'s
    /// Document `doc`, the same for the main frame and every iframe:
    /// the frame's size from its owner (UpdateFrameViewSize), style
    /// (UpdateFrameStyle, which refreshes form-control validity first), and
    /// layout unless the resident result is still current for `purpose`.
    /// Returns whether layout ran; None while an iframe's owner has no
    /// LayoutObject.
    pub(super) fn UpdateFrameStyleAndLayout(
        &self,
        frame: &LocalFrame,
        doc: &FrameDocument,
        purpose: LayoutUpdateKind,
    ) -> Option<bool> {
        let mut trace = browser_tracing::span("layout", "Page.UpdateFrameStyleAndLayout");
        let size_changed = self.UpdateFrameViewSize(frame, doc)?;
        // Kept: the local root's text-overflow invalidations run as their
        // posted task (PageState::RunTextOverflowLayoutInvalidationTasks); an
        // iframe's are applied at its next layout until those tasks reach
        // every frame (R1 step 2).
        let text_overflow_invalidated = frame.state.Owner().is_some()
            && self.ApplyFrameTextOverflowLayoutInvalidations(doc);
        self.UpdateFrameStyle(frame, doc);
        let revision = doc.document.borrow().GetMeasurementGeometryRevision();
        let geometry_current = !size_changed
            && !text_overflow_invalidated
            && doc.layout_revision.get() == Some(revision)
            && doc.layout.borrow().Query().Output().is_some()
            && crate::page::lifecycle::layout_step::MeasurementInputsMatch(
                &doc.layout.borrow(),
                &mut doc.document.borrow_mut(),
                &doc.interaction_state.borrow(),
            );
        let current = geometry_current
            && match purpose {
                LayoutUpdateKind::Layout => true,
                // PrePaint consumes the resident result's paint inputs: a
                // pending style impact or a geometry-only result (a forced
                // layout to LayoutClean) needs layout to PrePaint.
                LayoutUpdateKind::Paint => {
                    doc.document.borrow().GetStyleImpact().IsEmpty()
                        && doc.layout.borrow().GetLayoutResult().is_some_and(|result| {
                            PaintFragmentCursor::TryFromHandle(result.Handle()).is_some()
                        })
                }
            };
        trace.set("cache_hit", current as u8 as f64);
        if current {
            if matches!(purpose, LayoutUpdateKind::Paint) {
                // The retained geometry is the LayoutClean result PrePaint
                // starts from.
                let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
                if lifecycle.GetState() == dom::document_lifecycle::LifecycleState::StyleClean {
                    lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
                }
            }
            return Some(false);
        }
        self.LayoutFrame(frame, doc, purpose);
        doc.layout_revision
            .set(Some(doc.document.borrow().GetMeasurementGeometryRevision()));
        // Hit testing proves a child LayoutView's prepared revision against
        // this counter (PreparedLayoutViewLifecycle::PreparedRevision).
        doc.view.revision.set(doc.view.revision.get().wrapping_add(1));
        Some(true)
    }

    /// LocalFrameView::UpdateStyleAndLayoutIfNeededRecursive for the
    /// children of frame `parent`, in tree order: a frame whose lifecycle
    /// updates are throttled is skipped with its subtree; every other frame
    /// runs UpdateFrameStyleAndLayout after its parent, then its children.
    pub(super) fn UpdateChildFramesStyleAndLayout(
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

    /// Document::UpdateStyleAndLayout for frame `token`'s Document: its
    /// ancestors first (LocalOwner()->GetDocument().UpdateStyleAndLayout,
    /// document.cc), then the frame itself, the main frame included. A
    /// layout that ran leaves the Page lifecycle pending: the presented
    /// PageFrame must commit that new resident geometry.
    pub(super) fn UpdateStyleAndLayoutForFrame(&self, token: u64) -> io::Result<()> {
        let tree = self.FrameTree().clone();
        let frame = tree
            .FrameOrMain(token)
            .ok_or_else(|| io::Error::other("detached LocalFrame"))?;
        if let Some(parent) = frame.Parent() {
            self.UpdateStyleAndLayoutForFrame(parent.state.Identity())?;
        }
        let doc = tree
            .FrameDocument(token)
            .ok_or_else(|| io::Error::other("detached frame Document"))?;
        let laid_out = self
            .UpdateFrameStyleAndLayout(&frame, &doc, LayoutUpdateKind::Layout)
            .ok_or_else(|| io::Error::other("child frame owner has no LayoutObject"))?;
        if laid_out {
            // Document::UpdateStyleAndLayoutForNode may synchronously replace
            // the resident LayoutResult, but it does not run PrePaint/Paint.
            // Keep the Page lifecycle pending until that exact owner has been
            // committed to PageFrame; otherwise the old displayed frame and
            // the new resident geometry diverge while `dirty` incorrectly
            // says Paint is current.
            self.dirty.set(true);
        }
        Ok(())
    }

    /// `UpdateStyleAndLayoutForFrame`, reporting a failure to the PageClient.
    /// Returns whether the update completed.
    pub(super) fn UpdateStyleAndLayoutForFrameOrFail(&self, token: u64) -> bool {
        match self.UpdateStyleAndLayoutForFrame(token) {
            Ok(()) => true,
            Err(error) => {
                self.client.borrow_mut().DidFail(&error.to_string());
                false
            }
        }
    }

    // cpp: Document::UpdateStyleAndLayoutForNode. Detached nodes have no
    // layout object and must not flush the active document's lifecycle.
    pub(super) fn EnsureLayoutOutputForNode(&self, id: u64) -> bool {
        let connected = {
            let current_main = self.main.Current();
            let owner = current_main.document.borrow();
            let tree = owner.GetDocument();
            tree.IsActive()
                && tree
                    .FindNodeById(id)
                    .is_some_and(|index| tree.IsConnectedToDocument(index))
        };
        if connected {
            self.EnsureLayoutOutput();
        }
        connected
    }

    // Document::UpdateStyleAndLayout for the main frame's Document. Updating
    // layout publishes no geometry tree: binding calls borrow the engine's
    // resident output below.
    pub(super) fn EnsureLayoutOutput(&self) {
        let _trace = browser_tracing::span("layout", "Page.EnsureLayoutOutput");
        let _ = self.UpdateStyleAndLayoutForFrame(self.FrameTree().root);
    }
}

/// The resource client a child frame's font completions report to while its
/// layout polls them: the frame's own visual update (Document::
/// ScheduleVisualUpdate), never the local root's lifecycle flags. Font
/// completion dispatches no DOM listener.
struct FrameLayoutFontClient<'a> {
    frame: &'a LocalFrame,
}
impl document_resources::DocumentResourceFetcherClient for FrameLayoutFontClient<'_> {
    fn HasJavaScript(&self) -> bool {
        false
    }
    fn Host(&self) -> &dyn document_resources::DocumentResourceHost {
        self
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        unreachable!("font completion cannot dispatch an image event");
    }
    fn DispatchStyleSheetEvent(&mut self, _: u64, _: String, _: bool) {
        unreachable!("font completion cannot dispatch a stylesheet event");
    }
}
impl document_resources::DocumentResourceHost for FrameLayoutFontClient<'_> {
    fn InvalidateLifecycle(&self, invalidation: foundation::LifecycleInvalidation) {
        if invalidation.needs_lifecycle() {
            self.frame.ScheduleVisualUpdate();
        }
    }
    fn PresentVideoFrame(&self, _: u64, _: image_resource::VideoFrameResource) {
        unreachable!("font completion presents no video frame");
    }
    fn DocumentImageFrameChanged(&self, _: Arc<image_resource::DocumentImageFrame>) {}
    fn DidFailResource(&self, url: &str, error: &str) {
        if let Some(page) = self.frame.Page() {
            document_resources::DocumentResourceHost::DidFailResource(&*page, url, error);
        }
    }
}

/// The scroll-only Paint step: compositor and programmatic scroll offsets reach the live PaintLayerScrollableAreas and PrePaint updates the scroll translations directly, without a full lifecycle (LocalFrameView's retained-scroll path).
impl PageState {
    pub(super) fn ApplyPendingScrollUpdates(&self, frame: Option<&mut PageFrame>) -> bool {
        let mut trace = browser_tracing::span("lifecycle", "Page.ApplyPendingScrollUpdates");
        trace.set(
            "pending_scrolls",
            self.main.Current().document.PendingScrollUpdateCount() as f64,
        );
        trace.set("records_reused", 0.0);
        if !self.main.Current().document.HasPendingScrollUpdates() {
            return false;
        }
        // SetScrollOffset / DidCompositorScroll already moved each scroller's
        // resident PaintLayerScrollableArea (the offset's only owner), which
        // marked it SetNeedsPaintPropertyUpdate. The queue only names the
        // dirty scrollers; no offset is replayed into Layout, so the resident
        // result is never discarded for a scroll
        // (PaintLayerScrollableArea::UpdateScrollOffset never invalidates
        // layout, paint_layer_scrollable_area.cc:427-453 at Chromium
        // 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). The queue ends here.
        let document::PendingScrollUpdates {
            updates,
            compositor_owned,
        } = self.main.Current().document.TakePendingScrollUpdates();
        let scrollers: Vec<u64> = updates.iter().map(|update| update.node_id).collect();
        // 0 means the retained-geometry direct path was taken (or not tried).
        trace.set("scroll_layout_fallback", 0.0);
        let mut reused_recordings = false;
        let reused = frame.is_some_and(|frame| {
            // A pending tree/layout change must replace the resident geometry,
            // but an unresolved selector mutation or a paint-only style change
            // does not stop Blink from synchronizing the compositor delta to
            // its existing ScrollableArea before scroll events run.  Do not
            // manufacture a layout invalidation merely because style recalc
            // has not classified that mutation yet.
            let style_impact = self.main.Current().document.borrow().GetStyleImpact();
            if style_impact.layout || style_impact.reattach {
                trace.set("impact_rejected", 1.0);
                return false;
            }
            // A DOM/style write initially disqualifies the input batch, but
            // resolving it can prove that no layout or paint input changed.
            // Style resolution and geometry queries never consume paint
            // impact; only a committed Paint does. Re-admit that resolved noop
            // here, without skipping the resource/style flush above or the
            // engine's native NeedsLayout/result-identity checks below.
            let offset_only =
                self.scroll_only.get() || (!style_impact.layout && !style_impact.reattach);
            trace.set("offset_only", offset_only as u8 as f64);
            trace.set(
                "resolved_noop",
                (self.main.Current().styles_resolved.get()
                    && style_impact.IsEmpty()
                    && offset_only
                    && !self.scroll_only.get()) as u8 as f64,
            );
            // A synchronous script/layout query may have advanced Layout to a
            // geometry-only result while the presented frame still owns the
            // last Paint-certified handle. Retained scroll publication cannot
            // promote that layout-only owner to a painted PageFrame: it has no
            // fragment-local Paint input for the next input dispatch. Reject
            // the shortcut before moving the frame owner; the ordinary
            // LayoutUpdateKind::Paint lifecycle below will recertify it.
            let resident_paint_current = self
                .main.Current().layout
                .borrow()
                .GetLayoutResult()
                .is_some_and(|fragments| {
                    PaintFragmentCursor::TryFromHandle(fragments.Handle()).is_some()
                });
            trace.set(
                "resident_paint_current",
                resident_paint_current as u8 as f64,
            );
            if !resident_paint_current {
                return false;
            }
            // The scroll update runs on Layout's resident result
            // (LayoutView::GetPhysicalFragment(0)); nothing leaves the engine.
            let lifecycle = self.DocumentLifecycle();
            lifecycle.EnsureStateAtMost(dom::document_lifecycle::LifecycleState::StyleClean);
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::InPerformLayout);
            let scroll_layout = {
                let current_main = self.main.Current();
                let mut engine = current_main.layout.borrow_mut();
                crate::page::lifecycle::layout_step::LayoutPersistentScrollDocumentWithMode(
                    &mut engine,
                    &mut self.main.Current().document.borrow_mut(),
                    &self.constraints.borrow(),
                    &scrollers,
                    offset_only,
                )
            };
            // Why the retained-geometry direct path was not taken
            // (layout::lifecycle::ScrollLayoutFallback discriminant).
            trace.set("scroll_layout_fallback", scroll_layout.FallbackTraceValue());
            let scroll_fallback = scroll_layout.fallback;

            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::AfterPerformLayout);
            lifecycle.AdvanceTo(dom::document_lifecycle::LifecycleState::LayoutClean);
            let Some(scroll_layout) = scroll_layout.update else {
                lifecycle.ScheduleLayout();
                if let Some(result) = self.main.Current().layout.borrow().GetLayoutResult() {
                    frame.fragments = result.Handle().clone();
                }
                return false;
            };
            let style_or_paint_pending = !self.main.Current().styles_resolved.get() || style_impact.paint;
            if style_or_paint_pending {
                // The scroll event must observe the synchronized ScrollableArea,
                // but the ordinary rendering update still owns pending Style
                // and Paint work. Return the resident owner without declaring
                // the lifecycle PaintClean. A cull refresh specifically needs
                // a later Paint even if style recalc proves visually identical.
                frame.fragments = self.ResidentLayoutResultHandle();
                self.MarkLayoutCurrent();
                if scroll_layout != crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry
                    && style_impact.IsEmpty()
                {
                    self.main.Current().document.borrow_mut().InvalidatePaint();
                }
                trace.set("deferred_lifecycle", 1.0);
                trace.set(
                    "retained_geometry",
                    (scroll_layout
                        == crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry)
                        as u8 as f64,
                );
                reused_recordings =
                    scroll_layout == crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry;
                return true;
            }
            trace.set(
                "retained_geometry",
                (scroll_layout == crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry)
                    as u8 as f64,
            );
            if browser_tracing::profile_input()
                && (!self.scroll_only.get()
                    || scroll_layout
                        != crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry)
            {
                eprintln!(
                    "scroll-layout-admission input_offset_only={} resolved_noop={} mode={} fallback={:?}",
                    self.scroll_only.get(),
                    offset_only && !self.scroll_only.get(),
                    if scroll_layout
                        == crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry
                    {
                        "retained-geometry"
                    } else if offset_only {
                        // These are the remaining native fast-path gates; the
                        // fallback reason names which one rejected it.
                        "native-fallback"
                    } else {
                        "unresolved-mixed-input"
                    },
                    scroll_fallback,
                );
            }
            // The impl tree has already applied a compositor-owned offset.
            // Keep Layout's resident source objects/fragments current for
            // CSSOM geometry and scroll events, but do not rebuild or copy the
            // immutable PaintArtifact merely to restate the same offset.  cc's
            // SyncedScrollOffset retires the reflected delta when the
            // BeginMainFrame finishes without updates.  A cull refresh still
            // falls through to normal Paint so newly exposed content exists.
            if compositor_owned
                && scroll_layout == crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry
            {
                frame.fragments = self.ResidentLayoutResultHandle();
                self.MarkLayoutCurrent();
                self.CommitRetainedPaintLifecycle();
                trace.set("compositor_geometry_only", 1.0);
                reused_recordings = true;
                return true;
            }
            let mut paint = self.paint_engine.borrow_mut();
            {
                // Stop identifying the currently submitted artifact as the next
                // commit input before Paint mutates its retained snapshot.
                self.InvalidatePreparedArtifact();
            }
            // PaintEngine's persistent PaintController data is the artifact's
            // only document-side owner (paint_controller.h:85-99), so a
            // property-only update mutates it without a Page round-trip. With
            // retained geometry only the scroll offsets changed: Paint learns
            // it as PaintLayerScrollableArea::UpdateScrollOffset's dirty
            // scroll translation, and Update first applies the offset
            // directly and records nothing when that succeeds; otherwise it
            // runs PrePaint, Paint and the commit.
            if scroll_layout == crate::page::lifecycle::layout_step::ScrollLayoutUpdate::RetainedGeometry {
                // Consumed by the Update below.
                let _consumed_by_update = paint.Apply(paint::PaintMutation::ScrollOffsetChanged);
            }
            let paint_update = {
                let current_main = self.main.Current();
                let layout = current_main.layout.borrow();
                let layout_output = layout
                    .GetLayoutResult()
                    .expect("scroll update keeps a resident layout result");
                // Held for the fallback Paint only; the direct scroll update
                // reads no SVG resource.
                let _svg_resources = layout.Pointer().SVGResourceQueryScope();
                let lifecycle = PagePaintLifecycle(self.DocumentLifecycle());
                let current_main = self.main.Current();
                let dom = current_main.document.borrow();
                let update = paint.Update(
                    paint::PaintUpdateInput {
                        layout: &layout_output,
                        dom: dom.GetDocument(),
                        frames: None,
                        editing: self.main.Current().editing.PaintState(),
                        lifecycle: Some(&lifecycle),
                        document: Some(dom.GetDocument().CanvasDocumentIdentity()),
                    },
                    paint::Until::Paint,
                );
                update
            };
            reused_recordings = matches!(&paint_update.scroll_update, Some(Ok(_)));
            if reused_recordings {
                self.CommitRetainedPaintLifecycle();
            } else {
                trace.set("full_paint", 1.0);
                if browser_tracing::profile_input() {
                    if let Some(Err(reason)) = &paint_update.scroll_update {
                        eprintln!("scroll-paint-reuse rejected={reason:?}");
                    }
                }
            }
            let paint_output = paint_update.output;
            debug_assert_eq!(paint_output.is_some(), !reused_recordings);
            drop(paint);
            if let Some(paint_output) = paint_output {
                // Paint's commit validated its clients; Page only inspects
                // the committed artifact here and leaves ownership with
                // PaintEngine (local_frame_view.cc:3185-3227).
                let artifact = paint_output.Artifact();
                frame.document_image_records_complete =
                    artifact.HasExactDocumentImageContainerRecords();
                self.CountPaintUseCounters(artifact);
            }
            // PageFrame names the same resident owner Layout keeps published
            // (a scroll that relaid out replaced it in place).
            frame.fragments = self.ResidentLayoutResultHandle();
            // Share the immutable post-scroll output. Every mutation clears
            // measurement first, so callers retaining an older frame are the
            // only reason a later update performs copy-on-write.
            self.MarkLayoutCurrent();
            true
        });
        if !reused {
            // A resource/style mutation may reject the retained scroll-only
            // path. The explicit scroll already reached its resident
            // ScrollableArea when it was taken (SetScrollOffset /
            // DidCompositorScroll, which also cleared the obsolete
            // ScrollAnchor baseline), and the area's SetNeedsPaintPropertyUpdate
            // mark stays on Layout until the next Paint-purpose layout
            // refreshes it; nothing is replayed here. The mutation that
            // rejected the retained path carries its own invalidation.
            // Chromium runs layout over the same LayoutObject tree here; it
            // does not rebuild the tree.
            trace.set("mixed_scrollers", scrollers.len() as f64);
            self.main.Current().document.borrow_mut().InvalidateLayoutGeometry();
        }
        trace.set("records_reused", reused_recordings as u8 as f64);
        reused_recordings
    }

}

/// The Paint step: layout-output invalidation, the paint update over the root and child frames, and publication of the paint resources the artifact names.
impl PageState {
    pub(super) fn InvalidateLayoutOutput(&self) {
        self.main.Current().layout_revision.set(None);
        self.DocumentLifecycle().ScheduleLayout();
    }
    pub(super) fn MarkLayoutCurrent(&self) {
        self.main.Current().layout_revision.set(Some(
            self.main.Current().document.borrow().GetMeasurementGeometryRevision(),
        ));
    }

    /// LocalFrameView::GetPaintArtifact (local_frame_view.cc:4399-4406): the
    /// current artifact is read from its one owner, PaintEngine's persistent
    /// PaintController data (paint_controller.h:96-99). Callers borrow it;
    /// only the Layerize push shares the `Arc`, as PaintArtifactCompositor
    /// retains the artifact it was updated with.
    pub(super) fn CurrentPaintArtifact(
        &self,
    ) -> Option<std::cell::Ref<'_, Arc<paint::artifact::PaintArtifact>>> {
        std::cell::Ref::filter_map(self.paint_engine.borrow(), |paint| paint.Artifact()).ok()
    }

    /// The one door through which Page changes Paint (AGENTS.md 1.6, "Live
    /// objects change only through their owner"): PaintEngine changes its
    /// own objects in place, synchronously, and reports the lifecycle phases
    /// it made dirty. The caller decides whether that value reaches Page's
    /// lifecycle flags (`ApplyInvalidation`) or is consumed by the PrePaint
    /// it is about to run.
    pub(super) fn ApplyPaintMutation(&self, mutation: paint::PaintMutation) -> foundation::LifecycleInvalidation {
        self.paint_engine.borrow_mut().Apply(mutation)
    }

    /// One Update(Until::PaintRecorded) of the rendering update: the root
    /// LayoutView and the prepared child LocalFrameViews
    /// (ForAllNonThrottledLocalFrameViews), with the PaintController held
    /// open until the commit. Paint picks how its PrePaint starts.
    /// The owner PageFrame names: the handle of the root fragment Layout
    /// keeps resident (LayoutView::GetPhysicalFragment(0)). A second owner of
    /// the same LayoutResult, not a copy.
    pub(super) fn ResidentLayoutResultHandle(&self) -> LayoutResultHandle {
        self.main.Current().layout
            .borrow()
            .GetLayoutResult()
            .expect("committed frame has a resident layout result")
            .Handle()
            .clone()
    }

    pub(super) fn RecordPaintKeepingCycleOpen(
        &self,
        child_paint: &[local_frame::LocalFramePaint],
    ) -> paint::PaintUpdateResult {
        self.UpdatePaintWithChildFrames(child_paint, paint::Until::PaintRecorded)
    }

    /// One Update of the rendering update's Paint over the root LayoutView
    /// and the prepared child LocalFrameViews
    /// (ForAllNonThrottledLocalFrameViews). Every LayoutView's root fragment
    /// is borrowed for the call (LayoutView::GetPhysicalFragment(0)); the
    /// commit (Until::Paint) validates the clients of every painted frame.
    pub(super) fn UpdatePaintWithChildFrames(
        &self,
        child_paint: &[local_frame::LocalFramePaint],
        until: paint::Until,
    ) -> paint::PaintUpdateResult {
        let current_main = self.main.Current();
        let layout = current_main.layout.borrow();
        let layout_output = layout
            .GetLayoutResult()
            .expect("Paint borrows the resident LayoutView result");
        let _svg_resources = layout
            .Pointer()
            .SVGResourceQueryScope()
            .expect("Paint retains native SVG resource owners");
        let lifecycle = PagePaintLifecycle(self.DocumentLifecycle());
        let child_layouts = child_paint
            .iter()
            .map(|child| child.runtime.layout.borrow())
            .collect::<Vec<_>>();
        let child_outputs = local_frame::FrameTree::ChildLayoutResults(&child_layouts);
        let child_documents = local_frame::FrameTree::ChildDocuments(child_paint);
        let views = local_frame::FrameTree::PaintInputs(
            &layout_output,
            &layout,
            child_paint,
            &child_layouts,
            &child_outputs,
            &child_documents,
        );
        // Until::Paint here only ends the PaintController cycle the
        // PaintRecorded updates held open: nothing is recorded, so no
        // recording input is supplied.
        let records = !matches!(until, paint::Until::Paint);
        let document = records.then(|| self.main.Current().document.borrow().GetDocument().CanvasDocumentIdentity());
        if records {
            self.SyncVisualViewportPaintState();
        }
        // Borrowed after SyncVisualViewportPaintState, which may write the
        // Document; Paint's Update leases it for the call.
        let current_main = self.main.Current();
        let dom = current_main.document.borrow();
        let result = self.paint_engine.borrow_mut().Update(
            paint::PaintUpdateInput {
                layout: &layout_output,
                dom: dom.GetDocument(),
                frames: Some(views.as_slice()),
                editing: if records {
                    self.main.Current().editing.PaintState()
                } else {
                    Default::default()
                },
                lifecycle: records.then_some(&lifecycle as &dyn paint::PaintLifecycleObserver),
                document,
            },
            until,
        );
        result
    }

    /// Resource-only update of the PaintController-owned artifact, in place
    /// (ImageResourceContent observers invalidate only the sampling records).
    /// Document-image frames already reached the artifact through
    /// `PaintMutation::ImageChanged` when they arrived; this publishes the
    /// rest of the resource catalog Page decided changed.
    pub(super) fn PublishPaintResources(&self) {
        let resources = {
            let constraints = self.constraints.borrow();
            Arc::new(PaintResources {
                fonts: constraints.fonts.clone(),
                images: constraints.images.clone(),
                canvases: constraints.canvases.clone(),
                device_pixel_ratio: constraints.device_pixel_ratio,
                preferred_color_scheme: constraints.preferred_color_scheme,
                layout_zoom_factor: constraints.layout_zoom_factor,
                base_background_color: self.base_background_color.get(),
                paints_opaque_base_background: self.should_paint_base_background_color.get(),
                should_clear_document_background: self.should_clear_document_background.get(),
                viewport: constraints.viewport,
            })
        };
        let invalidation = self.ApplyPaintMutation(paint::PaintMutation::ResourcesChanged(resources));
        // The retained resource-only path runs only with a committed artifact;
        // a request for a full paint means the update was rejected.
        if invalidation.paint {
            dom::error::logic_error("paint resource update rejected");
        }
        self.paint_resources_dirty.set(false);
    }
}

/// The Page's update requests (Blink PageAnimator::ScheduleVisualUpdate and
/// LocalFrameView's scroll-only fast path). Frames and services ask for a
/// frame through these; only the lifecycle reads and clears the flags.
impl PageState {
    /// A change that needs the full lifecycle on the next frame.
    pub(super) fn ScheduleVisualUpdate(&self) {
        self.scroll_only.set(false);
        self.dirty.set(true);
    }
    /// Only scroll offsets changed: the next frame may take the retained
    /// scroll path unless another change arrives first.
    pub(super) fn ScheduleScrollOnlyUpdate(&self) {
        self.scroll_only.set(true);
        self.dirty.set(true);
    }
    /// Requests a frame and keeps the pending update kind.
    pub(super) fn ScheduleFrame(&self) {
        self.dirty.set(true);
    }
}
