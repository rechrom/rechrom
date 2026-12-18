//! Page's owner-thread BeginFrame entry. The embedder produces frame times;
//! interaction owns coalescing, and Page owns dispatch and lifecycle ordering.
use super::*;
use foundation::begin_frame::{BeginFrameArgs, BeginFrameSource};
use interaction::input_events::{FrameAlignedInputQueue, InputEvent};
use std::time::Instant;

impl Page {
    /// The widget's MainThreadEventQueue: WidgetInputHandlerManager's
    /// `input_event_queue_` (widget_input_handler_manager.cc:307-312), owned
    /// by the EventHandlingUnit; the Page only routes its inputs through it.
    pub(super) fn MainThreadEventQueue(&self) -> &FrameAlignedInputQueue {
        self.state.interaction_engine.EventHandling().MainThreadEventQueue()
    }
    pub fn InputDocumentGeneration(&self) -> u64 {
        self.MainThreadEventQueue().InputDocumentGeneration()
    }
    pub fn DiscardWheelForDetachedDocument(
        &mut self,
        wheel: &interaction::input_events::WheelEvent,
    ) -> io::Result<()> {
        for acknowledgement in interaction::output::WheelDOMAcknowledgements(wheel, false) {
            self.RouteImplInput(InputToImpl::WheelDOMAcknowledgement {
                request: acknowledgement.request,
                default_prevented: false,
            })?;
        }
        Ok(())
    }
    pub fn GestureTouchActionFilterHandle(&self) -> interaction::input_events::web::GestureTouchActionFilterHandle{
        self.MainThreadEventQueue().TouchActionFilterHandle()
    }
    pub(super) fn NextGestureDeadline(&self, now: Instant) -> Option<Instant> {
        self.MainThreadEventQueue()
            .NextGestureDeadlineDelay()
            .and_then(|delay| now.checked_add(delay))
    }
    pub(super) fn RunGestureTimeouts(&mut self) -> io::Result<()> {
        let inputs = self.MainThreadEventQueue().clone();
        inputs.RunGestureTimeouts();
        self.DispatchGeneratedGestures(&inputs)
    }
    fn DispatchGeneratedGestures(&mut self, inputs: &FrameAlignedInputQueue) -> io::Result<()> {
        for gesture in inputs.TakeGeneratedGestures() {
            let packet = interaction::input_events::OwnedInputPacket::FromCanonical(
                interaction::input_events::ConvertedWebInputEvent::Gesture(gesture.clone()),
            );
            self.DispatchInputWithoutLifecyclePacket(
                &InputEvent::Gesture(gesture),
                Some(packet.Borrow()),
            )?;
        }
        Ok(())
    }
    /// EventHandler requires a committed fragment/PrePaint snapshot before it
    /// enters hit testing. An ordinary input task is not itself a BeginFrame,
    /// but it cannot defer this synchronous lifecycle barrier to the next pulse:
    /// script, focus or a geometry query may have left a frame's Document
    /// below kPaintClean since the presented frame.
    pub(super) fn CompleteLifecycleForImmediateInput(&mut self) -> io::Result<()> {
        let frames_clean = self.HasPresentedFrame() && self.state.AllFramesPaintClean();
        if !self.state.widget.NeedsBeginMainFrame() && frames_clean {
            return Ok(());
        }
        if self.HasPresentedFrame() && !frames_clean {
            // A forced layout replaced the resident result without Paint:
            // the lifecycle must run even though no visual update was
            // scheduled since.
            self.state.ScheduleVisualUpdate();
        }
        let executing = std::mem::replace(&mut self.begin_frame.executing, true);
        let completion_scope = self.state.MainFrameLoader().BeginRenderingOpportunity();
        let result = self.UpdateFrameIfNeeded();
        self.state.MainFrameLoader().EndRenderingOpportunity(completion_scope);
        self.begin_frame.executing = executing;
        self.RequestBeginFrameIfNeeded();
        result
    }

    /// LayerTreeHost::RequestedMainFramePending, which WidgetBaseInputHandler
    /// hands MainThreadScheduler::DidHandleInputEventOnMainThread as
    /// `is_frame_expected`: a main frame is requested after this input.
    pub fn RequestedMainFramePending(&self) -> bool {
        self.state.widget.NeedsBeginMainFrame() || self.begin_frame.requested
    }

    pub fn QueueFrameInput(
        &mut self,
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    ) -> io::Result<()> {
        self.QueueFrameInputWithPacket(input, None, queued_at, samples, None)
    }
    pub fn QueueCanonicalFrameInput(
        &mut self,
        input: InputEvent,
        packet: interaction::input_events::OwnedInputPacket,
        queued_at: Instant,
        samples: usize,
    ) -> io::Result<()> {
        self.QueueFrameInputWithPacket(input, Some(packet), queued_at, samples, None)
    }
    pub fn QueueBrowserGesture(
        &mut self,
        gesture: interaction::input_events::WebGestureEvent,
        dispatch_id: u64,
        queued_at: Instant,
    ) -> io::Result<()> {
        let packet = interaction::input_events::OwnedInputPacket::FromCanonical(
            interaction::input_events::ConvertedWebInputEvent::Gesture(gesture.clone()),
        );
        self.QueueFrameInputWithPacket(
            InputEvent::Gesture(gesture),
            Some(packet),
            queued_at,
            1,
            Some(dispatch_id),
        )
    }
    fn QueueFrameInputWithPacket(
        &mut self,
        input: InputEvent,
        packet: Option<interaction::input_events::OwnedInputPacket>,
        queued_at: Instant,
        samples: usize,
        browser_gesture_dispatch_id: Option<u64>,
    ) -> io::Result<()> {
        self.MainThreadEventQueue()
            .SetWidgetScale(self.state.FrameEnvironment().layout_zoom_factor as f32);
        self.MainThreadEventQueue().SetHasPointerRawUpdateEventHandlers(
            self.MainWindow()
                .is_some_and(|scripts| scripts.HasPointerRawUpdateEventHandlers()),
        );
        // The impl CursorControlHandler is the sole browser exception that
        // forwards scroll gestures to MainThreadEventQueue. Its source owner
        // validates the cursor-control sequence before accepting the packet.
        let browser_cursor_control = browser_gesture_dispatch_id.is_some()
            && matches!(&input, InputEvent::Gesture(event) if event.IsGestureScroll());
        if !FrameAlignedInputQueue::IsQueueInput(&input) && !browser_cursor_control {
            self.FlushFrameInputs()?;
            let dispatch_started = Instant::now();
            let result = self.Dispatch(&input);
            let default_prevented = result.as_ref().is_ok_and(|result| result.default_prevented);
            self.begin_frame.dispatched.push(DispatchedFrameInput {
                input,
                queued_at,
                samples,
                default_prevented,
                dispatch_started,
                dispatch_finished: Instant::now(),
            });
            return result.map(|_| ());
        }
        if let Some(packet) = packet {
            if let Some(id) = browser_gesture_dispatch_id {
                self.MainThreadEventQueue()
                    .PushBrowserGesturePacket(input, packet, queued_at, samples, id);
            } else {
                self.MainThreadEventQueue()
                    .PushPacket(input, packet, queued_at, samples);
            }
        } else {
            self.MainThreadEventQueue().Push(input, queued_at, samples);
        }
        if self.begin_frame.source.is_none() {
            self.FlushFrameInputs()
        } else if self.MainThreadEventQueue().NeedsDispatchTask() {
            self.FlushFrameInputsWith(false)
        } else {
            self.RequestBeginFrameIfNeeded();
            Ok(())
        }
    }
    pub(crate) fn HasPendingFrameInput(&self) -> bool {
        !self.MainThreadEventQueue().IsEmpty()
    }
    pub(crate) fn HasPendingWheelFrameInput(&self) -> bool {
        self.MainThreadEventQueue().HasWheel()
    }
    pub fn TakeDispatchedFrameInputs(&mut self) -> Vec<DispatchedFrameInput> {
        std::mem::take(&mut self.begin_frame.dispatched)
    }
    /// Run Page's rendering opportunity for a compositor-issued main frame.
    /// The platform only delivers the frame; Page owns input, animation,
    /// style/layout/paint ordering and the resulting immutable frame state.
    pub fn UpdateRendering(&mut self, args: BeginFrameArgs) -> io::Result<()> {
        // WebFrameWidgetImpl::BeginMainFrame keeps Blink's Oilpan allocation
        // scope live for the complete rendering opportunity.  Work before the
        // ordinary lifecycle update can still allocate: synthetic hover
        // preparation commits LayoutSelection and may lazily build an inline
        // OffsetMapping.  UpdateFrameIfNeeded has its own nested scope, but it
        // is too late for that pre-animation work.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let mut trace = browser_tracing::span("lifecycle", "Page.UpdateRendering");
        trace.set("source_id", args.source_id as f64);
        trace.set("sequence", args.sequence_number as f64);
        trace.set("interval_ms", args.interval.as_secs_f64() * 1000.0);
        trace.set(
            "pending_wheel",
            self.HasPendingWheelFrameInput() as u8 as f64,
        );
        if self
            .begin_frame
            .last_frame
            .is_some_and(|(source, sequence)| {
                source == args.source_id && sequence >= args.sequence_number
            })
        {
            // The host may receive the same physical pulse through both its
            // direct and compositor routes. That pulse still acknowledges the
            // outstanding callback, but it cannot satisfy dirty work which was
            // requested after the original delivery. Clear Page's in-flight
            // bit and re-arm against the next frame instead of leaving it
            // permanently stuck at `requested = true`.
            self.begin_frame.requested = false;
            self.RequestBeginFrameIfNeeded();
            trace.set("duplicate", 1.0);
            return Ok(());
        }
        self.begin_frame.last_frame = Some((args.source_id, args.sequence_number));
        // BeginMainFrame is a rendering opportunity for every attached local
        // frame. Painted frames take it at their paint commit; a frame this
        // update cannot paint (not laid out yet, throttled, or committed
        // after the Page's last paint) takes it here.
        self.state.FrameTree().DidBeginRenderingForUnpaintedFrames();
        let prologue_trace = browser_tracing::span("lifecycle", "Page.BeginMainFramePrologue");
        let render_start = self.state.InteractionEventClock().Now();
        // WindowPerformance::OnBeginMainFrame / SetRenderStartTime of every
        // local frame's Window (event timing is per Window).
        {
            let main = self.state.MainWindowPerformanceTiming().EventTimingSource();
            main.OnBeginMainFrame(args.source_id);
            main.SetRenderStartTimeForPendingEvents(render_start);
        }
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if Rc::ptr_eq(&frame, &self.state.FrameTree().main_frame) {
                continue;
            }
            if let Some(performance) = frame
                .window_performance_timing
                .borrow()
                .ExistingEventTimingSource()
            {
                performance.OnBeginMainFrame(args.source_id);
                performance.SetRenderStartTimeForPendingEvents(render_start);
            }
        }
        drop(prologue_trace);
        self.begin_frame.requested = false;
        self.state.animation_begin_frame_requested.set(false);
        let executing = std::mem::replace(&mut self.begin_frame.executing, true);
        // Image/font completions remain macro tasks. A rendering
        // opportunity must not add unrelated resource callbacks to input/rAF.
        let completion_scope = self.state.MainFrameLoader().BeginRenderingOpportunity();
        let result = (|| {
            let profile = browser_tracing::profile_input()
                .then(Instant::now);
            // WebFrameWidgetImpl::BeginMainFrame runs input and animation
            // before the one lifecycle update; a hit test that needs current
            // geometry forces its own (LayoutView::HitTest ->
            // UpdateLifecycleToPrePaintClean through the frame view).
            // BitmapImage / SVGImage animation: every frame's Document
            // advances its animated images at this BeginFrame.
            for frame in self.state.FrameTree().FramesInTreeOrder() {
                let Some(doc) = frame.CurrentDocument() else {
                    continue;
                };
                let Some(resources) = doc.Resources() else {
                    continue;
                };
                if resources.HasAnimatedImages() {
                    resources.SampleAnimatedImages(
                        args.frame_time,
                        args.sequence_number,
                        &mut doc.ResourceClient(),
                    )?;
                }
            }
            // WidgetBase::BeginMainFrame (widget_base.cc:1160-1186) first
            // dispatches the rAF-aligned input queue (MainThreadEventQueue::
            // DispatchRafAlignedInput, main_thread_event_queue.cc:715-759:
            // the snapshot of queued events, no lifecycle between them) and
            // only then calls the client's WebFrameWidgetImpl::BeginMainFrame,
            // which recomputes hover and animates (web_frame_widget_impl.cc:
            // 3038-3070).
            let initial_done = profile.map(|start| start.elapsed());
            {
                let _trace = browser_tracing::span("lifecycle", "Page.DrainFrameInputs");
                self.DrainFrameInputs()?;
            }
            // WebFrameWidgetImpl::BeginMainFrame (web_frame_widget_impl.cc:
            // 3050-3055): EventHandler::RecomputeMouseHoverStateIfNeeded of
            // the local root, after the rAF-aligned input and before
            // Page::Animate. Layout (LocalFrameView::PerformPostLayoutTasks,
            // local_frame_view.cc:1921-1925), a committed navigation or a
            // scroll that ended marked the hover state dirty
            // (MouseEventManager::MarkHoverStateDirty); the manager clears
            // the bit itself before its synthetic move, including on an
            // inactive Page (mouse_event_manager.cc RecomputeMouseHover-
            // StateIfNeeded), so listeners that force layout re-dirty it for
            // the following frame.
            let root = self.state.FrameTree().root;
            // While a new Document has no first frame its widget defers
            // main-frame updates (WidgetInputHandlerManager's
            // kDeferMainFrameUpdates window), so Chromium runs no
            // BeginMainFrame hover recompute: the dirty bit waits for the
            // first frame instead of hit testing a Document with none.
            let hover_dirty = self.state.interaction_engine.HoverStateDirty(root)
                && self.HasPresentedFrame();
            if hover_dirty {
                if let Some(point) = self.state.interaction_engine.LastKnownMousePosition(root) {
                    // The synthetic move hit tests MouseEventManager's last
                    // known position, which a DevTools-intercepted drag
                    // leaves at the move that started the drag.
                    browser_tracing::instant(
                        "input",
                        "Page.SyntheticHoverMove",
                        &[("x", f64::from(point.x())), ("y", f64::from(point.y()))],
                    );
                    // This synthetic move deliberately bypasses the ordinary
                    // input lifecycle wrapper. A compositor scroll can retain
                    // Layout geometry while replacing the fragment-local
                    // PrePaint revision, so prove resident layer order before
                    // entering EventHandler's no-lifecycle hit test.
                    super::frame_view_host::PreparePrePaintClean(&self.state.FrameTree().main_frame)
                        .map_err(|error| io::Error::other(format!(
                            "synthetic hover geometry: {error:?}"
                        )))?;
                    self.RecomputeMouseHoverStateWithoutLifecycle()?;
                }
            }
            // Page::Animate (page.cc:1524-1532): AutoscrollController::Animate
            // first, then PageAnimator::ServiceScriptedAnimations.
            let mut scroll_trace = browser_tracing::span("lifecycle", "Page.AnimateScrolls");
            let compositor_now = self.state.compositor_executor.TimeTicks(args.frame_time);
            // AutoscrollController::Animate updates selection and invokes the
            // same resident LayoutBox autoscroll on each rendering opportunity,
            // in the frame of the autoscrolling LayoutObject. Script listeners
            // borrow that frame's runtime only for this call.
            let autoscroll_frame = self.state.interaction_engine.AutoscrollAnimationFrame();
            let autoscroll_active = autoscroll_frame.is_some();
            if let Some(frame) = autoscroll_frame {
                // Preserve the compositor clock origin while crossing into
                // Blink's independent source input timestamp value type.
                let autoscroll_now =
                    interaction::events::TimeTicks::FromInternalValue(
                        compositor_now.since_origin().InMicroseconds(),
                    );
                let result = self.state.WithFrameTurn(frame, |engine, document, script| {
                    engine.Apply(
                        frame,
                        interaction::mutation::InteractionMutation::SelectionAutoscroll(
                            autoscroll_now,
                        ),
                        interaction::mutation::TurnScope::Document(document).WithScript(script),
                    )
                });
                if let Some(Err(error)) = result {
                    return Err(io::Error::other(error.to_string()));
                }
            }
            scroll_trace.set("autoscroll", autoscroll_active as u8 as f64);
            drop(scroll_trace);
            // PageAnimator::ServiceScriptedAnimations (page_animator.cc:
            // 122-358) runs each HTML "update the rendering" step for every
            // local frame's Document in tree order before the next step.
            //
            // Step 7 (page_animator.cc:248-254): Document::
            // FlushAutofocusCandidates. EnqueueAutofocus queues on the
            // top-level Document (element.cc:617-621), the local root's.
            {
                let _trace = browser_tracing::span("lifecycle", "Page.FlushAutofocusCandidates");
                let root = self.state.FrameTree().root;
                let result = self.state.WithFrameTurn(root, |engine, document, script| {
                    engine.Apply(
                        root,
                        interaction::mutation::InteractionMutation::FlushAutofocusCandidates,
                        interaction::mutation::TurnScope::Document(document).WithScript(script),
                    )
                });
                match result {
                    None | Some(Ok(_)) | Some(Err(interaction::output::InteractionError::DetachedFrame)) => {}
                    Some(Err(error)) => return Err(io::Error::other(error)),
                }
            }
            // Step 9 (page_animator.cc:263-272): the scroll steps, the scroll
            // events each frame's ScrollableAreas queued (they stay off the
            // ordinary task queue so page loading cannot delay scroll-driven
            // lazy loading).
            let frames = self.state.FrameTree().FramesInTreeOrder();
            for frame in &frames {
                if let Some(window) = frame.DomWindow() {
                    let _trace =
                        browser_tracing::span("lifecycle", "Page.DispatchPendingScrollEvents");
                    window.DispatchScrollEvents();
                }
            }
            let input_done = profile.map(|start| start.elapsed());
            // Step 11 (page_animator.cc:289-320, EventTimingMatchingHTML is
            // stable): UpdateAnimationsForDocument → LocalFrameView::
            // ServiceScrollAnimations (local_frame_view.cc:3873-3904) ticks
            // the frame's ScrollAnimators and ProgrammaticScrollAnimators
            // (ScrollableArea::ServiceScrollAnimations) and then the document
            // timeline (DocumentAnimations::
            // UpdateAnimationTimingForAnimationFrame, document_animations.cc:
            // 189-207), then dispatches the frame's animation-frame events.
            // Scroll events the tick queues wait for the next frame's step 9;
            // requestAnimationFrame (step 14) observes the new offset.
            {
                let _trace = browser_tracing::span("lifecycle", "Page.ServiceScrollAnimations");
                if self.state.interaction_engine.TickAnimations(compositor_now) {
                    self.state.animation_begin_frame_requested.set(true);
                }
            }
            for frame in &frames {
                let Some(doc) = frame.CurrentDocument() else {
                    continue;
                };
                let _trace = browser_tracing::span("lifecycle", "Page.AnimateBeginFrame");
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::BeginFrame {
                        source_id: args.source_id,
                        begin_frame_sequence: args.sequence_number,
                        frame_time: args.frame_time,
                    },
                );
                // The frame's own Window clock maps the frame time to its
                // DOMHighResTimeStamp.
                let timeline_time = frame
                    .window_performance_timing
                    .borrow()
                    .MonotonicTimeToDOMHighResTimeStamp(args.frame_time);
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::UpdateAnimationTimingForAnimationFrame {
                        timeline_time,
                    },
                );
                // The CSS transition / animation events the timeline update
                // queued, and the other animation-frame events.
                match frame.DomWindow() {
                    Some(window) => {
                        window.DispatchAnimationFrameEvents();
                    }
                    // A Document without a current Window has no listeners;
                    // its queue empties.
                    None => {
                        doc.document.borrow().GetDocument().TakePendingAnimationFrameEvents();
                    }
                }
            }
            // Step 14 (page_animator.cc:332-348): every frame's
            // requestAnimationFrame callbacks, after step 11 ran for all of
            // them.
            for frame in &frames {
                if frame.CurrentDocument().is_none() {
                    continue;
                }
                if let Some(window) = frame.DomWindow() {
                    let _trace =
                        browser_tracing::span("lifecycle", "Page.RunAnimationFrameCallbacks");
                    window.ServiceScriptedAnimations(args.frame_time);
                }
            }
            for frame in &frames {
                let Some(doc) = frame.CurrentDocument() else {
                    continue;
                };
                // PendingAnimations::Update (pending_animations.cc:62-200):
                // the script animations' pending play / pause tasks commit
                // at this frame's timeline time; their ready promises settle
                // in a posted task. PageAnimator::PostAnimate then unlocks
                // the animation clock when no requestAnimationFrame waits.
                let _trace = browser_tracing::span("lifecycle", "Page.UpdatePendingAnimations");
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::UpdatePendingAnimations,
                );
                let notified = doc
                    .animation_engine
                    .borrow()
                    .ScriptAnimations()
                    .HasNotifications();
                let window = frame.DomWindow();
                let pending_raf = window
                    .as_ref()
                    .is_some_and(|window| window.HasPendingAnimationFrames());
                if let (Some(window), true) = (&window, notified) {
                    window.PostAnimationNotifications();
                }
                self.state.ApplyFrameAnimationMutation(
                    frame,
                    &doc,
                    animation::AnimationMutation::PostAnimate {
                        next_frame_has_pending_raf: pending_raf,
                    },
                );
            }
            drop(frames);
            let animation_done = profile.map(|start| start.elapsed());
            self.UpdateFrameAndStartVisibleDeferredImages()?;
            // The end of the rendering update (LocalFrameView::
            // UpdateLifecyclePhases after paint, PendingAnimations::Update):
            // the CSS transitions this frame's style update played started
            // at its timeline time; a style update forced before the next
            // frame leaves the transitions it plays pending until then.
            let frames = self.state.FrameTree().FramesInTreeOrder();
            for frame in &frames {
                if let Some(doc) = frame.CurrentDocument() {
                    self.state.ApplyFrameAnimationMutation(
                        frame,
                        &doc,
                        animation::AnimationMutation::RenderingUpdateFinished,
                    );
                }
            }
            drop(frames);
            let lifecycle_done = profile.map(|start| start.elapsed());
            {
                let _trace = browser_tracing::span("lifecycle", "Page.UpdateCursor");
                self.UpdateCursor();
            }
            if let Some(start) = profile {
                let total = start.elapsed();
                if total >= std::time::Duration::from_millis(16) {
                    let ms = |time: std::time::Duration| time.as_secs_f64() * 1000.0;
                    eprintln!(
                        "page-begin-frame-stages sequence={} initial_ms={:.3} input_ms={:.3} animation_ms={:.3} lifecycle_ms={:.3} cursor_ms={:.3} total_ms={:.3}",
                        args.sequence_number,
                        ms(initial_done.unwrap()),
                        ms(input_done.unwrap() - initial_done.unwrap()),
                        ms(animation_done.unwrap() - input_done.unwrap()),
                        ms(lifecycle_done.unwrap() - animation_done.unwrap()),
                        ms(total - lifecycle_done.unwrap()),
                        ms(total)
                    );
                }
            }
            Ok(())
        })();
        self.state.MainFrameLoader().EndRenderingOpportunity(completion_scope);
        self.begin_frame.executing = executing;
        self.RequestBeginFrameIfNeeded();
        {
            // Per-frame FontEngine metrics (AGENTS.md 1.3): one drain per
            // rendering opportunity covers this frame's style, layout and
            // paint plus any synchronous script queries since the last frame.
            // TakeMetrics emits the full `FontEngine.Metrics.*` instants; the
            // frame span carries the headline counts for attribution.
            let fonts = self
                .state
                .FrameEnvironment()
                .font_engine
                .clone()
                .map(|engine| engine.with_mut(|engine| engine.TakeMetrics()))
                .unwrap_or_default();
            trace.set("font_shape_calls", fonts.shape_calls as f64);
            trace.set("font_shaped_code_units", fonts.shaped_code_units as f64);
            trace.set("font_shape_cache_hits", fonts.shape_cache_hits as f64);
            trace.set("font_shape_cache_misses", fonts.shape_cache_misses as f64);
            trace.set("font_resolve_calls", fonts.resolve_font_calls as f64);
            trace.set("font_fallback_candidates", fonts.fallback_candidates as f64);
            trace.set("font_system_queries", fonts.system_queries as f64);
        }
        trace.set("success", result.is_ok() as u8 as f64);
        trace.set(
            "presented_sequence",
            self.painted_sequence.unwrap_or(0) as f64,
        );
        result
    }
    /// Preserve event order before an immediate event. This boundary performs
    /// lifecycle work, but animation callbacks still await their BeginFrame.
    pub(crate) fn FlushFrameInputs(&mut self) -> io::Result<()> {
        self.FlushFrameInputsWith(true)
    }

    fn FlushFrameInputsWith(&mut self, raf_aligned: bool) -> io::Result<()> {
        let _trace = browser_tracing::span("lifecycle", "Page.FlushFrameInputs");
        if !self.HasPendingFrameInput() {
            return Ok(());
        }
        let executing = std::mem::replace(&mut self.begin_frame.executing, true);
        let completion_scope = self.state.MainFrameLoader().BeginRenderingOpportunity();
        let result = (|| {
            // Before the first frame, the queued input waits for geometry.
            if !self.HasPresentedFrame() {
                self.UpdateFrameAndStartVisibleDeferredImages()?;
            }
            self.DrainFrameInputsWith(raf_aligned)?;
            for frame in self.state.FrameTree().FramesInTreeOrder() {
                if let Some(window) = frame.DomWindow() {
                    window.DispatchScrollEvents();
                    window.DispatchAnimationFrameEvents();
                }
            }
            self.UpdateFrameAndStartVisibleDeferredImages()?;
            self.UpdateCursor();
            Ok(())
        })();
        self.state.MainFrameLoader().EndRenderingOpportunity(completion_scope);
        self.begin_frame.executing = executing;
        self.RequestBeginFrameIfNeeded();
        result
    }
    fn DrainFrameInputs(&mut self) -> io::Result<()> {
        self.DrainFrameInputsWith(true)
    }

    fn DrainFrameInputsWith(&mut self, raf_aligned: bool) -> io::Result<()> {
        let mut trace = browser_tracing::span("lifecycle", "Page.DrainFrameInputs");
        let mut dispatched = 0usize;
        // Loading may not have produced any hit-test geometry yet. Keep these
        // events queued rather than dispatching against an invented empty page.
        if !self.HasPresentedFrame() {
            return Ok(());
        }
        // Clone only the queue owner so its client callback can synchronously
        // borrow Page. The translated queue retains the dispatch snapshot and
        // acknowledgement lifetime; no second host queue is materialized.
        let inputs = self.MainThreadEventQueue().clone();
        let dispatch =
            |entry: interaction::input_events::QueuedFrameInput,
             packet: interaction::input_events::BorrowedInputPacket<'_>| {
                let dispatch_started = Instant::now();
                let _input_context = browser_tracing::enabled().then(|| {
                    browser_tracing::scope(browser_tracing::Context {
                        input_id: browser_tracing::instant_id(entry.queued_at),
                        ..Default::default()
                    })
                });
                let mut input_trace = browser_tracing::span("input", "Page.DispatchFrameInput");
                input_trace.set("samples", entry.samples as f64);
                input_trace.set(
                    "kind",
                    if matches!(&entry.input, InputEvent::Wheel(_)) {
                        1.0
                    } else {
                        2.0
                    },
                );
                if let InputEvent::Wheel(wheel) = &entry.input {
                    input_trace.set("delta_x", wheel.delta.x);
                    input_trace.set("delta_y", wheel.delta.y);
                    input_trace.set("compositor_owned", wheel.compositor_owned as u8 as f64);
                }
                if let InputEvent::Mouse(mouse) = &entry.input {
                    input_trace.set("mouse_type", mouse.r#type as u8 as f64);
                    input_trace.set("host_buttons", mouse.buttons as f64);
                    if let Some(web) = packet
                        .Event()
                        .AsAny()
                        .downcast_ref::<
                            interaction::input_events::web::WebMouseEvent,
                        >()
                    {
                        input_trace.set("web_button", web.pointer_properties.button as i16 as f64);
                        input_trace.set("web_modifiers", web.GetModifiers() as f64);
                        input_trace.set(
                            "web_x",
                            f64::from(web.pointer_properties.PositionInWidget().x()),
                        );
                        input_trace.set(
                            "web_y",
                            f64::from(web.pointer_properties.PositionInWidget().y()),
                        );
                    }
                }
                let result = self.DispatchInputWithoutLifecyclePacketFromBrowser(
                    &entry.input,
                    Some(packet),
                    entry.browser_gesture_dispatch_id.is_some(),
                );
                if result.is_ok() && matches!(&entry.input, InputEvent::Touch(_)) {
                    inputs.SetTouchAction(self.Interaction().Query().CurrentTouchActionForGesture());
                }
                let consumed = result.as_ref().is_ok_and(|result| {
                if matches!(&entry.input, InputEvent::Gesture(_)) {
                    result.input_result.map_or(result.default_prevented, |result| result != interaction::output::WebInputEventResult::kNotHandled)
                } else {
                    result.default_prevented
                }
            });
                let default_prevented =
                    result.as_ref().is_ok_and(|result| result.default_prevented);
                let result = result.map(|result| {
                    input_trace.set("default_prevented", result.default_prevented as u8 as f64);
                });
                self.begin_frame.dispatched.push(DispatchedFrameInput {
                    input: entry.input,
                    queued_at: entry.queued_at,
                    samples: entry.samples,
                    default_prevented,
                    dispatch_started,
                    dispatch_finished: Instant::now(),
                });
                dispatched += 1;
                trace.set("dispatched_inputs", dispatched as f64);
                // MainThreadEventQueue::DispatchRafAlignedInput dispatches the
                // queue snapshot without a lifecycle update between events.  A
                // wheel phase boundary prevents coalescing, but it does not make
                // style/layout/paint run between Ended and a following Began.
                // UpdateRendering resolves the complete batch below, after input
                // dispatch and before rAF observes the resulting state.
                result.map(|_| consumed)
            };
        inputs.TryDispatchPacket(raf_aligned, dispatch)?;
        self.DispatchGeneratedGestures(&inputs)
    }
}
