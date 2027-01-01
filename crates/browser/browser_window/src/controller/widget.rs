//! The window's compositor-side widget. Route input, report acknowledgements
//! and attach window metadata to submissions delivered to Viz.
use super::{document::Command, page::{Event, EventSink}};
use crate::controller::viewport::Viewport;
use window_compositor::{BeginFrame, BeginFrameId, ContentFrameProvenance, FrameProvenance, PageFrame, PageFrameSink};
use browser::page::{
    CompositorThreadTask as Task, CompositorWheelResult, FindScrollTargetRequest, PageChildCompositorFrame,
    PageReturnedResource,
};
use browser::{FrameSignal, PageCompositor};
use browser_renderer::{
    CompositorCommand, CompositorQueue, Executor, ExecutorTask, Next, TaskKind, TaskRunner,
};
use interaction::input_events::router::{
    DebounceEffect, FlingControllerOutput, ForwardedGesture, GeneratedFlingEvent, GestureEventAck,
};
use interaction::input_events::web::{
    GestureTouchActionFilterHandle, InputEventResultSource, InputEventResultState, WebMouseWheelEvent,
};
use interaction::input_events::*;
use std::collections::VecDeque;
use std::io;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

pub(crate) enum ImplCommand {
    BindTouchInput(TouchInputRouter, GestureTouchActionFilterHandle),
    TouchArbitrationChanged(TouchArbitrationChange),
    Touch {
        touch: TouchEvent,
        queued_at: Instant,
        samples: usize,
        pending: Option<PendingInput>,
    },
    DebounceExpired,
    StopFling,
    EventTimingRequests {
        requests: Vec<u64>,
    },
    PresentationFeedback(browser::page::PageFramePresentationFeedback),
    Tick(BeginFrame),
    Pump,
    /// Cross the compositor input sequence before requesting the document
    /// main frame used to satisfy an offscreen CopyOutput request.
    CopyOutputFence,
    /// A ProxyMain -> ProxyImpl task (S1b-7): the only main-tree path to the
    /// impl half is the commit it carries.
    Proxy(compositor::MainToImplTask),
    /// The document finished ProxyMain::BeginMainFrame: the frame
    /// provenance, delegated video frames and input scale of that main frame
    /// (they belong to the main frame).
    MainFrameFinished {
        content: ContentFrameProvenance,
        child_frames: Vec<PageChildCompositorFrame>,
        input_scale: f64,
        redraw: bool,
    },
    Wheel {
        wheel: WheelEvent,
        queued_at: Instant,
        samples: usize,
    },
    PageTask {
        task: Task,
        blocking: bool,
        queued_at: Instant,
        samples: usize,
    },
    Reclaim(Vec<PageReturnedResource>),
    /// A task posted to this compositor thread's own task runner (the impl
    /// half's base::SingleThreadTaskRunner). `due` is the run time of a
    /// delayed post; the runner keeps it until then on this thread.
    RunTask {
        due: Option<Instant>,
        task: ExecutorTask,
    },
    Stop,
}

impl ImplCommand {
    pub(super) fn page_task(task: Task, blocking: bool) -> Self {
        Self::PageTask { task, blocking, queued_at: Instant::now(), samples: 1 }
    }
}

impl CompositorCommand for ImplCommand {
    const STOP: Self = Self::Stop;

    fn kind(&self) -> TaskKind {
        match self {
            Self::Stop => TaskKind::Stop,
            Self::PageTask { blocking: true, .. } => TaskKind::InputBlocking,
            Self::Wheel { .. } => TaskKind::Input,
            Self::Tick(_) => TaskKind::Frame,
            Self::PageTask { task: Task::DocumentDetached { .. }, .. } | Self::Proxy(_) => {
                TaskKind::Barrier
            }
            Self::Pump => TaskKind::Pump,
            Self::RunTask { due: Some(at), .. } => TaskKind::Delayed(*at),
            _ => TaskKind::Normal,
        }
    }

    fn pump() -> Self {
        Self::Pump
    }

    fn task(due: Option<Instant>, task: ExecutorTask) -> Self {
        Self::RunTask { due, task }
    }

    fn coalesce(&mut self, newer: &Self) -> bool {
        let (
            Self::Wheel { wheel, queued_at, samples },
            Self::Wheel { wheel: next, queued_at: at, samples: count },
        ) = (self, newer)
        else {
            return false;
        };
        if !wheel.CoalesceForCompositor(next) {
            return false;
        }
        *queued_at = (*queued_at).min(*at);
        *samples = samples.saturating_add(*count);
        true
    }
}
/// The widget's fixed connection to the window, document and frame source.
/// Input, visual acknowledgements and swaps all use these same endpoints.
pub(super) struct Client {
    pub main: TaskRunner<Command>,
    pub sink: Arc<PageFrameSink>,
    pub visual_properties_ack: Arc<dyn Fn() + Send + Sync>,
    pub viewport: Viewport,
    pub scroll: platform::ScrollPreferences,
    /// The browser's DispatchEventCallback for the input this compositor
    /// thread acknowledges. WidgetInputHandlerManager runs it here when
    /// InputHandlerProxy handles or drops the event
    /// (widget_input_handler_manager.cc:1147-1155) and when a main-thread
    /// result's CallCallback runs here (cc:1209-1218); the ack never waits
    /// behind document tasks.
    pub events: EventSink,
}

struct Widget {
    client: Client,
    selection_changed: Arc<dyn Fn(crate::controller::touch_selection::Handles) + Send + Sync>,
    router: WidgetInputRouter,
    compositor: PageCompositor,
    /// The injected impl task runner's TimeTicks domain.
    clock: browser::page::PageCompositorClockMapping,
    /// The layout zoom of the active tree's artifact (InputRouter's widget
    /// scale), received with each main frame.
    input_scale: f64,
    /// Only requests not yet bound to a cc submission live here. The
    /// document's WidgetPresentationTiming owns token matching and retries.
    pending_event_timing_requests: Vec<u64>,
    reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    /// VideoFrameSubmitter runs on the document sequence. Keep each latest
    /// delegated Surface frame until a root CompositorFrame can carry its
    /// graph reference into the window-owned Viz service.
    pending_child_frames: VecDeque<PageChildCompositorFrame>,
    /// The provenance of the latest main frame (ProxyMain::BeginMainFrame on
    /// the document thread), attached to the frames this producer submits.
    content: Option<ContentFrameProvenance>,
    copy_output_redraw_pending: bool,
    surface_changed: window_compositor::SurfaceChanged,
    presentation_feedback: Arc<dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync>,
}

impl Widget {
    fn new(
        client: Client,
        compositor: PageCompositor,
        clock: browser::page::PageCompositorClockMapping,
        sender: TaskRunner<ImplCommand>,
    ) -> Self {
        let document = client.sink.document();
        let reclaim = sender.clone();
        Self {
            router: WidgetInputRouter::new(1),
            compositor,
            clock,
            input_scale: 1.0,
            pending_event_timing_requests: Vec::new(),
            pending_child_frames: VecDeque::new(),
            content: None,
            copy_output_redraw_pending: false,
            reclaim: Arc::new(move |resources| {
                let _ = reclaim.send(ImplCommand::Reclaim(resources));
            }),
            presentation_feedback: Arc::new(move |feedback| {
                let _ = sender.send(ImplCommand::PresentationFeedback(feedback));
            }),
            selection_changed: {
                let events = client.events.clone();
                Arc::new(move |handles| events(document, Event::Selection(handles)))
            },
            surface_changed: {
                let events = client.events.clone();
                Arc::new(move |id| events(document, Event::SurfaceChanged(id)))
            },
            client,
        }
    }

    fn input_time(&self, instant: Instant) -> interaction::events::TimeTicks {
        self.clock.InputTime(instant)
    }

    /// LayerTreeFrameSink::DidNotProduceFrame reaching Viz
    /// (CompositorFrameSinkSupport::DidNotProduceFrame ->
    /// SurfaceManager::SurfaceModified with a no-damage BeginFrameAck): the
    /// surface stops being pending for that BeginFrame
    /// (display_damage_tracker.cc:118-138).
    fn did_not_produce_frame(&self, source_id: u64, sequence_number: u64) {
        self.client.sink.signal(FrameSignal::DidNotProduce(BeginFrameId { source_id, sequence_number }));
    }

    fn wheel(&mut self, wheel: &WheelEvent) -> io::Result<CompositorWheelResult> {
        let timestamp = self.clock.TimeTicks(wheel.timestamp.unwrap_or_else(Instant::now));
        let (input, _) = browser::page::WheelCompositorInput(
            wheel,
            timestamp,
            browser::page::InputWidgetScale(self.input_scale),
            self.client.scroll,
        );
        self.compositor.input(input)
    }

    fn forward_wheel(
        &mut self,
        mut wheel: WheelEvent,
        event: Option<WebMouseWheelEvent>,
        result: CompositorWheelResult,
        queued_at: Instant,
        samples: usize,
    ) {
        wheel.compositor_owned = result.compositor_owned;
        wheel.compositor_nonblocking = result.dom_ack.is_none();
        if let Some(request) = result.dom_ack {
            wheel.compositor_ack.push(request);
        }
        self.gesture_acks(&result.gesture_acks);
        let _ = self.client.main.send(Command::ExternalWheel {
            document_generation: self.router.generation(),
            event,
            wheel,
            queued_at,
            samples,
            effects: result.effects,
        });
    }

    fn event_timing_did_not_swap(&mut self) {
        if !self.pending_event_timing_requests.is_empty() {
            let _ = self.client.main.send(Command::EventTimingDidNotSwap {
                requests: std::mem::take(&mut self.pending_event_timing_requests),
                swap_time: Instant::now(),
            });
        }
    }

    fn deliver_input_effects(&mut self, effects: Vec<FindScrollTargetRequest>) {
        if !effects.is_empty() {
            let _ = self.client.main.send(Command::CompositorEffects { effects });
        }
    }

    /// Assembly only: the input package owns the curve and event generation;
    /// this Page producer routes typed values through its existing ingress.
    fn deliver_fling_output(&mut self, output: FlingControllerOutput) -> io::Result<()> {
        if browser_tracing::enabled() {
            use interaction::input_events::web::Type;
            let id = output.sequence.unique_touch_event_id as f64;
            if let Some(event) = &output.acknowledged {
                if event.GetType() == Type::kGestureFlingStart {
                    let velocity = self.router.fling_velocity();
                    browser_tracing::instant(
                        "input",
                        "FlingStart",
                        &[
                            ("touch_id", id),
                            #[cfg(feature = "detailed_input_tracing")]
                            ("release_x", event.data.fling_start.velocity_x as f64),
                            #[cfg(feature = "detailed_input_tracing")]
                            (
                                "first_step_s",
                                event.data.fling_start.first_step.unwrap_or_default().as_secs_f64(),
                            ),
                            ("release_y", event.data.fling_start.velocity_y as f64),
                            ("velocity_y", velocity.y() as f64),
                        ],
                    );
                }
            }
            if output.stopped_flinging {
                browser_tracing::instant(
                    "input",
                    "FlingEnd",
                    &[("touch_id", id), ("cancelled", output.acknowledged.is_some() as u8 as f64)],
                );
            }
        }
        for generated in output.generated {
            match generated {
                GeneratedFlingEvent::Gesture(gesture) => {
                    if let Some(dispatch) = self.router.input(QueueGesture::Generated(
                        gesture, self.clock.InputTime(Instant::now()),
                    )) {
                        self.forward_gesture(dispatch)?;
                    }
                }
                GeneratedFlingEvent::Wheel(event) => {
                    let (wheel, input) = browser::page::CanonicalFlingWheelInput(self.client.scroll, &event);
                    let result = self.compositor.input(input)?;
                    self.forward_wheel(wheel, Some(event), result, Instant::now(), 1);
                }
            }
        }
        if let Some(gesture) = output.acknowledged {
            // The fling controller's ack of its own generated gesture, run
            // on this thread like every compositor-handled ack.
            (self.client.events)(
                self.client.sink.document(),
                Event::FlingDisposition { gesture, result: InputEventResultState::kConsumed },
            );
        }
        Ok(())
    }

    /// InputHandlerProxy's gesture dispositions:
    /// DidHandleInputEventSentToCompositor runs the browser's callback on
    /// this thread (widget_input_handler_manager.cc:1147-1155).
    fn gesture_acks(&mut self, acks: &[(u64, bool)]) {
        for &(dispatch_id, handled) in acks {
            self.ack_gesture(
                dispatch_id,
                InputEventResultSource::kCompositorThread,
                if handled { InputEventResultState::kConsumed } else { InputEventResultState::kNotConsumed },
            );
        }
    }
    fn ack_gesture(
        &mut self,
        dispatch_id: u64,
        source: InputEventResultSource,
        result: InputEventResultState,
    ) {
        for ack in self.router.input(GestureDisposition::Ack(dispatch_id, source, result)) {
            self.dispatch_gesture_ack(ack);
        }
    }
    /// Runs the browser's DispatchEventCallback on this thread.
    fn dispatch_gesture_ack(&mut self, ack: GestureEventAck) {
        (self.client.events)(
            self.client.sink.document(),
            Event::GestureDisposition { gesture: ack.event, source: ack.source, result: ack.result },
        );
    }
    fn ack_touch(&mut self, ack: TouchDisposition) -> io::Result<()> {
        let scale = browser::page::InputWidgetScale(self.input_scale);
        let gestures = self.router.input(AckTouch(ack, scale, |unique_touch_event_id, consumed| {
            (self.client.events)(
                self.client.sink.document(),
                Event::TouchDisposition { unique_touch_event_id, consumed },
            );
        }));
        for gesture in gestures {
            #[cfg(feature = "detailed_input_tracing")]
            if gesture.GetType() == interaction::input_events::web::Type::kGestureScrollUpdate {
                browser_tracing::instant(
                    "input",
                    "Touch.PanDelta",
                    &[
                        ("id", gesture.unique_touch_event_id as f64),
                        ("dy", gesture.data.scroll_update.delta_y as f64),
                    ],
                );
            }
            self.handle_gesture(gesture)?;
        }
        Ok(())
    }
    fn handle_gesture(&mut self, gesture: WebGestureEvent) -> io::Result<()> {
        let (output, pending) = self.router.input(BeginGesture(
            gesture, self.client.viewport.valid(), |instant| self.clock.InputTime(instant),
        ));
        self.deliver_fling_output(output)?;
        if let Some((event, now)) = pending {
            if let Some(dispatch) = self.router.input(QueueGesture::Pending(event, now)) {
                self.forward_gesture(dispatch)?;
            }
        }
        Ok(())
    }
    fn forward_gesture(&mut self, mut dispatch: ForwardedGesture<()>) -> io::Result<()> {
        browser::page::ScaleGestureForRenderer(&mut dispatch.event);
        match self.router.input(RouteGesture(&dispatch.event)) {
            GestureRoute::MainThread => {
                let _ = self.client.main.send(Command::ExternalGesture {
                    document_generation: self.router.generation(),
                    dispatch_id: dispatch.dispatch_id,
                    gesture: dispatch.event,
                });
            }
            GestureRoute::Drop => self.ack_gesture(
                dispatch.dispatch_id,
                InputEventResultSource::kCompositorThread,
                InputEventResultState::kNoConsumerExists,
            ),
            GestureRoute::Compositor => {
                let input = browser::page::GestureCompositorInputWithDispatchId(
                    &dispatch.event,
                    dispatch.dispatch_id,
                )?;
                let result = self.compositor.input(input)?;
                self.router.input(WidgetUpdate::PanAck(&dispatch, &result.gesture_acks));
                self.finish_gesture_input(result)?;
            }
        }
        Ok(())
    }
    fn continue_input(&mut self, input: compositor::input::CompositorInput) -> io::Result<()> {
        let result = self.compositor.input(input)?;
        assert!(result.dom_ack.is_none(), "source continuation cannot redispatch its DOM wheel");
        self.finish_gesture_input(result)?;
        self.flush_frames()
    }

    fn finish_gesture_input(&mut self, result: CompositorWheelResult) -> io::Result<()> {
        self.gesture_acks(&result.gesture_acks);
        self.deliver_input_effects(result.effects);
        if let Some(output) = self.router.input(GestureFeedback {
            interrupted: result.touch_return_interrupted,
            target_changed: result.touch_target_changed,
            transfer: result.touch_fling_transfer,
            now: || self.clock.InputTime(Instant::now()),
        }) {
            self.deliver_fling_output(output)?;
        }
        Ok(())
    }

    fn expire_gesture_debounce(&mut self, now: interaction::events::TimeTicks) -> io::Result<()> {
        let effects = self.router.input(ExpireDebounce(now, self.client.viewport.valid()));
        for effect in effects {
            match effect {
                DebounceEffect::Fling(output) => self.deliver_fling_output(output)?,
                DebounceEffect::Forward(dispatch) => self.forward_gesture(dispatch)?,
                DebounceEffect::NotDispatched(_) => {}
            }
        }
        Ok(())
    }

    /// The document thread finished ProxyMain::BeginMainFrame. Its
    /// provenance, delegated video frames and input scale belong to the main
    /// frame: they ride with the commit.
    fn main_frame_finished(
        &mut self,
        content: ContentFrameProvenance,
        child_frames: Vec<PageChildCompositorFrame>,
        input_scale: f64,
        redraw: bool,
    ) -> io::Result<()> {
        self.queue_child_frames(child_frames);
        // The external impl side learns the active artifact's layout zoom
        // with each main frame.
        if input_scale.is_finite() && input_scale > 0.0 {
            self.input_scale = input_scale;
        }
        self.compositor.main_frame_finished();
        self.content = Some(content);
        // Chromium attaches CopyOutputRequest to a compositor render pass and
        // schedules a draw even when the main-thread PaintArtifact is
        // retained; a browser-owned embedder revision likewise needs a new
        // frame carrying it (the old revision_redraw path).
        if redraw || std::mem::take(&mut self.copy_output_redraw_pending) {
            self.compositor.request_redraw()?;
        }
        Ok(())
    }

    fn queue_child_frames(&mut self, frames: Vec<PageChildCompositorFrame>) {
        for frame in frames {
            if let Some(pending) =
                self.pending_child_frames.iter_mut().find(|pending| pending.surface_id == frame.surface_id)
            {
                // A delegated Surface has one pending frame. Dropping the
                // superseded move-only frame releases its immutable SharedImage
                // lease before it ever crosses the FrameSink boundary.
                *pending = frame;
            } else {
                self.pending_child_frames.push_back(frame);
            }
        }
    }
    fn flush_frames(&mut self) -> io::Result<()> {
        // Commit completion (cc's FinishCommit) reaches the document as
        // ProxyMain::DidCompleteCommit, posted before this turn's frames.
        let Some(content) = self.content else {
            return Ok(());
        };
        let frames = self.compositor.take_frames();
        if frames.is_empty() {
            // Child SurfaceDrawQuads are published atomically with the next
            // parent CompositorFrame. Do not drain their move-only resources
            // while no parent can carry the reference into external Viz.
            return Ok(());
        }
        let mut child_frames = self.pending_child_frames.drain(..).collect::<Vec<_>>();
        for (index, frame) in frames.into_iter().enumerate() {
            // A frame owns the pixel-space size that cc submitted to its
            // FrameSink.  Do not relabel an older queued frame with a newer
            // Page viewport during resize: Viz surface generations are keyed
            // by these surface parameters in Chromium.
            //
            // Source: components/viz/common/quads/compositor_frame.h;
            //         cc/trees/unbounded_frame_sink_handler.cc:56-77.
            let viewport = frame
                .frame
                .render_pass_list
                .last()
                .filter(|pass| pass.output_rect.width() > 0 && pass.output_rect.height() > 0)
                .map(|pass| Viewport {
                    toolbar_height: 0,
                    toolbar_at_bottom: false,
                    width: pass.output_rect.width() as u32,
                    height: pass.output_rect.height() as u32,
                    scale: if frame.frame.metadata.device_scale_factor.is_finite()
                        && frame.frame.metadata.device_scale_factor > 0.0
                    {
                        f64::from(frame.frame.metadata.device_scale_factor)
                    } else {
                        self.client.viewport.scale
                    },
                })
                .unwrap_or(self.client.viewport);
            let is_handling_interaction = frame.frame.metadata.is_handling_interaction;
            // ReportTimeSwapPromise::DidSwap runs on the compositor sequence
            // for this exact frame token. Post it before handing the frame to
            // Display: a native presenter may return feedback synchronously.
            // This is a swap timestamp, never a presentation timestamp.
            if !self.pending_event_timing_requests.is_empty() {
                let _ = self.client.main.send(Command::EventTimingDidSwap {
                    requests: std::mem::take(&mut self.pending_event_timing_requests),
                    frame_token: frame.frame.metadata.frame_token,
                    swap_time: Instant::now(),
                });
            }
            self.client.sink.submit(PageFrame {
                provenance: FrameProvenance { document: self.client.sink.document(), content: Some(content) },
                viewport,
                is_handling_interaction,
                // A flush normally contains one root. If cc queued
                // more than one, submitting every child before the
                // first parent preserves Viz's child-before-parent
                // activation invariant for the complete batch.
                child_frames: if index == 0 { std::mem::take(&mut child_frames) } else { Vec::new() },
                frame,
                reclaim: self.reclaim.clone(),
                // Delegated video resources are immutable SharedImage
                // leases created outside cc's ResourceProvider. Viz owns
                // the sole strong frame reference; replacement/destruction
                // drops that lease directly, so returned ids must not be
                // routed into the parent cc provider where their numeric
                // namespace could collide with a tile resource.
                child_reclaim: Arc::new(|_| {}),
                selection_changed: self.selection_changed.clone(),
                surface_changed: self.surface_changed.clone(),
                visual_properties_ack: self.client.visual_properties_ack.clone(),
                presentation_feedback: self.presentation_feedback.clone(),
            })?;
        }
        if let Some(content) = &mut self.content {
            content.resize = None;
        }
        Ok(())
    }
}

impl Drop for Widget {
    fn drop(&mut self) {
        // Break unswapped promises on executor failure or teardown as well as
        // explicit Stop. Already-swapped requests remain owned solely by the
        // widget timing owner and die with that widget's weak registrations.
        self.event_timing_did_not_swap();
    }
}

// The Page impl executor owns cc's impl half (ProxyImpl, Scheduler, input).
// The main half runs on the document thread; the only main-tree path between
// them is cc's commit over the Proxy tasks. Its
// move-only frame output crosses the Page FrameSink queue to the
// window-owned Viz sequence.
pub(super) fn run(
    client: Client,
    engines: browser::PageAssembly,
    raster_allocator: browser::MemoryAllocator,
    discardable_memory: Option<browser::DiscardableMemoryAllocator>,
    font_render: platform::font::FontRenderSettings,
    raster_executor: Arc<dyn Executor>,
    mut queue: CompositorQueue<ImplCommand>,
    self_sender: TaskRunner<ImplCommand>,
) -> impl FnMut() -> io::Result<Next> {
    browser_tracing::timeline::instant(
        "__metadata",
        "thread_name",
        &|| browser_tracing::timeline::json!({"name":"Compositor"}),
    );
    let compositor_executor = queue.executor();
    // ProxyImpl -> ProxyMain: the posted tasks reach the document queue; a
    // BeginMainFrame becomes its rendering opportunity with the physical
    // frame that produced it.
    let last_tick: Arc<Mutex<Option<BeginFrame>>> = Arc::new(Mutex::new(None));
    let to_main = {
        let main = client.main.clone();
        let last_tick = last_tick.clone();
        browser::page::ImplToMainQueue::Posting(Arc::new(move |task| {
            let command = match task {
                compositor::ImplToMainTask::BeginMainFrame(state) => {
                    let frame = last_tick
                        .lock()
                        .unwrap()
                        .expect("ScheduledActionSendBeginMainFrame follows a physical BeginFrame");
                    Command::BeginMainFrame { frame, state }
                }
                task => Command::ProxyMain(task),
            };
            main.send(command).map_err(|mpsc::SendError(command)| match command {
                Command::BeginMainFrame { state, .. } => compositor::ImplToMainTask::BeginMainFrame(state),
                Command::ProxyMain(task) => task,
                _ => unreachable!("posted Proxy task"),
            })
        }))
    };
    let sink = client.sink.clone();
    let signal = move |signal| sink.signal(signal);
    let (compositor, clock) = engines.presenter(
        compositor_executor, raster_executor, font_render, raster_allocator, discardable_memory, signal,
    );
    let _ = client.main.send(Command::BindCompositorPresentationClock(clock));
    let mut presentation = Widget::new(client, compositor, clock, self_sender);
    let mut host_pan = HostPanFrame::default();
    let mut sampled_input = false;
    // One nonblocking turn. Only the renderer waits for mail or a timer.
    move || {
        let (resumed, pan_deadline) = match host_pan.poll(Instant::now()) {
            FrameWait::Idle => (None, None),
            FrameWait::Until(deadline) => (None, Some(deadline)),
            FrameWait::Ready(frame) => (Some(ImplCommand::Tick(frame)), None),
        };
        let ready_at = queue.receive(resumed);
        if queue.is_idle() {
            let debounce = presentation.router.deadline(ready_at, presentation.input_time(ready_at));
            if !debounce.is_some_and(|at| at <= ready_at) {
                let deadline = [pan_deadline, queue.deadline(), debounce].into_iter().flatten().min();
                return Ok(Next::Wait(deadline));
            }
        }
        let now = presentation.input_time(Instant::now());
        presentation.expire_gesture_debounce(now)?;
        if queue.has_frame() {
            if let Some(stale) = host_pan.supersede() {
                presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
            }
        }
        let selected = queue.select(|stale| {
            if let ImplCommand::Tick(frame) = stale {
                presentation.did_not_produce_frame(frame.source_id, frame.sequence_number);
            }
        });
        let command = selected.unwrap_or(ImplCommand::DebounceExpired);
        // Hold the ticket through publication of the new subscription. Early
        // returns, detached documents and a closed mailbox also retire it.
        let _pending_input;
        match command {
            ImplCommand::BindTouchInput(router, filter) => {
                presentation.router.input(WidgetUpdate::Bind(router, filter));
            }
            ImplCommand::PageTask { task, queued_at, samples, .. } => match task {
                Task::WheelEventAck { document_generation, result } => {
                    presentation.router.input(WidgetUpdate::WheelAck(document_generation, result));
                }
                Task::GestureEventAck { dispatch_id, result } => {
                    // CallCallback on the compositor thread
                    // (widget_input_handler_manager.cc:1209-1218).
                    presentation.ack_gesture(dispatch_id, InputEventResultSource::kMainThread, result);
                }
                Task::TouchEventAck(ack) => {
                    browser_tracing::instant("input", "Touch.Ack", &[("id", ack.unique_touch_event_id as f64)]);
                    _pending_input = host_pan.ack(ack.document_generation, ack.unique_touch_event_id);
                    presentation.ack_touch(ack)?;
                    presentation.flush_frames()?;
                }
                Task::DocumentDetached { generation } => {
                    if let Some(stale) = host_pan.reset() {
                        presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
                    }
                    sampled_input = false;
                    for ack in presentation.router.input(GestureDisposition::Detach(generation)) {
                        presentation.dispatch_gesture_ack(ack);
                    }
                }
                Task::Gesture(mut gesture) => {
                    // As for generated touch gestures, scale the anchor only after
                    // hit testing and translating from window to widget DIPs.
                    if gesture.IsTouchpadZoomEvent() {
                        gesture.SetFrameScale(browser::page::InputWidgetScale(presentation.input_scale).recip());
                    }
                    if browser_tracing::enabled() {
                        browser_tracing::interval(
                            "input",
                            "InputOwnerQueue",
                            queued_at,
                            Instant::now(),
                            &[("samples", samples as f64)],
                        );
                    }
                    presentation.handle_gesture(gesture)?;
                    presentation.flush_frames()?;
                }
                Task::ImplInput(input) => presentation.continue_input(browser::page::ImplInput(input))?,
                Task::GestureScroll(gesture) => {
                    presentation.continue_input(browser::page::GestureCompositorInput(&gesture)?)?;
                }
            },
            ImplCommand::TouchArbitrationChanged(change) => {
                presentation.router.input(WidgetUpdate::Arbitration(change));
            }
            ImplCommand::Touch { mut touch, queued_at, samples, pending } => {
                let scale = browser::page::InputWidgetScale(presentation.input_scale);
                let Some(TouchAdmission { packet, ack, contact, cancel_fling }) =
                    presentation.router.input(AdmitTouch {
                        touch: &mut touch,
                        queued_at,
                        scale,
                        no_handler_at: |x, y| {
                            presentation.client.viewport.valid()
                                && presentation.compositor.no_touch_handler_at(x, y)
                        },
                    })
                else {
                    return Ok(Next::Again);
                };
                if let Some(cancel) = cancel_fling {
                    presentation.handle_gesture(cancel)?;
                }
                if let Some((down, stamp)) = contact.filter(|_| presentation.compositor.active()) {
                    let widget_scale = Some(scale);
                    let time = presentation.clock.TimeTicks(stamp);
                    let result =
                        presentation.compositor.input(compositor::input::CompositorInput::TouchContact {
                            down,
                            time,
                            widget_scale,
                        })?;
                    if let Some(end) = result.touch_pan_end {
                        presentation.router.input(WidgetUpdate::PanEnd(&ack, end.travel, end.stretched));
                    }
                    presentation.finish_gesture_input(result)?;
                }
                sampled_input |= pending.is_some();
                let asynchronous = touch.compositor_nonblocking;
                _pending_input =
                    host_pan.admit(&touch, ack.document_generation, ack.unique_touch_event_id, pending);
                if browser_tracing::enabled() {
                    browser_tracing::instant(
                        "input",
                        if asynchronous { "Touch.Async" } else { "Touch.Blocking" },
                        &[
                            ("id", ack.unique_touch_event_id as f64),
                            ("sample_time", touch.sample_time.unwrap_or_default()),
                        ],
                    );
                    browser_tracing::interval(
                        "input",
                        "TouchAdmission",
                        touch.timestamp.unwrap_or(queued_at),
                        Instant::now(),
                        &[
                            ("samples", (touch.coalesced.len() + 1) as f64),
                            ("nonblocking", asynchronous as u8 as f64),
                        ],
                    );
                }
                // InputRouterImpl::SendTouchEvent: keep the renderer's packet
                // in order even when this ACK does not wait for the document.
                let _ = presentation.client.main.send(Command::ExternalTouch {
                    touch,
                    packet,
                    ack,
                    queued_at,
                    samples,
                });
                if asynchronous {
                    presentation.ack_touch(ack)?;
                    presentation.flush_frames()?;
                }
            }
            ImplCommand::DebounceExpired => {
                let now = presentation.input_time(Instant::now());
                presentation.expire_gesture_debounce(now)?;
                presentation.flush_frames()?;
            }
            ImplCommand::StopFling => {
                let now = presentation.input_time(Instant::now());
                let output = presentation.router.input(FlingInput::Stop(now));
                presentation.deliver_fling_output(output)?;
                presentation.flush_frames()?;
            }
            ImplCommand::Stop => {
                if let Some(stale) = host_pan.reset() {
                    presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
                }
                presentation.event_timing_did_not_swap();
                presentation.compositor.stop();
                presentation.client.sink.subscribe(false);
                return Ok(Next::Stop);
            }
            ImplCommand::EventTimingRequests { requests } => {
                // Frames already produced before this request belong to the
                // preceding swap promises. Drain them before admitting it.
                presentation.flush_frames()?;
                presentation.pending_event_timing_requests.extend(requests);
            }
            ImplCommand::Proxy(task) => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.ProxyTask");
                match task {
                    // ProxyMain::InitializeOnImplThread (proxy_main.cc:80-89).
                    compositor::MainToImplTask::Initialize { completion, init } => {
                        presentation.compositor.initialize(init, to_main.clone())?;
                        completion.Signal();
                    }
                    // ProxyMain::Stop -> DestroyProxyImplOnImplThread
                    // (proxy_main.cc:916-946).
                    compositor::MainToImplTask::Stop { completion } => {
                        presentation.event_timing_did_not_swap();
                        presentation.compositor.stop();
                        completion.Signal();
                    }
                    task => {
                        let result = presentation.compositor.run_main_thread_task(task)?;
                        presentation.gesture_acks(&result.gesture_acks);
                        presentation.deliver_input_effects(result.effects);
                        presentation.flush_frames()?;
                    }
                }
            }
            ImplCommand::MainFrameFinished { content, child_frames, input_scale, redraw } => {
                presentation.main_frame_finished(content, child_frames, input_scale, redraw)?;
                presentation.flush_frames()?;
            }
            ImplCommand::Pump => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.Pump");
                queue.poll(|| -> io::Result<()> {
                    let result = presentation.compositor.poll()?;
                    presentation.gesture_acks(&result.gesture_acks);
                    presentation.deliver_input_effects(result.effects);
                    presentation.flush_frames()?;
                    Ok(())
                })?;
            }
            ImplCommand::CopyOutputFence => {
                // InputHandlerProxy and ProxyMain live on different sequences.
                // Forwarding the fence from here preserves every earlier impl
                // input/callback before the document asks cc for the capture
                // transaction.
                presentation.copy_output_redraw_pending = true;
                let _ = presentation.client.main.send(Command::CopyOutputFence);
            }
            ImplCommand::PresentationFeedback(feedback) => {
                // Keep the platform timestamp, interval, failure and flags
                // intact. WidgetPresentationTiming, on the document owner,
                // resolves only valid successful presentation feedback.
                let _ = presentation.client.main.send(Command::EventTimingDidPresent(feedback));
                let result = presentation.compositor.receive_presentation_feedback(feedback)?;
                presentation.gesture_acks(&result.gesture_acks);
                presentation.deliver_input_effects(result.effects);
                presentation.flush_frames()?;
            }
            ImplCommand::RunTask { task, .. } => task(),
            ImplCommand::Reclaim(resources) => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.Reclaim");
                presentation.compositor.reclaim_resources(resources)?;
                presentation.flush_frames()?;
            }
            ImplCommand::Tick(frame) => {
                if host_pan.defer(frame, Instant::now()) {
                    browser_tracing::instant("input", "Touch.Defer", &[("id", frame.sequence_number as f64)]);
                    return Ok(Next::Again);
                }
                let has_input = std::mem::take(&mut sampled_input);
                let _frame_scope = browser_tracing::enabled().then(|| {
                    browser_tracing::scope(browser_tracing::Context {
                        source_id: frame.source_id,
                        frame_id: frame.sequence_number,
                        ..Default::default()
                    })
                });
                let _impl_trace = browser_tracing::span("compositor", "Impl.Tick");
                *last_tick.lock().unwrap() = Some(frame);
                let now = presentation.input_time(frame.frame_time);
                let output =
                    presentation.router.input(FlingInput::Frame(now, &frame.args, frame.animation_tick));
                presentation.deliver_fling_output(output)?;
                if presentation.compositor.needs_begin_frames() {
                    let result = presentation.compositor.begin_frame(frame.args, has_input)?;
                    presentation.gesture_acks(&result.gesture_acks);
                    presentation.deliver_input_effects(result.effects);
                } else {
                    // cc does not observe BeginFrames, so it will neither
                    // submit nor ack this one. In Chromium the expectation
                    // and the delivery are one decision on the Viz thread
                    // (CompositorFrameSinkSupport::OnBeginFrame); here the
                    // route read the previous turn's SetNeedsBeginFrame, so
                    // close an expectation it may have posted with a
                    // no-damage ack instead of leaving the display waiting
                    // until its regular deadline.
                    presentation.did_not_produce_frame(frame.source_id, frame.sequence_number);
                }
                presentation.flush_frames()?;
            }
            ImplCommand::Wheel { wheel, queued_at, samples } => {
                let _input_scope = browser_tracing::enabled().then(|| {
                    browser_tracing::scope(browser_tracing::Context {
                        input_id: browser_tracing::instant_id(queued_at),
                        ..Default::default()
                    })
                });
                let owner_started = Instant::now();
                browser_tracing::interval(
                    "input",
                    "InputOwnerQueue",
                    queued_at,
                    owner_started,
                    &[("samples", samples as f64)],
                );
                let mut input_trace = browser_tracing::span("input", "CompositorWheel");
                input_trace.set("samples", samples as f64);
                input_trace.set("delta_x", wheel.delta.x);
                input_trace.set("delta_y", wheel.delta.y);
                input_trace.set(
                    "phase",
                    match wheel.phase {
                        WheelPhase::kNone => 0.0,
                        WheelPhase::kBegan => 1.0,
                        WheelPhase::kChanged => 2.0,
                        WheelPhase::kEnded => 3.0,
                        WheelPhase::kCancelled => 4.0,
                    },
                );
                let result = presentation.wheel(&wheel)?;
                input_trace.set("compositor_owned", result.compositor_owned as u8 as f64);
                input_trace.set("submitted", result.submitted as u8 as f64);
                presentation.forward_wheel(wheel, None, result, queued_at, samples);
                // InputHandlerProxy can forward frames already produced by cc.
                // The pending main-tree commit still belongs to Tick or Pump.
                presentation.flush_frames()?;
            }
        }
        // Main-thread hit-test requests of outputs not returned to an input
        // call (the ProxyImpl -> ProxyMain notifications are posted tasks).
        let leftover = presentation.compositor.take_input_result();
        presentation.deliver_input_effects(leftover.effects);
        if presentation.compositor.needs_poll() {
            queue.request_poll();
        }
        let wants_begin_frame =
            presentation.compositor.needs_begin_frames() || presentation.router.needs_begin_frames();
        // LayerTreeFrameSink::SetNeedsBeginFrame reaching
        // CompositorFrameSinkSupport (client_needs_begin_frame_), which
        // decides whether Viz expects this surface to answer a BeginFrame.
        presentation.client.sink.subscribe(wants_begin_frame && presentation.compositor.active());
        if wants_begin_frame {
            presentation.client.sink.request_impl_frame();
        }
        Ok(Next::Again)
    }
}
