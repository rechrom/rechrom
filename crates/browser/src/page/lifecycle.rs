//! The Page's rendering lifecycle entry points, one place for the calls the
//! engines ask for. `LocalFrameView` is the frame view each bound Document's
//! `DocumentLifecycle` reaches for Document::UpdateStyleAndLayout* (Blink
//! LocalFrameView): the root document runs the Page's own Style and Layout,
//! a child document runs its frame's focus layout inside its parent's layout.

use super::*;
use super::local_frame::{LocalFrame, LocalFrameRuntime};
use std::rc::{Rc, Weak};

/// The Layout step: layout-tree attachment, layout to a stage, paint-data
/// publication and the scroll-only layout path the lifecycle runs.
pub(crate) mod layout;
/// The Style step: media values, font metrics, style environment and the
/// style bindings the lifecycle installs.
pub(crate) mod style;
/// The font route: FontPending completed through the platform provider.
pub(crate) mod fonts;

pub(super) enum LocalFrameView {
    Root(Weak<PageState>),
    Child(Weak<LocalFrame>, Weak<LocalFrameRuntime>),
}

impl LocalFrameView {
    /// LocalFrame::SetView for the Document `lifecycle` belongs to.
    pub(super) fn Install(
        view: Self,
        lifecycle: &dom::document_lifecycle::DocumentLifecycle,
    ) {
        lifecycle.SetUpdateHost(Rc::new(view));
    }

    fn Run(&self, root: impl FnOnce(&PageState)) {
        match self {
            Self::Root(page) => {
                if let Some(page) = page.upgrade() {
                    root(&page);
                }
            }
            // A child Document's style, layout tree and layout run as one
            // update inside its parent's layout (EnsureFocusLayout).
            Self::Child(frame, runtime) => {
                if let (Some(frame), Some(runtime)) = (frame.upgrade(), runtime.upgrade()) {
                    frame.EnsureFocusLayout(&runtime);
                }
            }
        }
    }
}

#[allow(non_snake_case)]
impl dom::document_lifecycle::DocumentUpdateHost for LocalFrameView {
    fn UpdateStyleAndLayoutTree(&self) {
        self.Run(|page| page.ResolveStyles());
    }
    fn UpdateStyleAndLayout(&self) {
        self.Run(|page| page.EnsureLayoutOutput());
    }
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        self.Run(|page| {
            page.EnsureLayoutOutputForNode(node_id);
        });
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
        .layout_editing
        .selections
        .layout_selection
        .borrow()
        .HasPendingSelection();
    if pending_selection {
        let selection = PageMouseFrameGeometry::CurrentSelection(&state);
        let document = state.document.borrow();
        interaction::embedder::editing::CommitLayoutSelectionForFocus(
            document.GetDocument(),
            &mut state.layout_engine.borrow_mut(),
            selection,
            false,
        );
    }
    let resident_hit_test_ready = {
        let layout = state.layout_engine.borrow();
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
        || state.local_frames.get().unwrap().NeedsLifecycle()
        || !resident_hit_test_ready
    {
        let mut layout = state.layout_engine.borrow_mut();
        if !crate::page::lifecycle::layout::PublishPaintDataWithEngine(
            &mut layout,
            &mut state.document.borrow_mut(),
            &state.interaction.borrow(),
        ) {
            return None;
        }
        drop(layout);
        let children = state
            .local_frames
            .get()
            .unwrap()
            .PreparePaint(&state.layout_engine.borrow())
            .ok()?;
        {
            let layout = state.layout_engine.borrow();
            // LayoutView::GetPhysicalFragment(0), borrowed for this PrePaint.
            let output = layout
                .GetLayoutResult()
                ?;
            let child_layouts = children
                .iter()
                .map(|child| child.runtime.layout.borrow())
                .collect::<Vec<_>>();
            let child_outputs =
                super::local_frame::LocalFrameDomain::ChildLayoutResults(&child_layouts);
            let child_documents =
                super::local_frame::LocalFrameDomain::ChildDocuments(&children);
            let views = super::local_frame::LocalFrameDomain::PaintInputs(
                &output,
                &layout,
                &children,
                &child_layouts,
                &child_outputs,
                &child_documents,
            );
            let dom = state.document.borrow();
            state.SyncVisualViewportPaintState();
            // The PrePaint below consumes the dirty bits Paint marks for
            // the new blocking wheel targets; nothing is scheduled.
            let _consumed_by_pre_paint = state.ApplyPaintMutation(
                paint::PaintMutation::BlockingWheelEventHandlersChanged(
                    super::local_frame_scroll::InteractionScrollOwner::Root(Rc::downgrade(
                        &state,
                    ))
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
        self.state.local_frames.get().unwrap().UpdateIntersections()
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
        let domain = self.state.local_frames.get().unwrap();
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
        let editing = &self.state.layout_editing;
        editing
            .caret
            .borrow()
            .NextBlinkDeadline()
            .is_some_and(|deadline| deadline <= std::time::Instant::now())
            || editing.selections.Revision() != self.selection_revision
            || self.state.interaction.borrow().focused_element != self.caret_focused_node
            || editing.drag_caret.borrow().paint_state().is_some()
            || self.interaction.Query().DragCaretSelection().is_some()
    }

    // Blink's CancelAnimationOnCompositor / restart of a changed compositor
    // animation, synchronously on the main AnimationHost in this lifecycle.
    fn ApplyPendingPropertyAnimationRemovals(&mut self) -> io::Result<()> {
        let removals =
            std::mem::take(&mut *self.state.pending_property_animation_removals.borrow_mut());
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
                .pending_property_animation_replacements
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
        let candidates = self.state.animation_engine.borrow().CompositorCandidates();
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
                .compositor_driven_animations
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
                .animation_engine
                .borrow_mut()
                .SetCompositorDriven(key, [property.CSSPropertyName().to_owned()]);
            self.state
                .compositor_driven_animations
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
        let defer_caret_for_scroll = self.state.document.HasPendingScrollUpdates();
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
                .document
                .borrow()
                .GetDocument()
                .HaveRenderBlockingResourcesLoaded();
            let renderable_root = self.state.document.HasRenderableRoot();
            trace.set("document_committed", document_committed as u8 as f64);
            trace.set(
                "render_blocking_resources",
                render_blocking_resources as u8 as f64,
            );
            if browser_tracing::enabled() {
                if let Some(manager) = self
                    .state
                    .document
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
                .local_frames
                .get()
                .unwrap()
                .root_view
                .lifecycle_updates_throttled
                .set(true);
            trace.set("rendering_ready", 0.0);
            return Ok(());
        }
        self.state
            .local_frames
            .get()
            .unwrap()
            .root_view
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
                .document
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
            && !self.state.local_frames.get().unwrap().NeedsLifecycle()
            && self.frame.is_some()
            && !self.editing_paint_dirty
            && !self.document_image_environment_dirty
            && self.state.styles_resolved.get()
            && self.state.document.borrow().GetStyleImpact().IsEmpty();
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
            .document
            .borrow()
            .GetMeasurementGeometryRevision();
        let published_layout_revision = self.state.layout_revision.get();
        let layout_revision_current = published_layout_revision == Some(revision);
        let layout_output_current = self.state.layout_engine.borrow().Query().Output().is_some();
        let measurement_trace = browser_tracing::span("lifecycle", "Page.MeasurementInputsMatch");
        let measurement_inputs_match = layout_revision_current
            && layout_output_current
            && crate::page::lifecycle::layout::MeasurementInputsMatch(
                &self.state.layout_engine.borrow(),
                &mut self.state.document.borrow_mut(),
                &self.state.interaction.borrow(),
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
                .layout_engine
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
                        .layout_engine
                        .borrow()
                        .GetLayoutResult()
                        .is_some() as u8 as f64,
                ),
            ],
        );
        let paint_only_style = layout_geometry_current
            || (self.frame.is_some() && {
                let impact = self.state.document.borrow().GetStyleImpact();
                impact.paint && !impact.layout && !impact.reattach
            });
        trace.set("paint_only_style", paint_only_style as u8 as f64);
        let frame_present = self.frame.is_some();
        let presented_layout_current = self.PresentedFrameHasCurrentLayoutResult();
        let style_impact_empty = self.state.document.borrow().GetStyleImpact().IsEmpty();
        let local_frame_lifecycle_pending = self.state.local_frames.get().unwrap().NeedsLifecycle();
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
        if frame_present
            && presented_layout_current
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
            self.state.document.borrow_mut().DidCommitPaint();
            if let Some(scripts) = &mut self.scripts {
                scripts.DidPaint();
            }
            self.state.client.borrow_mut().DidPresentFrame(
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
                let mut layout = self.state.layout_engine.borrow_mut();
                if animation_paint_nodes.is_empty() {
                    crate::page::lifecycle::layout::PublishPaintDataWithEngine(
                        &mut layout,
                        &mut self.state.document.borrow_mut(),
                        &self.state.interaction.borrow(),
                    )
                } else {
                    crate::page::lifecycle::layout::RefreshTargetedPaintDataWithEngine(
                        &mut layout,
                        &self.state.document.borrow(),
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
                self.state.layout_engine.borrow().GetLayoutResult().is_some(),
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
            && !self.state.local_frames.get().unwrap().NeedsLifecycle()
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
            self.state.document.borrow_mut().DidCommitPaint();
            self.state.paint_resources_dirty.set(false);
            if let Some(scripts) = &mut self.scripts {
                scripts.DidPaint();
            }
            self.state.client.borrow_mut().DidPresentFrame(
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
        self.state.blocking_wheel_registry_dirty.set(false);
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
            .layout_editing
            .selections
            .layout_selection
            .borrow()
            .HasPendingSelection();
        if pending_layout_selection {
            let selection = PageMouseFrameGeometry::CurrentSelection(&self.state);
            let document = self.state.document.borrow();
            let committed =
                interaction::embedder::editing::CommitLayoutSelectionForFocus(
                    document.GetDocument(),
                    &mut self.state.layout_engine.borrow_mut(),
                    selection,
                    false,
                );
            trace.set("layout_selection_committed", committed as u8 as f64);
        }
        self.state.document.borrow().EmitEditingState(
            self.state.layout_editing.clone(),
            |document, mutation| {
                self.state
                    .layout_engine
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
                    local_frame_scroll::InteractionScrollOwner::Root(Rc::downgrade(&self.state))
                        .BlockingWheelTargets(),
                ));
        let child_paint = self
            .state
            .local_frames
            .get()
            .unwrap()
            .PreparePaint(&self.state.layout_engine.borrow())?;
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
                self.state.document.borrow_mut().DidCommitPaint();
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
            .animation_engine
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
            .local_frames
            .get()
            .unwrap()
            .CommitPaint(child_paint);
        let fragments = self.state.ResidentLayoutResultHandle();
        let artifact = paint_output.IntoArtifact();
        drop(commit_trace);
        self.state
            .window_performance_timing
            .EventTimingSource()
            .OnPaintFinished();
        trace.set(
            "resident_fragments_after_paint",
            self.state
                .layout_engine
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
                        .layout_engine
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
        self.state.document.borrow_mut().DidCommitPaint();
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
                .client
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
