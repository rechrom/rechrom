//! Page's owner-thread BeginFrame entry. The embedder produces frame times;
//! interaction owns coalescing, and Page owns dispatch and lifecycle ordering.
use super::*;
use foundation::begin_frame::BeginFrameArgs;
use interaction::input_events::{
    web::{InputEventResultState, WebMouseWheelEvent},
    ConvertedWebInputEvent, InputEvent, OwnedInputPacket, TouchDisposition, TouchEvent,
    TouchEventType, WebGestureEvent, WheelEvent, WidgetInput,
};
use std::time::Instant;

/// Owned messages from the impl sequence. Unlike general PageHostInput,
/// these carry no borrowed or thread-affine objects across the mailbox.
pub enum CompositorMessage {
    Clock(PageCompositorClockMapping),
    Swap { requests: Vec<u64>, frame_token: Option<u32>, at: Instant },
    Presented(PageFramePresentationFeedback),
    FindScrollTargets(Vec<FindScrollTargetRequest>),
    Wheel {
        document_generation: u64,
        wheel: WheelEvent,
        event: Option<WebMouseWheelEvent>,
        queued_at: Instant,
        samples: usize,
        effects: Vec<FindScrollTargetRequest>,
    },
    Touch { touch: TouchEvent, packet: OwnedInputPacket, ack: TouchDisposition, queued_at: Instant },
    Gesture { document_generation: u64, dispatch_id: u64, gesture: WebGestureEvent },
}

impl Page {
    /// WidgetInputHandlerManager checks the receiving document, then queues
    /// the packet or retires its callback on the bound compositor runner.
    pub(super) fn ApplyCompositorMessage(&mut self, message: CompositorMessage) -> io::Result<()> {
        use CompositorMessage::*;
        match message {
            Clock(clock) => self.BindExternalCompositorPresentationClock(clock),
            Swap { requests, frame_token, at } => match frame_token {
                Some(token) => self.EventTimingDidSwap(requests, token, at),
                None => self.EventTimingDidNotSwap(requests, at),
            },
            Presented(feedback) => self.EventTimingDidPresent(feedback),
            FindScrollTargets(effects) => self.FindScrollTargetsOnMainThread(effects)?,
            Wheel { document_generation, wheel, event, queued_at, samples, effects } => {
                if document_generation != self.InputDocumentGeneration() {
                    return self.DiscardWheelForDetachedDocument(&wheel);
                }
                self.FindScrollTargetsOnMainThread(effects)?;
                let packet = event.map(|event| OwnedInputPacket::FromCanonical(ConvertedWebInputEvent::Wheel(event)));
                self.Lifecycle().Input()?.QueueFrameInputWithPacket(
                    InputEvent::Wheel(wheel), packet, queued_at, samples, None,
                )?;
            }
            Touch { touch, packet, mut ack, queued_at } => {
                browser_tracing::instant("input", "Touch.Document", &[("id", ack.unique_touch_event_id as f64)]);
                if ack.document_generation != self.InputDocumentGeneration() {
                    return Ok(());
                }
                if !self.HasPresentedFrame() {
                    // A suppressed blocking touch must still retire its packet.
                    if !touch.compositor_nonblocking {
                        ack.consumed = true;
                        self.state.widget.PostCompositorTask(CompositorThreadTask::TouchEventAck(ack));
                    }
                    return Ok(());
                }
                if let (Some(request), TouchEventType::kStart, [point]) =
                    (touch.text_input_request, touch.r#type, touch.points.as_slice())
                {
                    if let Some(target) = self.TextInputTargetAt(point.position) {
                        self.state.view_client.borrow_mut().DidFindTouchTextInputTarget(request, target);
                    }
                }
                self.QueueCanonicalFrameInput(InputEvent::Touch(touch), packet, queued_at, 1)?;
            }
            Gesture { document_generation, dispatch_id, gesture } => {
                if document_generation == self.InputDocumentGeneration() {
                    self.QueueBrowserGesture(gesture, dispatch_id, Instant::now())?;
                } else {
                    self.state.widget.PostCompositorTask(CompositorThreadTask::GestureEventAck {
                        dispatch_id,
                        result: InputEventResultState::kNoConsumerExists,
                    });
                }
            }
        }
        Ok(())
    }

    /// The widget's MainThreadEventQueue: WidgetInputHandlerManager's
    /// `input_event_queue_` (widget_input_handler_manager.cc:307-312), owned
    /// by the EventHandlingUnit; the Page only routes its inputs through it.
    pub(super) fn MainThreadEventQueue(&self) -> Option<WidgetInput<'_>> {
        Some(self.state.InteractionEngine()?.WidgetInput())
    }
    pub fn InputDocumentGeneration(&self) -> u64 {
        self.MainThreadEventQueue().map_or(0, |input| input.InputDocumentGeneration())
    }
    pub fn DiscardWheelForDetachedDocument(
        &mut self,
        wheel: &interaction::input_events::WheelEvent,
    ) -> io::Result<()> {
        for acknowledgement in interaction::output::WheelDOMAcknowledgements(wheel, false) {
            self.Lifecycle()
                .Input()?
                .RouteImplInput(InputToImpl::WheelDOMAcknowledgement {
                    request: acknowledgement.request,
                    default_prevented: false,
                })?;
        }
        Ok(())
    }
    /// Both compositor handles belong to the same widget stream.
    pub fn TouchInput(&self) -> Option<(
        interaction::input_events::TouchInputRouter,
        interaction::input_events::web::GestureTouchActionFilterHandle,
    )> {
        let input = self.MainThreadEventQueue()?;
        let mut router = input.TouchRouter();
        if let Some(registry) = self.state.MainFrame().GetEventHandlerRegistry() {
            router.BindTouchConsumers(registry.TouchConsumers(), registry.PassiveTouchStartOrMove());
        }
        Some((router, input.TouchActionFilterHandle()))
    }
    /// LayerTreeHost::RequestedMainFramePending, which WidgetBaseInputHandler
    /// hands MainThreadScheduler::DidHandleInputEventOnMainThread as
    /// `is_frame_expected`: a main frame is requested after this input.
    pub fn RequestedMainFramePending(&self) -> bool {
        self.state.widget.NeedsBeginMainFrame() || self.begin_frame.requested
    }

    pub(super) fn QueueFrameInput(
        &mut self,
        input: InputEvent,
        queued_at: Instant,
        samples: usize,
    ) -> io::Result<()> {
        self.Lifecycle()
            .Input()?
            .QueueFrameInputWithPacket(input, None, queued_at, samples, None)
    }
    pub(super) fn QueueCanonicalFrameInput(
        &mut self,
        input: InputEvent,
        packet: interaction::input_events::OwnedInputPacket,
        queued_at: Instant,
        samples: usize,
    ) -> io::Result<()> {
        self.Lifecycle().Input()?.QueueFrameInputWithPacket(
            input,
            Some(packet),
            queued_at,
            samples,
            None,
        )
    }
    pub(super) fn QueueBrowserGesture(
        &mut self,
        gesture: interaction::input_events::WebGestureEvent,
        dispatch_id: u64,
        queued_at: Instant,
    ) -> io::Result<()> {
        let packet = interaction::input_events::OwnedInputPacket::FromCanonical(
            interaction::input_events::ConvertedWebInputEvent::Gesture(gesture.clone()),
        );
        self.Lifecycle().Input()?.QueueFrameInputWithPacket(
            InputEvent::Gesture(gesture),
            Some(packet),
            queued_at,
            1,
            Some(dispatch_id),
        )
    }
    pub(crate) fn HasPendingWheelFrameInput(&self) -> bool {
        self.MainThreadEventQueue().is_some_and(|input| input.HasWheel())
    }
    pub fn TakeDispatchedFrameInputs(&mut self) -> Vec<DispatchedFrameInput> {
        std::mem::take(&mut self.begin_frame.dispatched)
    }
    /// Run Page's rendering opportunity for a compositor-issued main frame.
    /// The platform only delivers the frame; Page owns input, animation,
    /// style/layout/paint ordering and the resulting immutable frame state.
    pub fn UpdateRendering(&mut self, args: BeginFrameArgs) -> io::Result<()> {
        if !self.HasRendering() { return Err(rendering::NoRendering()); }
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
            self.Lifecycle().RequestBeginFrameIfNeeded();
            trace.set("duplicate", 1.0);
            return Ok(());
        }
        self.begin_frame.last_frame = Some((args.source_id, args.sequence_number));
        let mut lifecycle = self.Lifecycle();
        let animator = super::lifecycle::page_animator::PageAnimator {
            state: lifecycle.state,
            args: &args,
        };
        animator.BeginMainFrame();
        lifecycle.begin_frame.requested = false;
        lifecycle.state.animation_begin_frame_requested.set(false);
        let result = lifecycle.WithRenderingOpportunity(|cycle| {
            let profile = browser_tracing::profile_input().then(Instant::now);
            // WebFrameWidgetImpl::BeginMainFrame runs input and animation
            // before the one lifecycle update; a hit test that needs current
            // geometry forces its own (LayoutView::HitTest ->
            // UpdateLifecycleToPrePaintClean through the frame view).
            animator.SampleAnimatedImages()?;
            let initial_done = profile.map(|start| start.elapsed());
            if let Some(mut handler) = cycle.OptionalInput() {
                handler.Service(input::ScheduledInput::BeginFrame)?;
            }
            let now = animator.AnimateScrolls()?;
            let frames = animator.DispatchResizeAndScrollEvents()?;
            let input_done = profile.map(|start| start.elapsed());
            animator.ServiceScriptedAnimations(&frames, now);
            drop(frames);
            let animation_done = profile.map(|start| start.elapsed());
            cycle.UpdateFrameAndStartVisibleDeferredImages()?;
            animator.RenderingUpdateFinished();
            let lifecycle_done = profile.map(|start| start.elapsed());
            {
                let _trace = browser_tracing::span("lifecycle", "Page.UpdateCursor");
                cycle.UpdateCursor();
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
        });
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
        // The color sampler is a visual hit test over the completed frame.
        let result = match &self.state.interaction {
            Some(registered) => result.and_then(|()| registered.SampleTopEdge(self)),
            None => result,
        };
        trace.set("success", result.is_ok() as u8 as f64);
        trace.set(
            "presented_sequence",
            self.presentation.CurrentSequence().unwrap_or(0) as f64,
        );
        result
    }
}

impl super::lifecycle::PageLifecycle<'_> {
    /// EventHandler requires a committed fragment/PrePaint snapshot before it
    /// enters hit testing. An ordinary input task is not itself a BeginFrame,
    /// but it cannot defer this synchronous lifecycle barrier to the next pulse:
    /// script, focus or a geometry query may have left a frame's Document
    /// below kPaintClean since the presented frame.
    pub(super) fn CompleteLifecycleForImmediateInput(&mut self) -> io::Result<()> {
        let frames_clean =
            self.presentation.CurrentSequence().is_some() && self.state.AllFramesPaintClean();
        if !self.state.widget.NeedsBeginMainFrame() && frames_clean {
            return Ok(());
        }
        if self.presentation.CurrentSequence().is_some() && !frames_clean {
            // A forced layout replaced the resident result without Paint:
            // the lifecycle must run even though no visual update was
            // scheduled since.
            self.state.ScheduleVisualUpdate();
        }
        self.WithRenderingOpportunity(Self::UpdateFrameIfNeeded)
    }
}

impl super::input::WidgetInputHandler<'_, '_> {
    pub(super) fn DispatchScheduledInput(&mut self, input: input::ScheduledInput) -> io::Result<()> {
        match input {
            input::ScheduledInput::Task { flush } => {
                self.queue.RunGestureTimeouts();
                self.DispatchGeneratedGestures()?;
                if flush {
                    self.FlushFrameInputs()?;
                }
                Ok(())
            }
            input::ScheduledInput::BeginFrame => self.DispatchFrameInput(),
            input::ScheduledInput::Impl(request) => self.RouteImplInput(request),
        }
    }

    fn DispatchGeneratedGestures(&mut self) -> io::Result<()> {
        for mut gesture in self.queue.TakeGeneratedGestures() {
            if !self.lifecycle.state.widget.IsExternal() {
                compositor_input::ScaleGestureForRenderer(&mut gesture);
            }
            let packet = interaction::input_events::OwnedInputPacket::FromCanonical(
                interaction::input_events::ConvertedWebInputEvent::Gesture(gesture.clone()),
            );
            self.HandleInputEvent(&InputEvent::Gesture(gesture), Some(packet.Borrow()), false)?;
        }
        Ok(())
    }
    fn QueueFrameInputWithPacket(
        &mut self,
        input: InputEvent,
        packet: Option<interaction::input_events::OwnedInputPacket>,
        queued_at: Instant,
        samples: usize,
        browser_gesture_dispatch_id: Option<u64>,
    ) -> io::Result<()> {
        if !self.queue.PrepareInput(
            &input,
            self.lifecycle.state.FrameEnvironment().layout_zoom_factor as f32,
            self.lifecycle
                .state
                .MainFrame()
                .DomWindow()
                .is_some_and(|scripts| scripts.HasPointerRawUpdateEventHandlers()),
            browser_gesture_dispatch_id,
        ) {
            self.FlushFrameInputs()?;
            let dispatch_started = Instant::now();
            let result = self.Dispatch(&input);
            let default_prevented = result.as_ref().is_ok_and(|result| result.default_prevented);
            self.lifecycle
                .begin_frame
                .dispatched
                .push(DispatchedFrameInput {
                    input,
                    queued_at,
                    samples,
                    default_prevented,
                    dispatch_started,
                    dispatch_finished: Instant::now(),
                });
            return result.map(|_| ());
        }
        self.queue.Enqueue(input, packet, queued_at, samples, browser_gesture_dispatch_id);
        if self.lifecycle.begin_frame.source.is_none() {
            self.FlushFrameInputs()
        } else if self.queue.NeedsDispatchTask() {
            self.FlushFrameInputsWith(false)
        } else {
            self.lifecycle.RequestBeginFrameIfNeeded();
            Ok(())
        }
    }
    fn DispatchFrameInput(&mut self) -> io::Result<()> {
        // WidgetBase::BeginMainFrame (widget_base.cc:1160-1186) first
        // dispatches the rAF-aligned input queue (MainThreadEventQueue::
        // DispatchRafAlignedInput, main_thread_event_queue.cc:715-759:
        // the snapshot of queued events, no lifecycle between them) and
        // only then calls the client's WebFrameWidgetImpl::BeginMainFrame,
        // which recomputes hover and animates (web_frame_widget_impl.cc:
        // 3038-3070).
        self.DrainFrameInputsWith(true)?;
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
        let root = self.lifecycle.state.MainFrame().state.Identity();
        // While a new Document has no first frame its widget defers
        // main-frame updates (WidgetInputHandlerManager's
        // kDeferMainFrameUpdates window), so Chromium runs no
        // BeginMainFrame hover recompute: the dirty bit waits for the
        // first frame instead of hit testing a Document with none.
        let hover_dirty = self.engine.HoverStateDirty(root)
            && self.lifecycle.presentation.CurrentSequence().is_some();
        if hover_dirty {
            if let Some(point) = self.engine.LastKnownMousePosition(root)
            {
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
                super::frame_view_host::PreparePrePaintClean(
                    self.lifecycle.state.MainFrame(),
                )
                .map_err(|error| {
                    io::Error::other(format!("synthetic hover geometry: {error:?}"))
                })?;
                self.RecomputeMouseHoverStateWithoutLifecycle()?;
            }
        }
        Ok(())
    }

    /// Preserve event order before an immediate event. This boundary performs
    /// lifecycle work, but animation callbacks still await their BeginFrame.
    pub(crate) fn FlushFrameInputs(&mut self) -> io::Result<()> {
        self.FlushFrameInputsWith(true)
    }

    fn FlushFrameInputsWith(&mut self, raf_aligned: bool) -> io::Result<()> {
        let _trace = browser_tracing::span("lifecycle", "Page.FlushFrameInputs");
        if self.queue.IsEmpty() {
            return Ok(());
        }
        // MainThreadEventQueue::DispatchEvents (main_thread_event_queue.cc:
        // 609-683) can run outside BeginMainFrame.
        // Keep the same allocation scope as UpdateRendering and Dispatch so
        // nested hit tests cannot synchronously collect the layout heap between
        // samples. The document owner services allocation pressure after input.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        self.lifecycle.WithRenderingOpportunity(|cycle| {
            // Before the first frame, the queued input waits for geometry.
            if cycle.presentation.CurrentSequence().is_none() {
                cycle.UpdateFrameAndStartVisibleDeferredImages()?;
            }
            cycle.Input()?.DrainFrameInputsWith(raf_aligned)?;
            for frame in cycle.state.MainFrame().FramesInTreeOrder() {
                if let Some(window) = frame.DomWindow() {
                    window.DispatchScrollEvents();
                    window.DispatchAnimationFrameEvents();
                }
            }
            cycle.UpdateFrameAndStartVisibleDeferredImages()?;
            cycle.UpdateCursor();
            Ok(())
        })
    }

    fn DrainFrameInputsWith(&mut self, raf_aligned: bool) -> io::Result<()> {
        let mut trace = browser_tracing::span("lifecycle", "Page.DrainFrameInputs");
        let mut dispatched = 0usize;
        // Loading may not have produced any hit-test geometry yet. Keep these
        // events queued rather than dispatching against an invented empty page.
        if self.lifecycle.presentation.CurrentSequence().is_none() {
            return Ok(());
        }
        // Keep the queue borrow independent of the handler during dispatch.
        let inputs = self.queue;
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
                        .downcast_ref::<interaction::input_events::web::WebMouseEvent>(
                    ) {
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
                let result = self.HandleInputEvent(
                    &entry.input,
                    Some(packet),
                    entry.browser_gesture_dispatch_id.is_some(),
                );
                if result.is_ok() && matches!(&entry.input, InputEvent::Touch(_)) {
                    inputs
                        .SetTouchAction(self.Interaction().Query().CurrentTouchActionForGesture());
                }
                let consumed = result.as_ref().is_ok_and(|result| {
                    if matches!(&entry.input, InputEvent::Gesture(_)) {
                        result
                            .input_result
                            .map_or(result.default_prevented, |result| {
                                result != interaction::output::WebInputEventResult::kNotHandled
                            })
                    } else {
                        result.default_prevented
                    }
                });
                let default_prevented =
                    result.as_ref().is_ok_and(|result| result.default_prevented);
                let result = result.map(|result| {
                    input_trace.set("default_prevented", result.default_prevented as u8 as f64);
                });
                self.lifecycle
                    .begin_frame
                    .dispatched
                    .push(DispatchedFrameInput {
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
        self.DispatchGeneratedGestures()
    }
}
