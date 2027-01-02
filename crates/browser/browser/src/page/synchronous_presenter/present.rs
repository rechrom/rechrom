//! The test embedder of the impl half for a Page without an external
//! compositor runtime (headless `PaintInto`, `RenderHtml` and the browser
//! tests). It drives the supplied `IImplCompositorEngine` with the
//! Viz/Renderer it presents into, on the document thread; the main half
//! stays the widget's (`widget::LayerTreeView`). The halves are independent
//! instances connected only by the in-process Proxy queues, which this
//! presenter drains after each call (decision D1; cc's
//! SingleThreadProxy::CompositeImmediately shape). It holds no Page state:
//! every main-side call goes through the LayerTreeView it is handed, with
//! the widget as LayerTreeHostClient.
use super::super::widget::{FrameSink, ImplToMainQueue, ILayerTreeView, MainToImplQueue, WidgetClient};
use super::super::*;
use compositor::{
    input::CompositorInput, mutation::CompositorMutation,
    output::CompositorOutput,
};
use compositor_values::begin_frame::{BeginFrameArgs, BeginFrameArgsType};

pub(in crate::page) struct SynchronousPresenter {
    compositor: Box<dyn crate::IImplCompositorEngine>,
    // ProxyMain -> ProxyImpl and ProxyImpl -> ProxyMain queues of the
    // in-process transport.
    to_impl: MainToImplQueue,
    to_main: ImplToMainQueue,
    draining_proxy_tasks: bool,
    // The impl task runner's clock (the Page compositor executor).
    clock: Arc<PageCompositorExecutor>,
    viz: Box<dyn viz::adapter::engine::IVizEngine>,
    renderer: crate::DisplayRenderer,
    surface: viz::adapter::SurfaceId,
    next_surface: u64,
    local_surface_id: Option<compositor::frame::LocalSurfaceId>,
    surface_parameters: Option<(u32, u32, u32)>,
    rendered_surface: Option<viz::adapter::SurfaceId>,
    // The artifact for the next BeginMainFrame, retained until the push.
    artifact: Option<(Arc<paint::artifact::PaintArtifact>, u32, u32, f64)>,
    // The synchronous InputHandlerProxy results of the current call.
    input_effects: Vec<compositor::output::CompositorInputEffect>,
    begin_frame_sequence: u64,
    needs_begin_frames: bool,
    work_pending: bool,
    main_commit_pending: bool,
    // The layout zoom of the active tree's artifact (InputRouter's widget
    // scale).
    input_scale: f64,
    scroll: platform::ScrollPreferences,
    // Manual driving of the synchronous presenter: the synthetic input
    // BeginFrame may need one or more owner-sequence Polls to reach
    // ScheduledActionDraw. Keep those Polls runnable, then hold later input
    // work once a frame is sent.
    input_frame_issued_since_physical: bool,
    input_frame_pump_pending: bool,
    // A budget-limited Poll may leave already runnable typed impl tasks.
    owner_turn_pending: bool,
}

impl SynchronousPresenter {
    /// The impl half for `init` (ProxyImplInit from the widget's
    /// LayerTreeView::Initialize) over the in-process queues, with the
    /// Page's executors and RasterEngine as its injected services.
    pub(in crate::page) fn new(
        scroll: platform::ScrollPreferences,
        init: Box<layerize::commit::proxy::ProxyImplInit>,
        to_impl: MainToImplQueue,
        to_main: ImplToMainQueue,
        executor: Arc<PageCompositorExecutor>,
        raster_executor: Arc<PageCompositorExecutor>,
        raster_engine: &Arc<dyn IRasterEngine>,
        discardable_memory: Option<crate::DiscardableMemoryAllocator>,
        presentation: crate::SynchronousEngines,
    ) -> io::Result<Self> {
        let crate::SynchronousEngines { mut compositor, display: engines } = presentation;
        compositor.Initialize(
            compositor_input::CompositorServicesFor(
                executor.clone(), raster_executor, raster_engine, discardable_memory,
            ),
            init,
            to_main.clone(),
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(Self {
            compositor,
            to_impl,
            to_main,
            draining_proxy_tasks: false,
            clock: executor,
            viz: engines.viz,
            renderer: engines.renderer,
            surface: viz::adapter::SurfaceId(1),
            next_surface: 2,
            local_surface_id: None,
            surface_parameters: None,
            rendered_surface: None,
            artifact: None,
            input_effects: Vec::new(),
            begin_frame_sequence: 0,
            needs_begin_frames: false,
            work_pending: false,
            main_commit_pending: false,
            input_scale: 1.0,
            scroll,
            input_frame_issued_since_physical: false,
            input_frame_pump_pending: false,
            owner_turn_pending: false,
        })
    }

    /// DestroyProxyImplOnImplThread (proxy_main.cc:916-946), before the
    /// main half stops.
    pub(in crate::page) fn Shutdown(&mut self) {
        self.compositor.Shutdown();
    }

    pub(in crate::page) fn NeedsBeginFrames(&self) -> bool {
        self.needs_begin_frames
    }

    /// Requests a commit, then drives manual BeginFrames until the
    /// BeginMainFrame that pushes `artifact` has committed and its frame was
    /// drawn or cc reports a stable frame.
    pub(in crate::page) fn CommitArtifact(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<()> {
        self.artifact = Some((artifact.clone(), width, height, scale));
        host.Apply(main_compositor::LayerTreeInput::NeedsCommit);
        self.RunInProcessProxyTasks(host, client)?;
        for _ in 0..16 {
            let output = self.BeginFrame()?;
            let stable_frame = output.frame.is_none() && !output.needs_begin_frames;
            let (_, submitted_latest_commit, _, main_commit_pending) =
                self.AcceptOutput(host, client, output)?;
            if self.artifact.is_none()
                && !main_commit_pending
                && (submitted_latest_commit || stable_frame)
            {
                return Ok(());
            }
        }
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "compositor is still preparing the committed PaintArtifact",
        ))
    }

    /// The in-process Proxy transport: runs the posted tasks of both
    /// directions in queue order until neither queue has one. ProxyMain runs
    /// each ProxyImpl -> ProxyMain task with the widget as its client; a
    /// BeginMainFrame commits the artifact Page committed for it
    /// (`CommitArtifact`), or none.
    pub(in crate::page) fn RunInProcessProxyTasks(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
    ) -> io::Result<()> {
        if std::mem::replace(&mut self.draining_proxy_tasks, true) {
            return Ok(());
        }
        // A turn of the impl sequence: delayed tasks now due run first.
        self.clock.RunDueDelayedTasks();
        let result = (|| -> io::Result<()> {
            loop {
                if let Some(task) = self.to_main.TakeTask() {
                    match task {
                        layerize::commit::proxy::ImplToMain::BeginMainFrame(state) => {
                            client.PushArtifact(self.artifact.take());
                            host.BeginMainFrame(state, client);
                            // An aborted frame pushes nothing; its artifact
                            // is not carried into a later frame.
                            client.PushArtifact(None);
                            client.TakeFailure()?;
                            self.input_scale = host.InputScale();
                        }
                        task => {
                            host.RunImplTask(task, client);
                            client.TakeFailure()?;
                        }
                    }
                } else if let Some(task) = self.to_impl.TakeTask() {
                    let output = self
                        .compositor
                        .RunMainThreadTask(task)
                        .map_err(|error| io::Error::other(error.to_string()))?;
                    self.AcceptOutput(host, client, output)?;
                } else {
                    return Ok(());
                }
            }
        })();
        self.draining_proxy_tasks = false;
        result
    }

    fn OutputResult(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        output: CompositorOutput,
    ) -> io::Result<CompositorWheelResult> {
        let (submitted, _, _, _) = self.AcceptOutput(host, client, output)?;
        let mut result = CompositorWheelResult {
            submitted,
            ..Default::default()
        };
        for effect in self.input_effects.drain(..) {
            result.AddInputEffect(effect);
        }
        Ok(result)
    }

    pub(in crate::page) fn AcceptOutput(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        first: CompositorOutput,
    ) -> io::Result<(bool, bool, bool, bool)> {
        // Owner turns run here at most this many times per call; a cc task
        // that keeps reposting itself must not hold the document thread.
        const MAX_OWNER_TURNS: usize = 16;
        let mut pending = std::collections::VecDeque::from([first]);
        let mut submitted = false;
        let mut submitted_latest_commit = false;
        let mut needs_begin_frames = false;
        let mut main_commit_pending = false;
        let mut turns = 0usize;
        let mut owner_turns = 0usize;
        loop {
            while let Some(mut output) = pending.pop_front() {
                turns += 1;
                if turns > 64 {
                    return Err(io::Error::other(
                        "compositor output did not reach a stable frame boundary",
                    ));
                }
                // Each output reports the engine's current subscription state.
                // Ack/reclaim outputs later in this queue supersede earlier values.
                needs_begin_frames = output.needs_begin_frames;
                main_commit_pending = output.main_commit_pending;
                self.needs_begin_frames = needs_begin_frames;
                self.work_pending = output.work_pending;
                self.main_commit_pending = main_commit_pending;
                self.input_effects.append(&mut output.input_effects);
                let frame_matches_latest_commit = output.frame_matches_latest_commit;
                let Some(frame) = output.frame else {
                    continue;
                };
                let (accepted, returned_resources) = self.SubmitFrame(frame.local_surface_id, frame.frame)?;
                submitted |= accepted;
                submitted_latest_commit |= accepted && frame_matches_latest_commit;
                pending.push_back(
                    self.compositor
                        .Apply(CompositorMutation::DidReceiveCompositorFrameAck)
                        .map_err(|error| io::Error::other(error.to_string()))?,
                );
                if !returned_resources.is_empty() {
                    pending.push_back(
                        self.compositor
                            .Apply(CompositorMutation::ReclaimResources(returned_resources))
                            .map_err(|error| io::Error::other(error.to_string()))?,
                    );
                }
            }
            // CompositorOutput::work_pending is the Engine owner-turn
            // contract: Poll stops after a wall-clock budget
            // (EngineAssembly::Poll, OWNER_TURN_BUDGET) and leaves runnable
            // typed impl tasks queued (the deadline of the BeginFrame just
            // sent, a pending BeginFrame, raster completions, the commit
            // chain that sends BeginMainFrame). The native embedding posts
            // the owner turn to its impl runner (PageCompositor::needs_poll).
            // This presenter has no separate impl thread: it runs the turn
            // here, where the compositor task runner would run the posted
            // task, as cc's impl task runner runs every posted task in order
            // (base::SequencedTaskRunner; no time slice). Leaving it queued
            // made a synchronous caller's result depend on how much work fit
            // in 1 ms of wall time: under CPU contention an input frame's
            // BeginMainFrame was never sent, so the impl scroll offset never
            // reached the main-thread ScrollableArea.
            if !self.work_pending || owner_turns == MAX_OWNER_TURNS {
                break;
            }
            owner_turns += 1;
            self.clock.RunDueDelayedTasks();
            pending.push_back(
                self.compositor
                    .Poll()
                    .map_err(|error| io::Error::other(error.to_string()))?,
            );
        }
        // A turn still left (MAX_OWNER_TURNS reached) is the next Pump's.
        self.owner_turn_pending |= self.work_pending;
        self.RunInProcessProxyTasks(host, client)?;
        Ok((
            submitted,
            submitted_latest_commit,
            needs_begin_frames,
            main_commit_pending,
        ))
    }

    /// A delegated video child Surface frame, submitted into this
    /// presenter's Viz.
    pub(in crate::page) fn SubmitChildFrame(
        &mut self,
        surface_id: viz::adapter::SurfaceId,
        frame: compositor::frame::CompositorFrame,
    ) -> io::Result<()> {
        self.viz
            .SubmitFrame(surface_id, frame)
            .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(())
    }

    fn BeginFrame(&mut self) -> io::Result<CompositorOutput> {
        self.begin_frame_sequence = self.begin_frame_sequence.wrapping_add(1).max(1);
        let now = self.clock.Now();
        let interval = BeginFrameArgs::DefaultInterval();
        let mut trace = browser_tracing::span("compositor", "PageCompositor.ManualBeginFrame");
        trace.set("external_presentation", 0.0);
        trace.set("sequence", self.begin_frame_sequence as f64);
        self.clock.RunDueDelayedTasks();
        self.compositor
            .BeginFrame(BeginFrameArgs {
                frame_time: now,
                deadline: now + interval,
                interval,
                unthrottled_interval: interval,
                frame_id: BeginFrameId {
                    source_id: BeginFrameArgs::kManualSourceId,
                    sequence_number: self.begin_frame_sequence,
                },
                trace_id: self.begin_frame_sequence as i64,
                dispatch_time: now,
                client_arrival_time: now,
                type_: BeginFrameArgsType::NORMAL,
                ..BeginFrameArgs::default()
            })
            .map_err(|error| io::Error::other(error.to_string()))
    }

    pub(in crate::page) fn NeedsPump(&self) -> bool {
        // Keep posting owner turns only when an actual Poll exhausted its
        // budget with runnable typed tasks left.
        self.input_frame_pump_pending || self.owner_turn_pending
    }

    /// Runs work posted to cc's injected task runner (the native embedding's
    /// impl-sequence Pump).
    pub(in crate::page) fn Pump(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
    ) -> io::Result<CompositorWheelResult> {
        self.clock.RunDueDelayedTasks();
        let input_frame_pump = std::mem::take(&mut self.input_frame_pump_pending);
        let output = self
            .compositor
            .Poll()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let result = self.OutputResult(host, client, output)?;
        self.input_frame_issued_since_physical |= result.submitted;
        self.input_frame_pump_pending = input_frame_pump && !result.submitted && self.work_pending;
        self.owner_turn_pending = self.work_pending;
        Ok(result)
    }

    pub(in crate::page) fn Wheel(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        wheel: &::interaction::input_events::WheelEvent,
    ) -> io::Result<CompositorWheelResult> {
        let timestamp = self
            .clock
            .TimeTicks(wheel.timestamp.unwrap_or_else(std::time::Instant::now));
        let (input, has_delta) = compositor_input::WheelCompositorInput(
            wheel,
            timestamp,
            compositor_input::InputWidgetScale(self.input_scale),
            self.scroll,
        );
        self.WheelInput(host, client, input, has_delta)
    }

    /// The InputHandlerProxy call of an input-queue message
    /// (ContinueScrollBeginAfterMainThreadHitTest, the wheel DOM
    /// acknowledgement, the injected scrollbar gesture).
    pub(in crate::page) fn ImplInput(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        input: InputToImpl,
    ) -> io::Result<CompositorWheelResult> {
        self.WheelInput(host, client, compositor_input::ImplInput(input), false)
    }

    /// A browser-dispatched scroll or pinch gesture on the impl half.
    pub(in crate::page) fn GestureScroll(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        gesture: &interaction::input_events::WebGestureEvent,
    ) -> io::Result<CompositorWheelResult> {
        let input = compositor_input::GestureCompositorInput(gesture)?;
        self.WheelInput(host, client, input, false)
    }

    /// The InputHandlerProxy call of `input` where the compositor task
    /// runner would run it.
    pub(in crate::page) fn WheelInput(
        &mut self,
        host: &dyn ILayerTreeView,
        client: &mut WidgetClient<'_>,
        input: CompositorInput,
        allow_input_frame: bool,
    ) -> io::Result<CompositorWheelResult> {
        let output = self
            .compositor
            .Apply(CompositorMutation::Input(input))
            .map_err(|error| io::Error::other(error.to_string()))?;
        let mut result = self.OutputResult(host, client, output)?;
        // A compositor scroll requests redraw on the existing scheduler. The
        // synchronous presenter has no external frame source; it explicitly
        // drives a frame after the input mutation.
        let input_frame = result.compositor_owned
            && allow_input_frame
            && !result.submitted
            && !self.input_frame_issued_since_physical;
        if input_frame {
            self.input_frame_issued_since_physical = true;
            let output = self.BeginFrame()?;
            let immediate = self.OutputResult(host, client, output)?;
            self.input_frame_pump_pending = !immediate.submitted && self.work_pending;
            result.submitted |= immediate.submitted;
            result.compositor_owned |= immediate.compositor_owned;
            result.gesture_acks.extend(immediate.gesture_acks);
            result.effects.extend(immediate.effects);
        }
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::page) fn RenderToTarget(
        &mut self,
        width: u32,
        height: u32,
        target: &mut [u32],
        format: PixelFormat,
        stride: usize,
        retained: bool,
        profile: Option<(std::time::Instant, std::time::Instant)>,
    ) -> io::Result<RenderUpdate> {
        let surface = self.surface;
        let output = viz::adapter::DeviceRect::FromXYWH(0, 0, width as i32, height as i32);
        let placement = viz::adapter::SurfacePlacement {
            surface_id: surface,
            destination: output,
        };
        let (update, viz_output) = {
            let mut viz_output = self
                .viz
                .Aggregate(output, &[placement])
                .map_err(|error| io::Error::other(error.to_string()))?;
            let aggregated_at = profile.map(|_| std::time::Instant::now());
            let aggregate_damage_pixels = viz_output.DamagePixels();
            let owned_target = target.to_vec();
            let (update, rendered_target) = self.renderer.Render(
                &mut viz_output,
                renderer::PixelTarget {
                    width,
                    height,
                    pixels: renderer::PixelStorage::owned(owned_target),
                    format,
                    row_stride: stride,
                    framebuffer_damage: if retained && self.rendered_surface == Some(surface) {
                        Default::default()
                    } else {
                        output
                    },
                },
            )?;
            target.copy_from_slice(&rendered_target.pixels);
            if let (Some((started, committed)), Some(aggregated)) = (profile, aggregated_at) {
                eprintln!(
                    "page-render-profile commit_ms={:.3} aggregate_ms={:.3} raster_ms={:.3} total_ms={:.3} passes={} quads={} frame_damage_pixels={} replay_damage_pixels={}",
                    (committed - started).as_secs_f64() * 1000.0,
                    (aggregated - committed).as_secs_f64() * 1000.0,
                    aggregated.elapsed().as_secs_f64() * 1000.0,
                    started.elapsed().as_secs_f64() * 1000.0,
                    update.passes,
                    update.quads,
                    aggregate_damage_pixels,
                    update.damage_pixels,
                );
            }
            (update, viz_output)
        };
        self.viz.DidDraw(viz_output);
        self.rendered_surface = Some(surface);
        Ok(update)
    }
}

#[cfg(test)]
#[test]
fn compositor_work_pending_runs_the_owner_turn_before_returning() {
    let page = Page::ForTesting(crate::CreatePageHostEnvironment(320, 200));
    page.state.widget.WithPresenter(true, |presenter, host, client| {
        // The owner turn an output asks for runs where the compositor task
        // runner would, before the synchronous caller reads the result.
        presenter.AcceptOutput(
            host,
            client,
            CompositorOutput {
                frame: None,
                did_not_produce_frame: None,
                frame_matches_latest_commit: false,
                input_effects: Vec::new(),
                needs_begin_frames: false,
                work_pending: true,
                main_commit_pending: false,
            },
        )?;
        assert!(!presenter.work_pending);
        assert!(!presenter.NeedsPump());

        // A later stable output cannot erase a continuation left queued.
        presenter.owner_turn_pending = true;
        presenter.AcceptOutput(
            host,
            client,
            CompositorOutput {
                frame: None,
                did_not_produce_frame: None,
                frame_matches_latest_commit: false,
                input_effects: Vec::new(),
                needs_begin_frames: false,
                work_pending: false,
                main_commit_pending: false,
            },
        )?;
        assert!(presenter.NeedsPump());
        Ok(())
    })
    .unwrap();
}

// Surface generation and frame resources travel together. The in-process
// target has no native presentation clock or presentation feedback.
impl FrameSink for SynchronousPresenter {
    type Surface = compositor::frame::LocalSurfaceId;
    type Pass = viz_common::CompositorRenderPass;
    type Ack = (bool, Vec<compositor::resources::RasterReturnedResource>);

    fn SubmitFrame(
        &mut self,
        local_surface_id: Self::Surface,
        frame: viz_common::CompositorFrame,
    ) -> io::Result<Self::Ack> {
        let root = frame
            .render_pass_list
            .last()
            .ok_or_else(|| io::Error::other("compositor frame has no root render pass"))?;
        let parameters = (
            root.output_rect.width().max(0) as u32,
            root.output_rect.height().max(0) as u32,
            frame.metadata.device_scale_factor.to_bits(),
        );
        let mut returned = Vec::new();
        if let Some(current) = self.local_surface_id {
            let same_embed = current.embed_token == local_surface_id.embed_token;
            if same_embed && !local_surface_id.IsSameOrNewerThan(&current) {
                returned.extend(frame.resource_list.iter().map(
                    compositor::resources::RasterTransferableResource::ToReturnedResource,
                ));
                return Ok((false, returned));
            }
        }
        let generation_changed = self
            .local_surface_id
            .is_some_and(|current| current != local_surface_id);
        if !generation_changed
            && self
                .surface_parameters
                .is_some_and(|current| current != parameters)
        {
            return Err(io::Error::other(
                "CompositorFrame dimensions changed without a new LocalSurfaceId",
            ));
        }
        if generation_changed {
            if let Some(resources) = self.viz.DestroySurface(self.surface) {
                returned.extend(resources);
            }
            self.surface = viz::adapter::SurfaceId(self.next_surface);
            self.next_surface = self.next_surface.wrapping_add(1).max(1);
            self.rendered_surface = None;
        }
        self.local_surface_id = Some(local_surface_id);
        self.surface_parameters = Some(parameters);
        let accepted = self
            .viz
            .SubmitFrame(self.surface, frame)
            .map_err(|error| io::Error::other(error.to_string()))?;
        returned.extend(accepted.returned_resources);
        Ok((true, returned))
    }
}

#[cfg(test)]
mod injection_tests {
    use super::*;

    // The presenter must initialize and drive the exact impl instance supplied
    // by the caller, with the same raster service for tiles and UI images.
    struct ObservedImpl {
        native: crate::ImplCompositorEngine,
        with_input: bool,
        raster: Arc<dyn crate::IRasterEngine>,
        starts: Rc<Cell<u32>>,
        frames: Rc<Cell<u32>>,
    }

    use compositor::output::{CompositorError, CompositorOutput};
    use compositor_values::begin_frame::{BeginFrameArgs, BeginFrameId};

    impl crate::IImplCompositorEngine for ObservedImpl {
        fn Initialize(
            &mut self,
            services: compositor::CompositorServices,
            init: Box<compositor::ProxyImplInit>,
            to_main: crate::page::ImplToMainQueue,
        ) -> Result<(), CompositorError> {
            assert!(Arc::ptr_eq(&self.raster, &services.raster_engine));
            self.starts.set(self.starts.get() + 1);
            // Start the same impl again after a rejected host and a complete
            // stop. Only the final attachment may publish to the real main queue.
            let main = layerize::commit::animation_host::AnimationHostOwner::CreateMainInstance(false);
            let start = || Box::new(compositor::ProxyImplInit::new(
                init.config.clone(), init.owner, &main, init.paint_values.clone(),
            ));
            assert!(matches!(
                self.native.Initialize(services.clone(), start(), Default::default()),
                Err(CompositorError::NotReady { stage: "rejected host" })
            ));
            assert!(self.native.Poll().is_err());
            self.native.Initialize(services.clone(), start(), Default::default())?;
            assert!(matches!(
                self.native.Initialize(services.clone(), start(), Default::default()),
                Err(CompositorError::NotReady { stage: "impl already initialized" })
            ));
            self.native.Shutdown();
            self.native.Shutdown();
            assert!(self.native.Poll().is_err());
            self.native.Initialize(services, init, to_main)?;
            if self.with_input {
                return Ok(());
            }
            // A layered compositor can present multiple commits without an
            // input handler. Even an unexpected gesture must finish its callback.
            use crate::compositing::{CompositorInput, CompositorInputEffect, ScrollInputType, ScrollPhase};
            let event = CompositorInput::PinchGesture {
                dispatch_id: 17,
                anchor: Default::default(),
                scale: 1.0,
                input_type: ScrollInputType::kTouchscreen,
                phase: ScrollPhase::Begin,
            };
            let output = self.native.Apply(compositor::mutation::CompositorMutation::Input(event))?;
            assert!(matches!(output.input_effects.as_slice(), [
                CompositorInputEffect::GestureDisposition { dispatch_id: 17, handled: false }
            ]));
            assert!(!output.work_pending && output.frame.is_none());
            assert_eq!(self.native.NonBlockingTouchActionAt(0., 0.), None);
            Ok(())
        }
        fn Shutdown(&mut self) {
            self.native.Shutdown()
        }
        fn NonBlockingTouchActionAt(&mut self, x: f64, y: f64) -> Option<crate::compositing::TouchAction> {
            self.native.NonBlockingTouchActionAt(x, y)
        }
        fn RunMainThreadTask(
            &mut self,
            task: compositor::MainToImplTask,
        ) -> Result<CompositorOutput, CompositorError> {
            self.native.RunMainThreadTask(task)
        }
        fn BeginFrame(&mut self, args: BeginFrameArgs) -> Result<CompositorOutput, CompositorError> {
            self.frames.set(self.frames.get() + 1);
            let output = self.native.BeginFrame(args)?;
            if self.with_input {
                assert_eq!(
                    self.native.NonBlockingTouchActionAt(16., 16.),
                    Some(crate::compositing::TouchAction::kAuto)
                );
            }
            Ok(output)
        }
        fn HasLateDeadline(&self, id: BeginFrameId) -> bool {
            self.native.HasLateDeadline(id)
        }
        fn Apply(
            &mut self,
            mutation: compositor::mutation::CompositorMutation,
        ) -> Result<CompositorOutput, CompositorError> {
            self.native.Apply(mutation)
        }
        fn Poll(&mut self) -> Result<CompositorOutput, CompositorError> {
            self.native.Poll()
        }
    }

    #[test]
    fn synchronous_display_uses_supplied_renderer_across_commits() {
        crate::test_thread::run(exercise_display);
    }

    fn exercise_display() {
        use crate::compositing::{
            ActivationContext, CommitContext, CompositorFrame, DrawContext, DrawEngine, DrawResult,
            hit_testing, CompositorHitTestContext, CompositorHitTestingEngine, CompositorInputEngine,
            ICompositorHitTestingEngine, ICompositorInputEngine, LayerHitTest,
            drawing, DamageTrackingContext, DamageTrackingEngine, DrawPropertiesContext,
            DrawPropertiesEngine, IDamageTrackingEngine, IDrawPropertiesEngine,
            IOcclusionEngine, IRenderSurfaceEngine, InitialRenderSurfaces, OcclusionContext,
            OcclusionEngine, RenderSurfaceContext, RenderSurfaceEngine, TreeDrawEngines,
            FrameContext, FrameEngine, FrameSubmissionContext, SubmitInfo,
            IDrawEngine, IFrameEngine, IRenderPassEngine, ITreeSyncEngine,
            BeginImplFrameDeadlineMode, ISchedulerEngine, RenderPassContext, RenderPassEngine,
            passes, IQuadEngine, IRenderPassPruningEngine, ISurfacePassEngine, QuadContext,
            QuadEngine, RenderPassPruningContext, RenderPassPruningEngine, SurfacePassContext,
            SurfacePassEngine,
            SchedulerAction, SchedulerContext, SchedulerEngine, TreeSyncEngine,
            EvictionTilePriorityQueue, ITileAssignmentEngine, ITileEngine, ITilePriorityEngine,
            ITileManager, TileEvent, TileEventResult, TileImages, TileManagerContext, TileManagerInit,
            TileResources, ITileStore, ITileStoreEngine, ResidentTiles, TileId, TileKey, TileManagerId,
            ITileTaskEngine, RasterQueueType, RasterTilePriorityQueue, ScheduledDecodeTasks,
            ScheduledRasterTasks, TileAssignmentConfig, TileAssignmentContext, TileAssignmentEngine,
            TileAssignmentOutcome, TileDecodeTasks, TileDrawContext, TileEngine, TilePrepareContext,
            TilePriorityContext, TilePriorityEngine, TileRasterTasks, TileTaskEngine, TreePriority,
        };
        use crate::compositing::image_tracking::{
            CheckerImageClient, CheckerImageTrackerEngine, DecodedImageTrackerEngine,
            ICheckerImageTracker, ICheckerImageTrackerEngine, IDecodedImageTracker,
            IDecodedImageTrackerEngine, IImageControllerEngine, IImageDecodeRequests,
            ImageControllerEngine, ImageControllerInit, ImageTracking, SequencedTaskRunner,
        };
        use crate::compositing::raster_buffer::{
            IRasterBufferProvider, IRasterBufferProviderEngine, ISharedImageEngine,
            ISharedImageInterface, RasterBufferMode, RasterBufferProviderEngine,
            RasterBufferProviderInit, SharedImageEngine, SharedImageInit,
        };
        use crate::compositing::tiling::{
            ITileInvalidationEngine, ITileReuseEngine, InvalidatedTiles, TileInvalidation,
            ITileOcclusionEngine, ITileRequirementEngine, TileActivationContext, TileOcclusionContext,
            TileOcclusionEngine, TileRequirementEngine, TileVisibility,
            ITilePredecodeEngine, ITileRankingEngine, PriorityRectType, TilePredecodeEngine,
            TilePriority, TileRankingContext, TileRankingEngine,
            TileInvalidationEngine, TileReuseContext, TileReuseEngine, WhichTree,
            IRasterScaleEngine, ITileSizeEngine, PictureLayerEngines, RasterScaleContext,
            RasterScaleEngine, RasterScaleSelection, Size as TileSize, TileSizeEngine, TileSizeParams,
            IPictureLayerTilingEngine, IPictureLayerTilingSetEngine, ITilingPriorityGeometryEngine,
            PictureLayerTiling, PictureLayerTilingEngine, PictureLayerTilingInit, PictureLayerTilingSet,
            PictureLayerTilingSetEngine, PictureLayerTilingSetInit, PictureLayerTilingState,
            Rect as TilingRect, TileMemoryLimitPolicy, TilingPriorityGeometryEngine,
            TilingPriorityInput, TilingPriorityRects,
        };
        use crate::compositing::resource_pool::ResourcePoolServices;
        use renderer::PixelTarget;

        #[derive(Default)]
        struct Scheduling {
            actions: Cell<u32>,
            subscriptions: Cell<u32>,
            deadlines: Cell<u32>,
        }

        impl ISchedulerEngine for Scheduling {
            fn NextAction(&self, context: SchedulerContext<'_>) -> SchedulerAction {
                self.actions.set(self.actions.get() + 1);
                SchedulerEngine.NextAction(context)
            }

            fn ShouldSubscribeToBeginFrames(&self, context: SchedulerContext<'_>) -> bool {
                self.subscriptions.set(self.subscriptions.get() + 1);
                SchedulerEngine.ShouldSubscribeToBeginFrames(context)
            }

            fn CurrentBeginImplFrameDeadlineMode(
                &self,
                context: SchedulerContext<'_>,
            ) -> BeginImplFrameDeadlineMode {
                self.deadlines.set(self.deadlines.get() + 1);
                SchedulerEngine.CurrentBeginImplFrameDeadlineMode(context)
            }
        }

        #[derive(Default)]
        struct TileCalls {
            managers: Cell<u32>,
            stores: Cell<u32>,
            sets: Cell<u32>,
            tilings: Cell<u32>,
            scales: Cell<u32>,
            sizes: Cell<u32>,
            invalidations: Cell<u32>,
            reuse_checks: Cell<u32>,
            activation_checks: Cell<u32>,
            draw_checks: Cell<u32>,
            occlusion_checks: Cell<u32>,
            local_occlusion_checks: Cell<u32>,
            ranked: Cell<u32>,
            phase_hints: Cell<u32>,
            image_only_checks: Cell<u32>,
            checker_checks: Cell<u32>,
            geometry: Cell<u32>,
            live_rects: Cell<u32>,
            controllers: Cell<u32>,
            requests: RefCell<Option<std::sync::Weak<dyn IImageDecodeRequests>>>,
            inserted: Cell<u32>,
            lookups: Cell<u32>,
            removed: Cell<u32>,
            bindings: Cell<u32>,
            pools: Cell<u32>,
            buffers: Cell<u32>,
            shared_images: RefCell<Option<std::sync::Weak<dyn ISharedImageInterface>>>,
            pool_services: RefCell<Option<std::sync::Weak<dyn ResourcePoolServices>>>,
            caches: Cell<u32>,
            cache: RefCell<Option<std::sync::Weak<dyn crate::compositing::IImageDecodeCache>>>,
            schedules: Cell<u32>,
            destroyed: Cell<u32>,
            prepares: Cell<u32>,
            draws: Cell<u32>,
            queues: Cell<u32>,
            assignments: Cell<u32>,
            raster: Cell<u32>,
            decode: Cell<u32>,
        }

        impl ISharedImageEngine for TileCalls {
            fn CreateSharedImages(&self, init: SharedImageInit<'_>) -> Arc<dyn ISharedImageInterface> {
                let images = SharedImageEngine.CreateSharedImages(init);
                assert!(self.shared_images.replace(Some(Arc::downgrade(&images))).is_none());
                images
            }
        }
        impl IRasterBufferProviderEngine for TileCalls {
            fn CreateProvider(&self, init: RasterBufferProviderInit<'_>) -> Box<dyn IRasterBufferProvider> {
                let images = self.shared_images.borrow().as_ref().unwrap().upgrade().unwrap();
                assert!(Arc::ptr_eq(&images, init.images));
                assert!(matches!(init.mode, RasterBufferMode::Software));
                self.buffers.set(self.buffers.get() + 1);
                let provider = RasterBufferProviderEngine.CreateProvider(init);
                assert!(provider.RasterFlushCapability().is_none());
                provider
            }
        }
        impl crate::compositing::IResourcePoolEngine for TileCalls {
            fn CreatePool(
                &self,
                init: crate::compositing::ResourcePoolInit,
            ) -> Box<dyn crate::compositing::IResourcePool> {
                self.pools.set(self.pools.get() + 1);
                self.pool_services.replace(Some(Arc::downgrade(&init.services)));
                crate::compositing::ResourcePoolEngine.CreatePool(init)
            }
        }

        impl crate::compositing::IImageDecodeCacheEngine for TileCalls {
            fn CreateCache(
                &self,
                init: crate::compositing::ImageDecodeCacheInit<'_>,
            ) -> crate::compositing::image_decode::ImageDecodeCache {
                self.caches.set(self.caches.get() + 1);
                let cache = crate::compositing::ImageDecodeCacheEngine.CreateCache(init);
                self.cache.replace(Some(Arc::downgrade(&cache)));
                cache
            }
        }

        struct Manager(Box<dyn ITileManager>, Rc<TileCalls>);
        impl ITileManager for Manager {
            fn images(&self) -> Option<&TileImages> {
                self.0.images()
            }
            fn resident(&self) -> &ResidentTiles {
                self.0.resident()
            }
            fn resident_mut(&mut self) -> &mut ResidentTiles {
                self.0.resident_mut()
            }
            fn SetResources(&mut self, resources: TileResources, context: TileManagerContext<'_, '_>) {
                self.1.bindings.set(self.1.bindings.get() + 1);
                self.0.SetResources(resources, context);
            }
            fn Schedule(
                &mut self,
                context: TileManagerContext<'_, '_>,
                refill: bool,
                assignment: &dyn ITileAssignmentEngine,
                tasks: &dyn ITileTaskEngine,
            ) -> bool {
                self.1.schedules.set(self.1.schedules.get() + 1);
                self.0.Schedule(context, refill, assignment, tasks)
            }
            fn PrepareToDraw(&mut self, context: TileManagerContext<'_, '_>) -> bool {
                self.0.PrepareToDraw(context)
            }
            fn OnEvent(&mut self, event: TileEvent, context: TileManagerContext<'_, '_>) -> TileEventResult {
                self.0.OnEvent(event, context)
            }
            fn FinishTasksAndCleanUp(&mut self, context: TileManagerContext<'_, '_>) {
                self.0.FinishTasksAndCleanUp(context);
            }
            fn Destroy(&mut self, context: TileManagerContext<'_, '_>) {
                self.1.destroyed.set(self.1.destroyed.get() + 1);
                self.0.Destroy(context);
            }
        }

        struct Tiles(TileEngine, Rc<TileCalls>);
        impl ITileEngine for Tiles {
            fn picture_layers(&self) -> Rc<PictureLayerEngines> {
                self.0.picture_layers()
            }
            fn CreateManager(&self, init: TileManagerInit<'_>) -> Box<dyn ITileManager> {
                self.1.managers.set(self.1.managers.get() + 1);
                let manager = self.0.CreateManager(init);
                assert!(manager.images().is_some());
                Box::new(Manager(manager, self.1.clone()))
            }
            fn PrepareTiles(&self, context: TilePrepareContext<'_, '_>) -> bool {
                self.1.prepares.set(self.1.prepares.get() + 1);
                self.0.PrepareTiles(context)
            }
            fn PrepareToDraw(&self, context: TileDrawContext<'_, '_>) -> bool {
                self.1.draws.set(self.1.draws.get() + 1);
                self.0.PrepareToDraw(context)
            }
            fn priority(&self) -> &dyn ITilePriorityEngine {
                self.0.priority()
            }
        }

        struct TilePolicy(Rc<TileCalls>);

        struct OrderedTiles {
            calls: Rc<TileCalls>,
            entries: std::collections::BTreeMap<TileKey, TileId>,
        }
        impl IRasterScaleEngine for TilePolicy {
            fn SelectRasterScale(&self, context: RasterScaleContext<'_>) -> RasterScaleSelection {
                self.0.scales.set(self.0.scales.get() + 1);
                RasterScaleEngine.SelectRasterScale(context)
            }
        }
        impl ITileSizeEngine for TilePolicy {
            fn CalculateTileSize(&self, params: &TileSizeParams) -> TileSize {
                self.0.sizes.set(self.0.sizes.get() + 1);
                TileSizeEngine.CalculateTileSize(params)
            }
        }
        impl IImageControllerEngine for TilePolicy {
            fn CreateImages(&self, init: ImageControllerInit<'_>) -> ImageTracking {
                self.0.controllers.set(self.0.controllers.get() + 1);
                ImageControllerEngine::new(
                    Box::new(TilePolicy(self.0.clone())),
                    Box::new(TilePolicy(self.0.clone())),
                ).CreateImages(init)
            }
        }
        impl IDecodedImageTrackerEngine for TilePolicy {
            fn CreateTracker(
                &self,
                requests: Arc<dyn IImageDecodeRequests>,
                origin: &Arc<dyn SequencedTaskRunner>,
            ) -> Box<dyn IDecodedImageTracker + Send> {
                self.0.requests.replace(Some(Arc::downgrade(&requests)));
                DecodedImageTrackerEngine.CreateTracker(requests, origin)
            }
        }
        impl ICheckerImageTrackerEngine for TilePolicy {
            fn CreateTracker(
                &self,
                requests: Arc<dyn IImageDecodeRequests>,
                client: &Arc<dyn CheckerImageClient>,
                enabled: bool,
                minimum: usize,
            ) -> Box<dyn ICheckerImageTracker + Send> {
                let decoded = self.0.requests.borrow().as_ref().unwrap().upgrade().unwrap();
                assert!(Arc::ptr_eq(&decoded, &requests));
                CheckerImageTrackerEngine.CreateTracker(requests, client, enabled, minimum)
            }
        }
        struct PictureSets(PictureLayerTilingSetEngine, Rc<TileCalls>);
        impl IPictureLayerTilingSetEngine for PictureSets {
            fn CreateSet(&self, init: PictureLayerTilingSetInit) -> Box<PictureLayerTilingSet> {
                self.1.sets.set(self.1.sets.get() + 1);
                self.0.CreateSet(init)
            }
        }
        impl ITileInvalidationEngine for TileCalls {
            fn InvalidatedTiles(&self, damage: TileInvalidation<'_>) -> InvalidatedTiles {
                self.invalidations.set(self.invalidations.get() + 1);
                TileInvalidationEngine.InvalidatedTiles(damage)
            }
            fn Intersects(&self, damage: TileInvalidation<'_>, tile: TilingRect) -> bool {
                TileInvalidationEngine.Intersects(damage, tile)
            }
            fn InvalidatedContentRect(
                &self,
                damage: TileInvalidation<'_>,
                tile: TilingRect,
            ) -> TilingRect {
                TileInvalidationEngine.InvalidatedContentRect(damage, tile)
            }
        }
        impl ITileRequirementEngine for TileCalls {
            fn IsRequiredForActivation(&self, input: TileActivationContext<'_>) -> bool {
                self.activation_checks.set(self.activation_checks.get() + 1);
                TileRequirementEngine.IsRequiredForActivation(input)
            }
            fn IsRequiredForDraw(&self, input: TileVisibility<'_>) -> bool {
                self.draw_checks.set(self.draw_checks.get() + 1);
                TileRequirementEngine.IsRequiredForDraw(input)
            }
        }
        impl ITileOcclusionEngine for TileCalls {
            fn IsTileOccludedOnCurrentTree(&self, input: TileVisibility<'_>) -> bool {
                self.local_occlusion_checks.set(self.local_occlusion_checks.get() + 1);
                TileOcclusionEngine.IsTileOccludedOnCurrentTree(input)
            }
            fn IsTileOccluded(&self, input: TileOcclusionContext<'_>) -> bool {
                self.occlusion_checks.set(self.occlusion_checks.get() + 1);
                TileOcclusionEngine.IsTileOccluded(input)
            }
        }
        impl ITileRankingEngine for TileCalls {
            fn ClassifyTile(
                &self,
                input: &TileRankingContext<'_>,
                phase: Option<PriorityRectType>,
            ) -> PriorityRectType {
                if phase.is_some() {
                    self.phase_hints.set(self.phase_hints.get() + 1);
                }
                TileRankingEngine.ClassifyTile(input, phase)
            }
            fn ComputePriority(
                &self,
                input: &TileRankingContext<'_>,
                kind: PriorityRectType,
                occluded: bool,
            ) -> TilePriority {
                self.ranked.set(self.ranked.get() + 1);
                let priority = TileRankingEngine.ComputePriority(input, kind, occluded);
                if kind <= PriorityRectType::PENDING_VISIBLE_RECT {
                    assert_eq!(priority.distance_to_visible, 0.);
                }
                priority
            }
        }
        impl ITilePredecodeEngine for TileCalls {
            fn ShouldDecodeCheckeredImages(&self, input: &TileRankingContext<'_>) -> bool {
                self.checker_checks.set(self.checker_checks.get() + 1);
                TilePredecodeEngine.ShouldDecodeCheckeredImages(input)
            }
            fn ShouldProcessImagesOnly(
                &self,
                input: &TileRankingContext<'_>,
                priority: &TilePriority,
            ) -> bool {
                self.image_only_checks.set(self.image_only_checks.get() + 1);
                TilePredecodeEngine.ShouldProcessImagesOnly(input, priority)
            }
        }
        impl ITileReuseEngine for TileCalls {
            fn ShouldCreateTileAt(&self, input: TileReuseContext<'_>) -> bool {
                assert_eq!(input.pending.tree(), WhichTree::PENDING_TREE);
                assert_eq!(input.active.tree(), WhichTree::ACTIVE_TREE);
                self.reuse_checks.set(self.reuse_checks.get() + 1);
                TileReuseEngine.ShouldCreateTileAt(input)
            }
        }
        struct Tilings(PictureLayerTilingEngine, Rc<TileCalls>);
        impl IPictureLayerTilingEngine for Tilings {
            fn CreateTiling(&self, init: PictureLayerTilingInit<'_>) -> Box<PictureLayerTiling> {
                self.1.tilings.set(self.1.tilings.get() + 1);
                let id = init.id;
                let tiling = self.0.CreateTiling(init);
                assert_eq!(tiling.identity(), id);
                tiling
            }
            fn LiveTilesRect(
                &self,
                tiling: &PictureLayerTilingState,
                policy: TileMemoryLimitPolicy,
                slimming: bool,
            ) -> Option<TilingRect> {
                self.1.live_rects.set(self.1.live_rects.get() + 1);
                self.0.LiveTilesRect(tiling, policy, slimming)
            }
        }
        impl ITilingPriorityGeometryEngine for TileCalls {
            fn ComputePriorityRects(&self, input: TilingPriorityInput<'_>) -> TilingPriorityRects {
                self.geometry.set(self.geometry.get() + 1);
                assert!(input.history.len() <= 2);
                TilingPriorityGeometryEngine.ComputePriorityRects(input)
            }
        }
        impl ITileStoreEngine for TilePolicy {
            fn CreateStore(&self, _: TileManagerId) -> Box<dyn ITileStore> {
                self.0.stores.set(self.0.stores.get() + 1);
                Box::new(OrderedTiles {
                    calls: self.0.clone(),
                    entries: Default::default(),
                })
            }
        }
        impl ITileStore for OrderedTiles {
            fn Get(&self, id: TileKey) -> Option<TileId> {
                self.calls.lookups.set(self.calls.lookups.get() + 1);
                self.entries.get(&id).copied()
            }
            fn Insert(&mut self, tile: TileId) -> Option<TileId> {
                let previous = self.entries.insert(tile.id, tile);
                if previous.is_none() {
                    self.calls.inserted.set(self.calls.inserted.get() + 1);
                }
                previous
            }
            fn Remove(&mut self, id: TileKey) -> Option<TileId> {
                self.calls.removed.set(self.calls.removed.get() + 1);
                self.entries.remove(&id)
            }
            fn len(&self) -> usize {
                self.entries.len()
            }
            fn ForEach(&self, visit: &mut dyn FnMut(TileId)) {
                self.entries.values().copied().for_each(visit);
            }
        }

        impl ITilePriorityEngine for TilePolicy {
            fn BuildRasterQueue(
                &self,
                context: TilePriorityContext<'_>,
                priority: TreePriority,
                kind: RasterQueueType,
            ) -> Box<dyn RasterTilePriorityQueue> {
                self.0.queues.set(self.0.queues.get() + 1);
                TilePriorityEngine.BuildRasterQueue(context, priority, kind)
            }
            fn BuildEvictionQueue(&self, context: TilePriorityContext<'_>) -> Box<EvictionTilePriorityQueue> {
                TilePriorityEngine.BuildEvictionQueue(context)
            }
        }
        impl ITileAssignmentEngine for TilePolicy {
            fn AssignTileWork(
                &self,
                queue: &mut TileAssignmentContext<'_, '_>,
                config: TileAssignmentConfig,
            ) -> TileAssignmentOutcome {
                self.0.assignments.set(self.0.assignments.get() + 1);
                TileAssignmentEngine.AssignTileWork(queue, config)
            }
        }
        impl ITileTaskEngine for TilePolicy {
            fn ScheduleRasterTasks(&self, tasks: TileRasterTasks<'_>) -> ScheduledRasterTasks {
                self.0.raster.set(self.0.raster.get() + 1);
                TileTaskEngine.ScheduleRasterTasks(tasks)
            }
            fn ScheduleDecodeTasks(&self, tasks: TileDecodeTasks<'_>) -> ScheduledDecodeTasks {
                self.0.decode.set(self.0.decode.get() + 1);
                TileTaskEngine.ScheduleDecodeTasks(tasks)
            }
        }

        #[derive(Default)]
        struct SyncCalls {
            commits: Cell<u32>,
            activations: Cell<u32>,
            pending: Cell<bool>,
        }

        impl ITreeSyncEngine for SyncCalls {
            fn Commit(&self, context: CommitContext) {
                self.pending.set(!context.IsActiveTree());
                TreeSyncEngine.Commit(context);
                self.commits.set(self.commits.get() + 1);
            }

            fn Activate(&self, context: ActivationContext) {
                if self.pending.replace(false) {
                    assert!(context.HasPendingTree());
                }
                TreeSyncEngine.Activate(context);
                self.activations.set(self.activations.get() + 1);
            }
        }

        #[derive(Default)]
        struct DrawCalls {
            properties: Cell<u32>,
            initial_surfaces: Cell<u32>,
            content_rects: Cell<u32>,
            surfaces: Cell<u32>,
            occlusion: Cell<u32>,
            damage: Cell<u32>,
            surface_passes: Cell<u32>,
            quad_walks: Cell<u32>,
            pruned_frames: Cell<u32>,
        }

        struct HitTests(Rc<Cell<u32>>);
        impl ICompositorHitTestingEngine for HitTests {
            fn FindLayer(
                &self,
                input: CompositorHitTestContext<'_>,
                query: LayerHitTest,
            ) -> Option<hit_testing::InputLayerId> {
                if matches!(query, LayerHitTest::Touch(_)) {
                    self.0.set(self.0.get() + 1);
                }
                CompositorHitTestingEngine.FindLayer(input, query)
            }

            fn FindScrollLayers(
                &self,
                input: CompositorHitTestContext<'_>,
                point: hit_testing::PointF,
            ) -> Vec<hit_testing::InputLayerId> {
                CompositorHitTestingEngine.FindScrollLayers(input, point)
            }

            fn FindFrameElementIdAtPoint(
                &self,
                input: CompositorHitTestContext<'_>,
                point: hit_testing::PointF,
            ) -> hit_testing::ElementId {
                CompositorHitTestingEngine.FindFrameElementIdAtPoint(input, point)
            }
        }

        struct Properties(DrawPropertiesEngine, Rc<DrawCalls>);
        impl IDrawPropertiesEngine for Properties {
            fn CalculateDrawProperties(&self, input: DrawPropertiesContext<'_, '_>) -> Vec<i32> {
                self.1.properties.set(self.1.properties.get() + 1);
                self.0.CalculateDrawProperties(input)
            }
        }

        struct SurfacePolicy(Rc<DrawCalls>);
        impl IRenderSurfaceEngine for SurfacePolicy {
            fn ComputeInitialRenderSurfaceList(
                &self,
                input: &mut RenderSurfaceContext<'_, '_>,
            ) -> InitialRenderSurfaces {
                self.0.initial_surfaces.set(self.0.initial_surfaces.get() + 1);
                assert_eq!(self.0.initial_surfaces.get(), self.0.properties.get());
                RenderSurfaceEngine.ComputeInitialRenderSurfaceList(input)
            }

            fn ComputeSurfaceContentRects(
                &self,
                input: &mut RenderSurfaceContext<'_, '_>,
                initial: &InitialRenderSurfaces,
            ) {
                self.0.content_rects.set(self.0.content_rects.get() + 1);
                assert_eq!(self.0.content_rects.get(), self.0.initial_surfaces.get());
                assert_eq!(initial.surfaces().first(), Some(&input.root_surface_id()));
                RenderSurfaceEngine.ComputeSurfaceContentRects(input, initial);
            }

            fn PlanRenderSurfacePruning(
                &self,
                candidates: &[drawing::RenderSurfacePruneCandidate],
            ) -> drawing::RenderSurfacePrunePlan {
                self.0.surfaces.set(self.0.surfaces.get() + 1);
                assert_eq!(self.0.surfaces.get(), self.0.content_rects.get());
                RenderSurfaceEngine.PlanRenderSurfacePruning(candidates)
            }

            fn PlanLayerContributorPruning(
                &self,
                removed: &[i32],
                candidates: &[drawing::LayerContributorCandidate],
            ) -> drawing::LayerContributorPrunePlan {
                RenderSurfaceEngine.PlanLayerContributorPruning(removed, candidates)
            }
        }

        struct OcclusionWalk(Rc<DrawCalls>);
        impl IOcclusionEngine for OcclusionWalk {
            fn ComputeOcclusion(&self, input: OcclusionContext<'_>) -> drawing::ScreenRegion {
                self.0.occlusion.set(self.0.occlusion.get() + 1);
                assert_eq!(self.0.occlusion.get(), self.0.surfaces.get());
                OcclusionEngine.ComputeOcclusion(input)
            }
        }

        struct Damage(Rc<DrawCalls>);
        impl IDamageTrackingEngine for Damage {
            fn UpdateDamageTracking(&self, input: &DamageTrackingContext<'_>) {
                self.0.damage.set(self.0.damage.get() + 1);
                DamageTrackingEngine.UpdateDamageTracking(input);
            }
        }

        struct Prepare(DrawEngine, Rc<Cell<u32>>);
        impl IDrawEngine for Prepare {
            fn tree_engines(&self) -> Rc<TreeDrawEngines> {
                self.0.tree_engines()
            }

            fn PrepareToDraw(&self, context: DrawContext<'_, '_>, expected: bool) -> DrawResult {
                self.1.set(self.1.get() + 1);
                self.0.PrepareToDraw(context, expected)
            }
        }

        struct PassStage(Rc<DrawCalls>);

        impl ISurfacePassEngine for PassStage {
            fn BuildRenderSurfacePasses(
                &self,
                input: &mut SurfacePassContext<'_, '_>,
            ) -> passes::SurfacePassResult {
                let result = SurfacePassEngine.BuildRenderSurfacePasses(input);
                assert_eq!(result.surfaces_visited, input.render_surface_count());
                assert!(result.bounded_passes > 0);
                self.0.surface_passes.set(self.0.surface_passes.get() + 1);
                result
            }
        }

        impl IQuadEngine for PassStage {
            fn AppendRenderPassQuads(
                &self,
                input: &mut QuadContext<'_, '_>,
                options: passes::QuadOptions,
            ) -> passes::QuadResult {
                assert_eq!(self.0.surface_passes.get(), self.0.quad_walks.get() + 1);
                let result = QuadEngine.AppendRenderPassQuads(input, options);
                assert!(input.current_entry().is_none());
                self.0.quad_walks.set(self.0.quad_walks.get() + 1);
                result
            }
        }

        impl IRenderPassPruningEngine for PassStage {
            fn RemoveUnreachableRenderPasses(
                &self,
                input: &mut RenderPassPruningContext<'_>,
            ) -> passes::RenderPassPruningStats {
                assert_eq!(self.0.quad_walks.get(), self.0.pruned_frames.get() + 1);
                let root = input.pass_id(input.pass_count() - 1);
                let stats = RenderPassPruningEngine.RemoveUnreachableRenderPasses(input);
                assert_eq!(input.pass_id(input.pass_count() - 1), root);
                self.0.pruned_frames.set(self.0.pruned_frames.get() + 1);
                stats
            }
        }

        struct Passes(RenderPassEngine, Rc<Cell<u32>>);
        impl IRenderPassEngine for Passes {
            fn CalculateRenderPasses(
                &self,
                context: &mut RenderPassContext<'_, '_>,
                expected: bool,
            ) -> DrawResult {
                self.1.set(self.1.get() + 1);
                self.0.CalculateRenderPasses(context, expected)
            }
        }

        struct Generate {
            draws: Rc<Cell<u32>>,
            generated: Rc<Cell<u32>>,
        }
        impl IFrameEngine for Generate {
            fn DrawLayers(&self, context: FrameSubmissionContext<'_, '_>) -> Option<SubmitInfo> {
                self.draws.set(self.draws.get() + 1);
                let damaged = context.has_damage();
                let before = self.generated.get();
                let result = context.Submit();
                assert_eq!(self.generated.get() - before, u32::from(damaged));
                assert_eq!(result.is_some(), damaged);
                result
            }

            fn GenerateCompositorFrame(&self, context: FrameContext<'_, '_>) -> CompositorFrame {
                self.generated.set(self.generated.get() + 1);
                let frame = FrameEngine.GenerateCompositorFrame(context);
                assert!(!frame.render_pass_list.is_empty());
                frame
            }
        }

        struct Draws(crate::DisplayRenderer, Rc<Cell<u32>>);
        impl renderer::IRendererEngine<PixelTarget> for Draws {
            fn Render(
                &mut self,
                input: &mut viz::adapter::VizOutput,
                target: PixelTarget,
            ) -> io::Result<(renderer::RenderUpdate, PixelTarget)> {
                self.1.set(self.1.get() + 1);
                self.0.Render(input, target)
            }
        }
        use crate::compositing::assembly::{
            HostEngines, ILayerTreeHostEngine, ILayerTreeHostImpl, IProxyImpl,
            LayerTreeHostEngine, LayerTreeHostInit, SchedulerSettings,
        };

        struct ObservedHost {
            with_input: bool,
            scheduler: Rc<dyn ISchedulerEngine>,
            tree: Option<Rc<TreeDrawEngines>>,
        }
        impl ILayerTreeHostEngine for ObservedHost {
            fn CreateLayerTreeHostImpl(
                &mut self,
                init: LayerTreeHostInit,
            ) -> Result<Box<dyn ILayerTreeHostImpl>, (CompositorError, HostEngines)> {
                let Some(tree) = &self.tree else {
                    self.tree = Some(init.host_engines.draw.clone());
                    return Err((CompositorError::NotReady { stage: "rejected host" }, init.host_engines));
                };
                assert!(Rc::ptr_eq(tree, &init.host_engines.draw));
                Ok(Box::new(ObservedBinding {
                    host: LayerTreeHostEngine.CreateLayerTreeHostImpl(init)?,
                    scheduler: self.scheduler.clone(),
                    with_input: self.with_input,
                    bound: false,
                }))
            }
        }
        struct ObservedBinding {
            host: Box<dyn ILayerTreeHostImpl>,
            scheduler: Rc<dyn ISchedulerEngine>,
            with_input: bool,
            bound: bool,
        }
        impl ILayerTreeHostImpl for ObservedBinding {
            fn BindInput(&mut self, input: &mut dyn ICompositorInputEngine) {
                assert!(!self.bound);
                self.host.BindInput(input);
                self.bound = true;
            }

            fn ToSchedulerSettings(&self) -> SchedulerSettings {
                assert_eq!(self.bound, self.with_input);
                self.host.ToSchedulerSettings()
            }

            fn CreateScheduler(
                self: Box<Self>,
                engine: Rc<dyn ISchedulerEngine>,
                settings: &SchedulerSettings,
            ) -> Box<dyn IProxyImpl> {
                assert!(settings.main_frame_before_commit_enabled);
                assert!(Rc::ptr_eq(&self.scheduler, &engine));
                self.host.CreateScheduler(engine, settings)
            }
        }

        use crate::layerization::{
            ILayerizationEngine, IPaintArtifactCompositor, IPaintArtifactCompositorEngine,
            LayerContext, LayerRef, LayerizationContext, LayerizationEngine, LayerizationResult,
            MainLayerTreeHostEngine, MainPaintEngine, PaintArtifact, PaintArtifactCompositorEngine,
            PaintArtifactCompositorInit, PaintArtifactMutation, PaintArtifactUpdate,
            PropertyTreeEngine,
        };

        #[derive(Default)]
        struct PaintCalls {
            layerizations: Cell<u32>,
            property_updates: Cell<u32>,
            layer_selections: Cell<u32>,
            rect_collections: Cell<u32>,
            root_requests: Cell<u32>,
            updates: Cell<u32>,
            offsets: Cell<u32>,
            destroyed: Cell<bool>,
        }

        use crate::layerization as main;
        impl main::ILayerUpdateEngine for PaintCalls {
            fn UpdatePropertyTrees(
                &self,
                trees: &mut main::MainPropertyTrees,
                viewport: &main::ViewportPropertyIds,
                features: &dyn main::PropertyTreeFeatures,
            ) {
                self.property_updates.set(self.property_updates.get() + 1);
                main::LayerUpdateEngine.UpdatePropertyTrees(trees, viewport, features);
            }

            fn FindLayersThatNeedUpdates(
                &self,
                root: main::LayerBorrow,
                host: main::MainLayerHostId,
                context: &LayerContext<'_>,
            ) -> Vec<i32> {
                assert_eq!(self.property_updates.get(), self.layer_selections.get() + 1);
                self.layer_selections.set(self.layer_selections.get() + 1);
                main::LayerUpdateEngine.FindLayersThatNeedUpdates(root, host, context)
            }
        }
        impl main::ICommitPreparationEngine for PaintCalls {
            fn CollectLayerUpdateRects(
                &self,
                root: main::LayerBorrow,
                context: &mut LayerContext<'_>,
            ) -> Vec<(i32, main::LayerUpdateRect)> {
                self.rect_collections.set(self.rect_collections.get() + 1);
                main::CommitPreparationEngine.CollectLayerUpdateRects(root, context)
            }
        }

        struct ObserveLayers(Rc<PaintCalls>, LayerizationEngine);
        impl ILayerizationEngine for ObserveLayers {
            fn Layerize(&self, context: LayerizationContext<'_>) -> LayerizationResult {
                self.0.layerizations.set(self.0.layerizations.get() + 1);
                self.1.Layerize(context)
            }
        }

        struct ObservePaint(Rc<PaintCalls>);
        impl IPaintArtifactCompositorEngine for ObservePaint {
            fn CreateCompositor(
                &mut self,
                init: PaintArtifactCompositorInit<'_>,
            ) -> Box<dyn IPaintArtifactCompositor> {
                let layerization = ObserveLayers(self.0.clone(), LayerizationEngine::default());
                let inner = PaintArtifactCompositorEngine::new(
                    Rc::new(layerization),
                    Rc::new(PropertyTreeEngine::default()),
                )
                .CreateCompositor(init);
                assert!(inner.RootLayer().unwrap().host_id().is_none());
                Box::new(ObservedPaint {
                    inner,
                    calls: self.0.clone(),
                    previous: None,
                })
            }
        }

        struct ObservedPaint {
            inner: Box<dyn IPaintArtifactCompositor>,
            calls: Rc<PaintCalls>,
            previous: Option<std::sync::Weak<PaintArtifact>>,
        }
        impl IPaintArtifactCompositor for ObservedPaint {
            fn RootLayer(&self) -> Option<&LayerRef> {
                self.calls
                    .root_requests
                    .set(self.calls.root_requests.get() + 1);
                self.inner.RootLayer()
            }

            fn Apply(
                &mut self,
                mutation: PaintArtifactMutation<'_>,
                layer: LayerContext<'_>,
            ) -> bool {
                if matches!(mutation, PaintArtifactMutation::DirectlySetScrollOffset(..)) {
                    self.calls.offsets.set(self.calls.offsets.get() + 1);
                }
                self.inner.Apply(mutation, layer)
            }

            fn Update(
                &mut self,
                update: PaintArtifactUpdate<'_>,
                layer: LayerContext<'_>,
            ) -> Result<
                layerize::mutation::LayerizeUpdateResult,
                layerize::commit::layerize_error::LayerizeError,
            > {
                assert!(self.inner.RootLayer().unwrap().host_id().is_some());
                match (&self.previous, update.previous) {
                    (None, None) => {}
                    (Some(old), Some(artifact)) => {
                        assert!(Arc::ptr_eq(&old.upgrade().unwrap(), artifact))
                    }
                    _ => panic!("PAC received a different previous artifact"),
                }
                let next = Arc::downgrade(update.input.artifact());
                let result = self.inner.Update(update, layer)?;
                self.previous = Some(next);
                self.calls.updates.set(self.calls.updates.get() + 1);
                Ok(result)
            }

            fn Destroy(self: Box<Self>, layer: LayerContext<'_>) {
                assert!(self.inner.RootLayer().unwrap().host_id().is_some());
                self.inner.Destroy(layer);
                assert!(!self.calls.destroyed.replace(true));
            }
        }

        use crate::raster_engines as raster;
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        struct ObservedRaster {
            inner: Arc<dyn crate::IRasterEngine>,
            tiles: Arc<AtomicUsize>,
        }
        impl crate::IRasterEngine for ObservedRaster {
            fn Raster<'a>(
                &self,
                request: crate::RasterRequest<'a, '_>,
            ) -> std::io::Result<crate::RasterOutput<'a>> {
                if matches!(&request, crate::RasterRequest::Tile { .. }) {
                    self.tiles.fetch_add(1, Relaxed);
                }
                self.inner.Raster(request)
            }
            fn Query(&self) -> &dyn crate::RasterQueries {
                self.inner.Query()
            }
            fn CreateImmutableVideoTransferableResource(
                &self,
                frame: &image_resource::VideoFrameResource,
            ) -> std::io::Result<viz_common::transferable_resource::RasterTransferableResource> {
                self.inner.CreateImmutableVideoTransferableResource(frame)
            }
        }
        struct ObservedDrag<T>(T, Arc<AtomicUsize>);
        impl raster::ILinkDragEngine for ObservedDrag<raster::LinkDragEngine> {
            fn Draw(
                &self,
                target: raster::DragTarget<'_>,
                size: (i32, i32),
                scale: f32,
                text: &raster::DragText,
            ) -> std::io::Result<()> {
                self.0.Draw(target, size, scale, text)?;
                self.1.fetch_add(1, Relaxed);
                Ok(())
            }
        }
        impl raster::IRecordDragEngine for ObservedDrag<raster::RecordDragEngine> {
            fn Draw(
                &self,
                target: raster::DragTarget<'_>,
                record: &raster::DragRecord,
                offset: (f64, f64),
                scale: f32,
                snapshots: &raster::DragSnapshots,
            ) -> std::io::Result<()> {
                self.0.Draw(target, record, offset, scale, snapshots)?;
                self.1.fetch_add(1, Relaxed);
                Ok(())
            }
        }
        struct Lists(Arc<AtomicUsize>);
        impl raster::IDisplayListEngine for Lists {
            fn Raster(
                &self,
                list: &raster::ContentDisplayItemList,
                canvas: &mut dyn raster::CpuPaintCanvas,
                params: &mut raster::RasterPlaybackParams<'_>,
                repeat: i32,
            ) -> std::io::Result<()> {
                raster::DisplayListEngine.Raster(list, canvas, params, repeat)?;
                self.0.fetch_add(1, Relaxed);
                Ok(())
            }
        }
        for with_input in [false, true] {
            let context = crate::BrowserContext::with_script_provider(None);
            let mut display = crate::DisplayEngines::new(context.options.fonts.render);
            let draws = Rc::new(Cell::new(0));
            display.renderer = Box::new(Draws(display.renderer, draws.clone()));
            let paint_calls = Rc::new(PaintCalls::default());
            let layerize: Rc<RefCell<dyn crate::ILayerizeEngine>> =
                Rc::new(RefCell::new(crate::LayerizeEngine::new(
                    Rc::new(MainPaintEngine::default()),
                    Box::new(MainLayerTreeHostEngine::new(
                        paint_calls.clone(),
                        paint_calls.clone(),
                    )),
                    Box::new(ObservePaint(paint_calls.clone())),
                )));
            let playback = Arc::new(AtomicUsize::new(0));
            let fonts = raster::ReplayFonts::new(context.options.fonts.render);
            let replay = Arc::new(raster::PaintReplayEngine::new(
                64 * 1024 * 1024,
                fonts.clone(),
                Box::new(raster::RasterSourceEngine::default()),
                Box::new(Lists(playback.clone())),
            ));
            let links = Arc::new(AtomicUsize::new(0));
            let records = Arc::new(AtomicUsize::new(0));
            let components = crate::RasterComponents {
                playback: replay,
                drag: Arc::new(raster::DragReplayEngine::new(
                    Box::new(ObservedDrag(raster::LinkDragEngine::new(fonts.clone()), links.clone())),
                    Box::new(ObservedDrag(raster::RecordDragEngine::new(fonts), records.clone())),
                    Arc::new(raster::ImageDragEngine),
                )),
                scaler: Arc::new(raster::ImageScalerEngine),
                surfaces: Box::new(raster::UiSurfaceEngine),
            };
            let playback_count = || playback.load(Relaxed);
            let tile_draws = Arc::new(AtomicUsize::new(0));
            let raster: Arc<dyn crate::IRasterEngine> = Arc::new(ObservedRaster {
                inner: crate::NewPageRasterEngine(components, Default::default()),
                tiles: tile_draws.clone(),
            });
            let starts = Rc::new(Cell::new(0));
            let frames = Rc::new(Cell::new(0));
            let scheduling = Rc::new(Scheduling::default());
            let sync = Rc::new(SyncCalls::default());
            let tiles = Rc::new(TileCalls::default());
            let tilings = Rc::new(Tilings(
                PictureLayerTilingEngine::new(
                    tiles.clone(),
                    tiles.clone(),
                    tiles.clone(),
                    tiles.clone(),
                    tiles.clone(),
                    tiles.clone(),
                ),
                tiles.clone(),
            ));
            let tile_engine = TileEngine::new(
                Rc::new(PictureLayerEngines::new(
                    Box::new(PictureSets(
                        PictureLayerTilingSetEngine::new(tilings, tiles.clone()),
                        tiles.clone(),
                    )),
                    Box::new(TilePolicy(tiles.clone())),
                    Box::new(TilePolicy(tiles.clone())),
                )),
                Box::new(TilePolicy(tiles.clone())),
                Box::new(TilePolicy(tiles.clone())),
                Box::new(TilePolicy(tiles.clone())),
                Box::new(TilePolicy(tiles.clone())),
                Box::new(TilePolicy(tiles.clone())),
            );
            let preparations = Rc::new(Cell::new(0));
            let passes = Rc::new(Cell::new(0));
            let frame_draws = Rc::new(Cell::new(0));
            let generated = Rc::new(Cell::new(0));
            let calls = Rc::new(DrawCalls::default());
            let properties = DrawPropertiesEngine::new(Box::new(SurfacePolicy(calls.clone())));
            let render_passes = RenderPassEngine::new(
                Box::new(PassStage(calls.clone())),
                Box::new(PassStage(calls.clone())),
                Box::new(PassStage(calls.clone())),
            );
            let draw = DrawEngine::new(
                Rc::new(TreeDrawEngines::new(
                    Box::new(Properties(properties, calls.clone())),
                    Box::new(OcclusionWalk(calls.clone())),
                    Box::new(Damage(calls.clone())),
                )),
                Box::new(Passes(render_passes, passes.clone())),
            );
            let hits = Rc::new(Cell::new(0));
            let input = with_input.then(|| {
                Box::new(CompositorInputEngine::new(Rc::new(HitTests(hits.clone()))))
                    as Box<dyn ICompositorInputEngine>
            });
            let presentation = crate::SynchronousEngines {
                compositor: Box::new(ObservedImpl {
                    with_input,
                    native: crate::ImplCompositorEngine::new(
                        scheduling.clone(),
                        sync.clone(),
                        input,
                        None,
                        None,
                        None,
                        None,
                        Box::new(crate::compositing::ViewportEngine::default()),
                        None,
                        tiles.clone(),
                        tiles.clone(),
                        tiles.clone(),
                        tiles.clone(),
                        Rc::new(Tiles(tile_engine, tiles.clone())),
                        Rc::new(Prepare(draw, preparations.clone())),
                        Rc::new(Generate {
                            draws: frame_draws.clone(),
                            generated: generated.clone(),
                        }),
                        Box::new(ObservedHost {
                            with_input,
                            scheduler: scheduling.clone(),
                            tree: None,
                        }),
                    ),
                    raster: raster.clone(),
                    starts: starts.clone(),
                    frames: frames.clone(),
                }),
                display,
            };
            let components = crate::StyleComponents::default();
            let rendering = crate::PageRendering::new(
                crate::DocumentEngines::default_in(&context.memory_allocator, components.clone()),
                std::rc::Rc::new(crate::DocumentParserEngine::default()),
                crate::page_resource_fetch_engine(),
                crate::page_decode_engine(Default::default()),
                None,
                None,
                Some(crate::default_page_paint(&context.memory_allocator, components)),
                Some(Box::new(crate::MainCompositor::new(
                    layerize.clone(), raster.clone(),
                ))),
                None,
                None,
            ).with_synchronous_engines(presentation);
            let mut page = Page::new(PageConfig::new(&context, 96., 64., rendering)).unwrap();
            // Selecting an external window must leave the supplied engines available.
            assert_eq!(
                page.SetExternalCompositor(true).unwrap_err().kind(),
                std::io::ErrorKind::InvalidInput,
            );
            let mut pixels = vec![0; 96 * 64];
            for (color, expected) in [("red", 0xff0000ff), ("blue", 0xffff0000)] {
                let before = draws.get();
                let before_frames = frames.get();
                let before_hits = hits.get();
                let before_generation = generated.get();
                let before_paint = paint_calls.updates.get();
                let before_selection = paint_calls.layer_selections.get();
                let before_rects = paint_calls.rect_collections.get();
                let before_passes = passes.get();
                let before_pruning = calls.pruned_frames.get();
                let before_properties = calls.properties.get();
                let before_damage = calls.damage.get();
                let before_actions = scheduling.actions.get();
                let before_subscriptions = scheduling.subscriptions.get();
                let before_deadlines = scheduling.deadlines.get();
                let before_commits = sync.commits.get();
                let before_prepare = tiles.prepares.get();
                let before_draw = tiles.draws.get();
                let before_raster = tiles.raster.get();
                let before_draws = tile_draws.load(Relaxed);
                let before_playback = playback_count();
                let before_activations = sync.activations.get();
                page.ParseDocumentSource(&format!(
                    "<!doctype html><body style='margin:0;background:{color}'>\
                     <div style='margin:12px;width:24px;height:24px;border-radius:6px;background:white'></div>"
                ))
                .unwrap();
                page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96)
                    .unwrap();
                assert_eq!(pixels[0], expected);
                assert!(draws.get() > before);
                assert_eq!(starts.get(), 1);
                assert!(frames.get() > before_frames);
                assert_eq!(hits.get() > before_hits, with_input);
                assert!(scheduling.actions.get() > before_actions);
                assert!(scheduling.subscriptions.get() > before_subscriptions);
                assert!(scheduling.deadlines.get() > before_deadlines);
                assert!(sync.commits.get() > before_commits);
                // The rejected host created no manager. The first successful
                // attachment released its manager before this one went live.
                // Further commits must reuse the second host's manager.
                assert_eq!(tiles.managers.get(), 2);
                assert_eq!(tiles.destroyed.get(), 1);
                assert_eq!(tiles.stores.get(), tiles.managers.get());
                assert!(tiles.sets.get() > 0);
                assert!(tiles.tilings.get() > 0);
                assert!(tiles.scales.get() > 0);
                assert!(tiles.sizes.get() > 0);
                assert!(tiles.activation_checks.get() > 0);
                assert!(tiles.phase_hints.get() > 0);
                assert!(tiles.ranked.get() >= tiles.phase_hints.get());
                assert_eq!(tiles.image_only_checks.get(), tiles.ranked.get());
                assert!(tiles.checker_checks.get() >= tiles.ranked.get());
                assert!(tiles.draw_checks.get() > 0);
                assert!(tiles.occlusion_checks.get() > 0);
                assert!(tiles.local_occlusion_checks.get() >= tiles.occlusion_checks.get());
                assert!(tiles.geometry.get() > 0);
                assert!(tiles.live_rects.get() >= tiles.geometry.get());
                assert_eq!(tiles.controllers.get(), tiles.managers.get());
                assert!(tiles.requests.borrow().as_ref().unwrap().upgrade().is_some());
                assert!(tiles.inserted.get() > 0);
                assert!(tiles.lookups.get() > 0);
                assert!(tiles.bindings.get() > 0);
                assert_eq!(tiles.pools.get(), tiles.bindings.get());
                assert_eq!(tiles.buffers.get(), tiles.bindings.get());
                assert!(tiles.pool_services.borrow().as_ref().unwrap().upgrade().is_some());
                assert_eq!(tiles.caches.get(), tiles.bindings.get());
                assert!(tiles.cache.borrow().as_ref().unwrap().upgrade().is_some());
                assert_eq!(tiles.schedules.get(), tiles.prepares.get());
                assert!(tiles.prepares.get() > before_prepare);
                assert!(tiles.draws.get() > before_draw);
                assert!(tiles.raster.get() > before_raster);
                assert!(tile_draws.load(Relaxed) > before_draws);
                assert!(playback_count() > before_playback);
                assert_eq!(tiles.decode.get(), tiles.raster.get());
                assert!(tiles.queues.get() >= tiles.assignments.get());
                assert!(tiles.assignments.get() >= tiles.raster.get());
                assert!(sync.activations.get() > before_activations);
                assert!(generated.get() > before_generation);
                assert!(passes.get() > before_passes);
                assert!(calls.pruned_frames.get() > before_pruning);
                assert_eq!(calls.pruned_frames.get(), calls.surface_passes.get());
                assert!(calls.surface_passes.get() <= passes.get());
                assert!(calls.properties.get() > before_properties);
                assert_eq!(calls.occlusion.get(), calls.properties.get());
                assert!(calls.damage.get() > before_damage);
                assert_eq!(passes.get(), preparations.get());
                assert!(generated.get() <= frame_draws.get());
                assert!(frame_draws.get() <= passes.get());
                assert!(layerize.borrow().Query().HasResidentPaintArtifact());
                assert!(paint_calls.updates.get() > before_paint);
                assert!(paint_calls.layer_selections.get() > before_selection);
                assert!(paint_calls.rect_collections.get() > before_rects);
                assert!(Arc::ptr_eq(&raster, &page.state.widget.RasterEngine().unwrap()));
                assert!(Arc::ptr_eq(&raster, &page.image_bitmaps.engine()));

                // Identical recording and viewport reuse the committed frame.
                // Explicit invalidation must still force a fresh commit.
                let committed = sync.commits.get();
                page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96).unwrap();
                assert_eq!(sync.commits.get(), committed);
                page.state.widget.InvalidatePreparedArtifact();
                page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96).unwrap();
                assert!(sync.commits.get() > committed);
                assert_eq!(pixels[0], expected);
            }
            // A new document can replace every layer. Repaint a retained
            // layer so that the pending resolution has an active twin.
            let square = {
                let owner = page.Document();
                let doc = owner.GetDocument();
                doc.Node(doc.Node(doc.BodyElement().unwrap()).Children()[0]).Id()
            };
            let before = tiles.reuse_checks.get();
            let before_playback = playback_count();
            let before_paint = paint_calls.updates.get();
            assert_eq!(pixels[24 * 96 + 24], 0xffffffff);
            page.ApplyDOMMutation(dom::dom_mutation::DOMMutation {
                mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
                target_node_id: square,
                name: "style".into(),
                value: "margin:12px;width:24px;height:24px;border-radius:6px;background:lime".into(),
                ..Default::default()
            })
            .unwrap();
            page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96)
                .unwrap();
            assert_eq!(pixels[24 * 96 + 24], 0xff00ff00);
            assert_eq!(pixels[0], 0xffff0000);
            assert!(tiles.invalidations.get() > 0);
            assert!(tiles.reuse_checks.get() > before);
            assert!(playback_count() > before_playback);
            assert!(paint_calls.updates.get() > before_paint);
            let offsets = paint_calls.offsets.get();
            layerize.borrow_mut().Apply(
                layerize::mutation::LayerizeMutation::DirectlySetScrollOffset {
                    element: layerize::commit::input_types::ElementId::new(0x1234),
                    offset: Default::default(),
                },
            );
            assert_eq!(paint_calls.offsets.get(), offsets + 1);
            assert!(paint_calls.layerizations.get() > 0);

            // The same widget supplies both drag receivers after navigation and repaint.
            use interaction::embedder::frame::{DragImageRequest, DragImageResult};
            let host = crate::page::frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
            let drag_image = |request| match host.host.PaintDragImage(host.frame, request).unwrap() {
                DragImageResult::Image(Some(image)) => image,
                result => panic!("missing drag image: {result:?}"),
            };
            let link = drag_image(DragImageRequest::Link {
                url: "https://example.test/".into(),
                label: "Example".encode_utf16().collect(),
            });
            assert!(link.rgba8.chunks_exact(4).any(|p| p == [140, 140, 140, 255]));
            assert_eq!((links.load(Relaxed), records.load(Relaxed)), (1, 0));
            let node = drag_image(DragImageRequest::Node(square));
            assert_eq!((links.load(Relaxed), records.load(Relaxed)), (1, 1));
            let center = node.row_bytes * (node.height as usize / 2) + (node.width as usize / 2) * 4;
            assert_eq!(&node.rgba8[center..center + 4], &[0, 255, 0, 255]);
            assert!(!paint_calls.destroyed.get());
            drop(page);
            drop(raster);
            assert_eq!(Arc::strong_count(&playback), 1);
            assert_eq!(Arc::strong_count(&links), 1);
            assert_eq!(Arc::strong_count(&records), 1);
            assert!(paint_calls.destroyed.get());
            assert_eq!(paint_calls.root_requests.get(), 1);
            assert_eq!(tiles.destroyed.get(), tiles.managers.get());
            assert!(tiles.shared_images.borrow().as_ref().unwrap().upgrade().is_none());
            assert!(tiles.requests.borrow().as_ref().unwrap().upgrade().is_none());
            assert_eq!(tiles.removed.get(), tiles.inserted.get());
            assert!(tiles.pool_services.borrow().as_ref().unwrap().upgrade().is_none());
            assert!(tiles.cache.borrow().as_ref().unwrap().upgrade().is_none());
        }
    }
}
