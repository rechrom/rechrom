//! The window's compositor-side widget. Route input, report acknowledgements
//! and attach window metadata to submissions delivered to Viz.
use super::{document::Command, page::Event};
use crate::controller::begin_frame_source::BeginFrame;
use crate::controller::engine::Viewport;
use crate::controller::page_presentation::{ContentFrameProvenance, Document, FrameProvenance, PageFrame};
use crate::controller::window_runtime;
use browser::page::{
    CompositorWheelResult, FindScrollTargetRequest, PageChildCompositorFrame, PageReturnedResource,
};
use browser::{FrameSignal, PageCompositor};
use browser_renderer::{
    CompositorCommand, CompositorQueue, Executor, ExecutorTask, Next, TaskKind, TaskRunner,
};
use foundation::begin_frame::BeginFrameSource;
use interaction::input_events::router::{
    DebounceEffect, FlingControllerOutput, ForwardedGesture, GeneratedFlingEvent, GestureEventAck,
};
use interaction::input_events::web::{
    GestureTouchActionFilterHandle, InputEventResultSource, InputEventResultState,
};
use interaction::input_events::*;
use std::collections::VecDeque;
use std::io;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) enum ImplCommand {
    BindTouchInput(TouchInputRouter, GestureTouchActionFilterHandle),
    TouchArbitrationChanged(TouchArbitrationChange),
    Touch {
        touch: TouchEvent,
        queued_at: Instant,
        samples: usize,
        pending: Option<PendingInput>,
    },
    WheelAck {
        document_generation: u64,
        result: InputEventResultState,
    },
    GestureAck {
        dispatch_id: u64,
        result: InputEventResultState,
    },
    /// The document's touch acknowledgement, posted from the event's
    /// callback; this runner runs the host's DispatchEventCallback.
    TouchAck(TouchDisposition),
    DebounceExpired,
    DocumentDetached {
        generation: u64,
    },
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
    Gesture {
        gesture: interaction::input_events::WebGestureEvent,
        queued_at: Instant,
        samples: usize,
    },
    /// A document-thread request for the impl input handler
    /// (`CompositorThreadTask::ImplInput` / `GestureScroll`), converted to
    /// its InputHandlerProxy call when this runner runs it.
    InputHandler(browser::page::CompositorThreadTask),
    /// A task posted to the compositor thread's input-blocking runner
    /// (`CompositorInputBlockingTaskRunner`); this runner moves it to its
    /// input-blocking queue on arrival and selects that queue first.
    InputBlocking(browser::page::CompositorThreadTask),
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

impl CompositorCommand for ImplCommand {
    fn kind(&self) -> TaskKind {
        match self {
            Self::Stop => TaskKind::Stop,
            Self::InputBlocking(_) => TaskKind::InputBlocking,
            Self::Wheel { .. } => TaskKind::Input,
            Self::Tick(_) => TaskKind::Frame,
            Self::DocumentDetached { .. } | Self::Proxy(_) => TaskKind::Barrier,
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
pub(super) struct RuntimeFailure {
    pub(super) stage: &'static str,
    pub(super) error: io::Error,
}
impl From<io::Error> for RuntimeFailure {
    fn from(error: io::Error) -> Self {
        Self {
            stage: if crate::controller::page_error::is_raster_error(&error) {
                "raster"
            } else {
                "compositor"
            },
            error,
        }
    }
}

/// The widget's fixed connection to the window, document and frame source.
/// Input, visual acknowledgements and swaps all use these same endpoints.
pub(super) struct Client {
    pub document: Document,
    pub main: TaskRunner<Command>,
    pub frames: mpsc::Sender<window_runtime::Command>,
    pub source: Arc<dyn BeginFrameSource>,
    pub subscription: Arc<FrameSubscription>,
    pub visual_properties_ack: Arc<dyn Fn() + Send + Sync>,
    pub viewport: Viewport,
    pub scroll: platform::ScrollPreferences,
    /// The browser's DispatchEventCallback for the input this compositor
    /// thread acknowledges. WidgetInputHandlerManager runs it here when
    /// InputHandlerProxy handles or drops the event
    /// (widget_input_handler_manager.cc:1147-1155) and when a main-thread
    /// result's CallCallback runs here (cc:1209-1218); the ack never waits
    /// behind document tasks.
    pub events: Arc<dyn Fn(Document, Event) + Send + Sync>,
}

struct Widget {
    client: Client,
    selection_changed: Arc<dyn Fn(crate::controller::touch_selection::Handles) + Send + Sync>,
    input: WidgetInputRouter,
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
    surface_changed: crate::controller::page_presentation::SurfaceChanged,
    presentation_feedback: Arc<dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync>,
}

impl Widget {
    fn new(
        client: Client,
        compositor: PageCompositor,
        clock: browser::page::PageCompositorClockMapping,
        sender: TaskRunner<ImplCommand>,
    ) -> Self {
        let document = client.document;
        let reclaim = sender.clone();
        Self {
            input: WidgetInputRouter::new(1),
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
        let _ = self.client.frames.send(window_runtime::Command::DidNotProduceFrame {
            document: self.client.document,
            frame_id: viz::BeginFrameId { source_id, sequence_number },
        });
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
    fn deliver_fling_output(&mut self, output: FlingControllerOutput) -> Result<(), RuntimeFailure> {
        if browser_tracing::enabled() {
            use interaction::input_events::web::Type;
            let id = output.sequence.unique_touch_event_id as f64;
            if let Some(event) = &output.acknowledged {
                if event.GetType() == Type::kGestureFlingStart {
                    let velocity = self.input.gestures.CurrentFlingVelocity();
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
                GeneratedFlingEvent::Gesture(mut gesture) => {
                    if self.input.filter_generated(&mut gesture) {
                        continue;
                    }
                    let now = self.input_time(Instant::now());
                    if let Some(dispatch) = self.input.gestures.DebounceOrForwardEvent(gesture, (), now) {
                        self.forward_gesture(dispatch)?;
                    }
                }
                GeneratedFlingEvent::Wheel(event) => {
                    let (mut wheel, input) =
                        browser::page::CanonicalFlingWheelInput(self.client.scroll, &event);
                    let result = self.compositor.input(input)?;
                    wheel.compositor_owned = result.compositor_owned;
                    wheel.compositor_nonblocking = result.dom_ack.is_none();
                    if let Some(request) = result.dom_ack {
                        wheel.compositor_ack.push(request);
                    }
                    self.gesture_acks(&result.gesture_acks);
                    let _ = self.client.main.send(Command::ExternalCanonicalWheel {
                        document_generation: self.input.generation(),
                        event,
                        wheel,
                        queued_at: Instant::now(),
                        effects: result.effects,
                    });
                }
            }
        }
        if let Some(gesture) = output.acknowledged {
            // The fling controller's ack of its own generated gesture, run
            // on this thread like every compositor-handled ack.
            (self.client.events)(
                self.client.document,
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
        for ack in self.input.ack_gesture(dispatch_id, source, result) {
            self.dispatch_gesture_ack(ack);
        }
    }
    /// Runs the browser's DispatchEventCallback on this thread.
    fn dispatch_gesture_ack(&mut self, ack: GestureEventAck) {
        (self.client.events)(
            self.client.document,
            Event::GestureDisposition { gesture: ack.event, source: ack.source, result: ack.result },
        );
    }
    fn ack_touch(&mut self, ack: TouchDisposition) -> Result<(), RuntimeFailure> {
        let scale = browser::page::InputWidgetScale(self.input_scale);
        let gestures = self.input.ack_touch(ack, scale, |unique_touch_event_id, consumed| {
            (self.client.events)(
                self.client.document,
                Event::TouchDisposition { unique_touch_event_id, consumed },
            );
        });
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
    fn handle_gesture(&mut self, gesture: WebGestureEvent) -> Result<(), RuntimeFailure> {
        // The release step belongs to touch delivery, even if the page
        // acknowledged the gesture later. Keep its timestamp for edge impact.
        let instant = if gesture.GetType() == interaction::input_events::web::Type::kGestureFlingStart {
            gesture.data.fling_start.lift_time.unwrap_or_else(Instant::now)
        } else {
            Instant::now()
        };
        let now = self.input_time(instant);
        let output = self.input.gestures.PassToFlingController(&gesture, now, !self.client.viewport.valid());
        let consumed = output.consumed;
        self.deliver_fling_output(output)?;
        if !consumed {
            if let Some(dispatch) = self.input.gestures.DebounceOrForwardEvent(gesture, (), now) {
                self.forward_gesture(dispatch)?;
            }
        }
        Ok(())
    }
    fn forward_gesture(&mut self, mut dispatch: ForwardedGesture<()>) -> Result<(), RuntimeFailure> {
        browser::page::ScaleGestureForRenderer(&mut dispatch.event);
        match self.input.route(&dispatch.event) {
            GestureRoute::MainThread => {
                let _ = self.client.main.send(Command::ExternalGesture {
                    document_generation: self.input.generation(),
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
                self.input.observe_pan(&dispatch, &result.gesture_acks);
                self.finish_gesture_input(result)?;
            }
        }
        Ok(())
    }
    fn finish_gesture_input(&mut self, result: CompositorWheelResult) -> Result<(), RuntimeFailure> {
        self.gesture_acks(&result.gesture_acks);
        self.deliver_input_effects(result.effects);
        if let Some(sample) = result.touch_return_interrupted {
            self.input.gestures.TouchReturnInterrupted(sample);
        }
        if result.touch_target_changed {
            self.input.gestures.ResetTouchFlingGain();
        }
        if let Some(dispatch_id) = result.touch_fling_transfer {
            let now = self.input_time(Instant::now());
            if let Some(output) = self.input.gestures.OnTouchFlingTransferred(dispatch_id, now) {
                self.deliver_fling_output(output)?;
            }
        }
        Ok(())
    }

    fn expire_gesture_debounce(&mut self, now: interaction::events::TimeTicks) -> Result<(), RuntimeFailure> {
        let effects = self.input.gestures.ExpireDebounce(now, !self.client.viewport.valid());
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
    ) -> Result<(), RuntimeFailure> {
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
    fn flush_frames(&mut self) -> Result<bool, RuntimeFailure> {
        // Commit completion (cc's FinishCommit) reaches the document as
        // ProxyMain::DidCompleteCommit, posted before this turn's frames.
        let Some(content) = self.content else {
            return Ok(false);
        };
        let frames = self.compositor.take_frames();
        if frames.is_empty() {
            // Child SurfaceDrawQuads are published atomically with the next
            // parent CompositorFrame. Do not drain their move-only resources
            // while no parent can carry the reference into external Viz.
            return Ok(false);
        }
        let mut child_frames = self.pending_child_frames.drain(..).collect::<Vec<_>>();
        let mut submitted = false;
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
            let command = window_runtime::Command::Display(crate::controller::display::Message::Prepare {
                submitted: PageFrame {
                    provenance: FrameProvenance { document: self.client.document, content: Some(content) },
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
                },
            });
            if let Err(mpsc::SendError(window_runtime::Command::Display(
                crate::controller::display::Message::Prepare { submitted },
            ))) = self.client.frames.send(command)
            {
                submitted.ReclaimAll();
                return Err(RuntimeFailure {
                    stage: "compositor",
                    error: io::Error::other("window display stopped"),
                });
            }
            submitted = true;
        }
        if submitted {
            if let Some(content) = &mut self.content {
                content.resize = None;
            }
        }
        Ok(submitted)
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
    engines: crate::CompositorFactories,
    raster_allocator: browser::MemoryAllocator,
    font_render: platform::font::FontRenderSettings,
    raster_executor: Arc<dyn Executor>,
    receiver: mpsc::Receiver<ImplCommand>,
    self_sender: TaskRunner<ImplCommand>,
) -> impl FnMut() -> Result<Next, RuntimeFailure> {
    browser_tracing::timeline::instant(
        "__metadata",
        "thread_name",
        &|| browser_tracing::timeline::json!({"name":"Compositor"}),
    );
    let mut queue = CompositorQueue::new(receiver, self_sender.clone());
    let compositor_executor = queue.executor();
    let raster_executor = queue.raster_executor(raster_executor);
    // The services passed to IImplCompositorEngine::Initialize when
    // ProxyMain's Initialize arrives; external Pages stop at
    // CompositorFrame and submit into the window-owned shared Viz service.
    let (services, clock) = browser::page::CompositorServices(
        compositor_executor,
        raster_executor,
        (engines.raster)(font_render, raster_allocator),
    );
    let _ = client.main.send(Command::BindCompositorPresentationClock(clock));
    // ProxyImpl -> ProxyMain: the posted tasks reach the document queue; a
    // BeginMainFrame becomes its rendering opportunity with the physical
    // frame that produced it.
    let last_tick: Arc<Mutex<Option<BeginFrame>>> = Arc::new(Mutex::new(None));
    let to_main = {
        let main = Mutex::new(client.main.clone());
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
            main.lock().unwrap().send(command).map_err(|mpsc::SendError(command)| match command {
                Command::BeginMainFrame { state, .. } => compositor::ImplToMainTask::BeginMainFrame(state),
                Command::ProxyMain(task) => task,
                _ => unreachable!("posted Proxy task"),
            })
        }))
    };
    let document = client.document;
    let sink = client.frames.clone();
    let compositor = PageCompositor::new((engines.compositor)(), services, clock, move |signal| {
        let message = match signal {
            FrameSignal::DidNotProduce(frame_id) => {
                window_runtime::Command::DidNotProduceFrame { document, frame_id }
            }
            FrameSignal::LateDeadline(frame_id) => {
                window_runtime::Command::LateDeadline { document, frame_id }
            }
        };
        let _ = sink.send(message);
    });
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
            let debounce = presentation.input.gestures.NextDebounceDeadline().map(|deadline| {
                let time = presentation.input_time(ready_at);
                let micros = deadline.ToInternalValue().saturating_sub(time.ToInternalValue());
                ready_at + Duration::from_micros(micros.max(0) as u64)
            });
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
        let command = match selected {
            Some(ImplCommand::InputBlocking(task)) => CompositorThreadCommand(task),
            Some(command) => command,
            None => ImplCommand::DebounceExpired,
        };
        // Hold the ticket through publication of the new subscription. Early
        // returns, detached documents and a closed mailbox also retire it.
        let _pending_input;
        match command {
            ImplCommand::BindTouchInput(router, filter) => {
                presentation.input.bind(router, filter);
            }
            ImplCommand::InputBlocking(_) => {
                unreachable!("input-blocking tasks run from their own queue")
            }
            ImplCommand::WheelAck { document_generation, result } => {
                if document_generation == presentation.input.generation() {
                    presentation.input.gestures.OnWheelEventAck(result);
                }
            }
            ImplCommand::GestureAck { dispatch_id, result } => {
                // CallCallback on the compositor thread
                // (widget_input_handler_manager.cc:1209-1218).
                presentation.ack_gesture(dispatch_id, InputEventResultSource::kMainThread, result);
            }
            ImplCommand::TouchArbitrationChanged(change) => {
                presentation.input.arbitration_changed(change);
            }
            ImplCommand::Touch { mut touch, queued_at, samples, pending } => {
                let scale = browser::page::InputWidgetScale(presentation.input_scale);
                let Some(TouchAdmission { packet, ack, contact, cancel_fling }) =
                    presentation.input.admit_touch(&mut touch, queued_at, scale, |x, y| {
                        presentation.client.viewport.valid()
                            && presentation.compositor.no_touch_handler_at(x, y)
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
                    // Use only a synchronous lift result. A delayed hit test
                    // must never attach old travel to another touch.
                    if let Some(end) = result.touch_pan_end {
                        presentation.input.gestures.TouchPanEnded(
                            ack.unique_touch_event_id,
                            end.travel,
                            end.stretched,
                        );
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
                    let _ = presentation.flush_frames()?;
                }
            }
            ImplCommand::TouchAck(ack) => {
                browser_tracing::instant("input", "Touch.Ack", &[("id", ack.unique_touch_event_id as f64)]);
                _pending_input = host_pan.ack(ack.document_generation, ack.unique_touch_event_id);
                presentation.ack_touch(ack)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::DebounceExpired => {
                let now = presentation.input_time(Instant::now());
                presentation.expire_gesture_debounce(now)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::DocumentDetached { generation } => {
                if let Some(stale) = host_pan.reset() {
                    presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
                }
                sampled_input = false;
                for ack in presentation.input.detach(generation) {
                    presentation.dispatch_gesture_ack(ack);
                }
            }
            ImplCommand::StopFling => {
                let now = presentation.input_time(Instant::now());
                let output = presentation.input.gestures.StopFling(now);
                presentation.deliver_fling_output(output)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Stop => {
                if let Some(stale) = host_pan.reset() {
                    presentation.did_not_produce_frame(stale.source_id, stale.sequence_number);
                }
                presentation.event_timing_did_not_swap();
                presentation.compositor.stop();
                presentation.client.subscription.subscribe(false);
                return Ok(Next::Stop);
            }
            ImplCommand::EventTimingRequests { requests } => {
                // Frames already produced before this request belong to the
                // preceding swap promises. Drain them before admitting it.
                let _ = presentation.flush_frames()?;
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
                        let _ = presentation.flush_frames()?;
                    }
                }
            }
            ImplCommand::MainFrameFinished { content, child_frames, input_scale, redraw } => {
                presentation.main_frame_finished(content, child_frames, input_scale, redraw)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Pump => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.Pump");
                queue.poll(|| -> Result<(), RuntimeFailure> {
                    let result = presentation.compositor.poll()?;
                    presentation.gesture_acks(&result.gesture_acks);
                    presentation.deliver_input_effects(result.effects);
                    let _ = presentation.flush_frames()?;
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
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::RunTask { task, .. } => task(),
            ImplCommand::Reclaim(resources) => {
                let _impl_trace = browser_tracing::span("compositor", "Impl.Reclaim");
                presentation.compositor.reclaim_resources(resources)?;
                let _ = presentation.flush_frames()?;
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
                    presentation.input.gestures.ProgressFlingOnFrame(now, &frame.args, frame.animation_tick);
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
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Gesture { mut gesture, queued_at, samples } => {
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
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::InputHandler(task) => {
                let input = match task {
                    browser::page::CompositorThreadTask::ImplInput(input) => browser::page::ImplInput(input),
                    browser::page::CompositorThreadTask::GestureScroll(gesture) => {
                        browser::page::GestureCompositorInput(&gesture)?
                    }
                    _ => unreachable!("input-handler task"),
                };
                let result = presentation.compositor.input(input)?;
                assert!(result.dom_ack.is_none(), "source continuation cannot redispatch its DOM wheel");
                presentation.finish_gesture_input(result)?;
                let _ = presentation.flush_frames()?;
            }
            ImplCommand::Wheel { mut wheel, queued_at, samples } => {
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
                wheel.compositor_owned = result.compositor_owned;
                wheel.compositor_nonblocking = result.dom_ack.is_none();
                if let Some(request) = result.dom_ack {
                    wheel.compositor_ack.push(request);
                }
                // Blocking raw wheel awaits its canonical DOM ack. The
                // gesture and any main-thread hit-test callback return to this
                // same impl InputHandler; no main-thread offset fallback runs.
                presentation.gesture_acks(&result.gesture_acks);
                let _ = presentation.client.main.send(Command::ExternalWheel {
                    document_generation: presentation.input.generation(),
                    wheel,
                    queued_at,
                    samples,
                    effects: result.effects,
                });
                // InputHandler mutates the resident active tree immediately,
                // but an input callback is not a BeginFrame lifecycle.  In
                // Chromium, InputHandlerProxy can forward a compositor frame
                // which cc already produced, while a pending main-tree commit
                // remains scheduled for its BeginFrame.  Calling publish()
                // here also commits that pending PaintArtifact and can keep
                // the impl sequence inside commit/raster work for tens of
                // milliseconds while newer wheel samples queue behind it.
                // Forward only output already produced by this input; Tick or
                // the scheduler Pump owns the pending commit.
                //
                // Source: content/renderer/input/input_handler_proxy.cc;
                //         cc/trees/proxy_impl.cc ScheduledActionDraw.
                let _ = presentation.flush_frames()?;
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
            presentation.compositor.needs_begin_frames() || presentation.input.gestures.fling_in_progress();
        // LayerTreeFrameSink::SetNeedsBeginFrame reaching
        // CompositorFrameSinkSupport (client_needs_begin_frame_), which
        // decides whether Viz expects this surface to answer a BeginFrame.
        presentation.client.subscription.subscribe(wants_begin_frame && presentation.compositor.active());
        if wants_begin_frame {
            presentation.client.source.request_begin_frame();
        }
        Ok(Next::Again)
    }
}
/// A document-thread post to the compositor thread as this runner's command.
#[allow(non_snake_case)]
pub(super) fn CompositorThreadCommand(task: browser::page::CompositorThreadTask) -> ImplCommand {
    use browser::page::CompositorThreadTask as Task;
    match task {
        Task::DocumentDetached { generation } => ImplCommand::DocumentDetached { generation },
        task @ (Task::ImplInput(_) | Task::GestureScroll(_)) => ImplCommand::InputHandler(task),
        Task::Gesture(gesture) => ImplCommand::Gesture { gesture, queued_at: Instant::now(), samples: 1 },
        Task::WheelEventAck { document_generation, result } => {
            ImplCommand::WheelAck { document_generation, result }
        }
        Task::GestureEventAck { dispatch_id, consumed } => ImplCommand::GestureAck {
            dispatch_id,
            result: if consumed {
                InputEventResultState::kConsumed
            } else {
                InputEventResultState::kNotConsumed
            },
        },
        Task::TouchEventAck(ack) => ImplCommand::TouchAck(ack),
    }
}
/// The task of a command the stopped compositor thread handed back.
#[allow(non_snake_case)]
pub(super) fn CompositorThreadTaskOf(command: ImplCommand) -> browser::page::CompositorThreadTask {
    use browser::page::CompositorThreadTask as Task;
    match command {
        ImplCommand::DocumentDetached { generation } => Task::DocumentDetached { generation },
        ImplCommand::InputHandler(task) => task,
        ImplCommand::Gesture { gesture, .. } => Task::Gesture(gesture),
        ImplCommand::WheelAck { document_generation, result } => {
            Task::WheelEventAck { document_generation, result }
        }
        ImplCommand::GestureAck { dispatch_id, result } => {
            Task::GestureEventAck { dispatch_id, consumed: result == InputEventResultState::kConsumed }
        }
        ImplCommand::TouchAck(ack) => Task::TouchEventAck(ack),
        _ => unreachable!("posted compositor-thread task"),
    }
}
