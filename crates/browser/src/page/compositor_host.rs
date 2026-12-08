//! The Page's external-compositor entry points the embedding drives.
use super::*;

/// External-compositor entry points.
impl Page {
    /// Select the native Page runtime's impl-executor compositor. The runtime
    /// routes compositor disposition back through the same InputEvent, while
    /// direct embedders continue using Page's inline PaintInto pipeline.
    pub(crate) fn SetExternalCompositor(&mut self, external: bool) {
        // Media: webmediaplayer_impl.cc / video_frame_submitter.cc select the
        // embedder-owned Viz boundary before this producer creates cc state.
        assert!(
            !self.state.HasMainCompositor()
                && self.state.synchronous_presenter.borrow().is_none()
                && self.state.outbound_child_frames.borrow().is_empty()
                && self.state.video_surfaces.borrow().is_empty(),
            "presentation ownership must be selected before compositor initialization"
        );
        self.state.external_presentation.set(external);
        self.external_compositor = external;
    }

    /// Creates the Page's main compositor half on this (document) thread and
    /// starts its impl half on the compositor thread through `to_impl`
    /// (ProxyMain::Start, proxy_main.cc:898-914: posts Initialize with the
    /// ProxyImpl construction values and waits for it).
    pub fn StartExternalCompositor(
        &mut self,
        width: u32,
        height: u32,
        scale: f64,
        to_impl: MainToImplQueue,
        compositor_task_runner: CompositorTaskRunner,
        compositor_input_blocking_task_runner: CompositorInputBlockingTaskRunner,
    ) -> io::Result<()> {
        assert!(self.external_compositor && self.state.external_presentation.get());
        assert!(
            !compositor_task_runner.IsInProcess()
                && !compositor_input_blocking_task_runner.IsInProcess(),
            "the embedding posts to its compositor thread"
        );
        *self.state.compositor_input_blocking_task_runner.borrow_mut() =
            Some(compositor_input_blocking_task_runner);
        // WidgetInputHandlerManager posts each main-thread acknowledgement
        // from the event's callback (DidHandleInputEventSentToMain,
        // widget_input_handler_manager.cc:1171-1230).
        let acks = compositor_task_runner.clone();
        self.MainThreadEventQueue()
            .SetDidHandleInputEventSentToMain(Arc::new(move |ack| {
                PostMainThreadEventAck(&acks, ack)
            }));
        let in_process = std::mem::replace(
            &mut *self.state.compositor_task_runner.borrow_mut(),
            compositor_task_runner,
        );
        while let Some(task) = in_process.TakeTask() {
            self.state.PostCompositorTask(task);
        }
        let viewport = main_compositor::InitialCompositorViewport(width, height, scale)?;
        let init = self
            .state
            .CreateMainCompositor(self.state.CompositorConfig(viewport), to_impl)?;
        self.state.StartMainCompositor(Some(init));
        self.state.SetMainCompositorViewport(viewport)
    }

    /// ProxyMain::SetNeedsAnimate (Blink's ChromeClient::ScheduleAnimation
    /// -> LayerTreeHost::SetNeedsAnimate).
    pub fn SetNeedsCompositorAnimate(&self) {
        self.state.SetNeedsMainCompositorAnimate();
    }

    /// The Send + Sync ProxyMain request side, for the embedding's frame
    /// source (ScheduleAnimation from any document task).
    pub fn CompositorAnimateRequests(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        let requests = self.state.MainCompositorRequests()?;
        Some(Arc::new(move || requests.SetNeedsAnimate(false)))
    }

    /// ProxyMain::BeginMainFrame of the external runtime, one synchronous
    /// call (proxy_main.cc:174-580): the impl deltas and mutator events are
    /// applied, `before_lifecycle` and the Page lifecycle run, the resulting
    /// PaintArtifact is pushed (LocalFrameView::PushPaintArtifactToCompositor)
    /// at `width`x`height`@`scale`, and the commit or abort is posted to
    /// the impl thread.
    pub fn RunExternalBeginMainFrame(
        &mut self,
        state: Box<main_compositor::BeginMainFrameState>,
        args: foundation::begin_frame::BeginFrameArgs,
        width: u32,
        height: u32,
        scale: f64,
        before_lifecycle: &mut dyn FnMut(&mut Page),
    ) -> io::Result<MainFrameResult> {
        // The Page outlives a document replacement inside the lifecycle.
        let main = self.state.clone();
        if !main.HasMainCompositor() {
            return Err(io::Error::other("external compositor is not started"));
        }
        let mut failure = None;
        let result = main.BeginMainCompositorFrame(state, &mut |effects| {
            let lifecycle = (|| -> io::Result<()> {
                {
                    let _trace =
                        browser_tracing::span("lifecycle", "Page.ApplyCompositorWheelEffects");
                    self.ApplyCompositorWheelEffects(effects)?;
                }
                {
                    let _trace = browser_tracing::span("lifecycle", "Page.BeforeLifecycle");
                    before_lifecycle(self);
                }
                self.UpdateRendering(args)?;
                // LocalFrameView::PushPaintArtifactToCompositor
                // (local_frame_view.cc:3253,3348-3351) hands
                // PaintArtifactCompositor::Update the PaintController's
                // artifact; Layerize retains that same Arc, nothing else does.
                let artifact = self.CurrentPaintArtifact().map(|artifact| Arc::clone(&artifact));
                if let Some(artifact) = artifact {
                    let _trace =
                        browser_tracing::span("lifecycle", "Page.PushPaintArtifactToCompositor");
                    main.UpdateMainCompositorPaintArtifact(&artifact, width, height, scale)?;
                }
                Ok(())
            })();
            if let Err(error) = lifecycle {
                failure = Some(error);
            }
        });
        if let Some(error) = failure {
            return Err(error);
        }
        let _trace = browser_tracing::span("lifecycle", "Page.ApplyMainCompositorEffects");
        let effects = main.TakeMainCompositorEffects();
        self.ApplyCompositorWheelEffects(effects)?;
        Ok(result)
    }

    /// The layout zoom of the artifact last pushed to the main half (the
    /// impl side's InputRouter widget scale).
    pub fn CompositorInputScale(&self) -> f64 {
        self.state.MainCompositorInputScale()
    }

    /// A ProxyImpl -> ProxyMain task other than BeginMainFrame.
    pub fn RunCompositorImplTask(&mut self, task: main_compositor::ImplToMainTask) -> io::Result<()> {
        if !self.state.HasMainCompositor() {
            return Ok(());
        }
        self.state.RunMainCompositorImplTask(task);
        let effects = self.state.TakeMainCompositorEffects();
        for effect in &effects {
            // FinishCommit's time is in the impl half's clock.
            if let CompositorMainThreadEffect::MainFrameCommitCompleted { commit_finish_time } =
                effect
            {
                if let Some(time) = self
                    .state
                    .external_compositor_clock
                    .borrow()
                    .and_then(|clock| clock.Instant(*commit_finish_time))
                {
                    self.EventTimingDidCommit(time);
                }
            }
        }
        self.ApplyCompositorWheelEffects(
            effects
                .into_iter()
                .filter(|effect| {
                    !matches!(
                        effect,
                        CompositorMainThreadEffect::MainFrameCommitCompleted { .. }
                    )
                })
                .collect(),
        )
    }

    pub fn BindExternalCompositorPresentationClock(&self, clock: PageCompositorClockMapping) {
        *self.state.external_compositor_clock.borrow_mut() = Some(clock);
    }

    pub fn NotifyPerformancePageVisibilityChanged(
        &self,
        visible: bool,
        changed_at: std::time::Instant,
    ) {
        self.state.performance_visible.set(visible);
        self.state
            .performance_visibility_changed_at
            .set(Some(changed_at));
        if !visible {
            let time = self
                .state
                .CompositorClock().InputTime(changed_at);
            self.state
                .FrameTree()
                .ForEachWindowPerformance(|performance| performance.PageHidden(time));
        }
    }

    /// Transfers delegated media frames produced while applying document
    /// resource mutations. The external runtime submits these child Surfaces
    /// immediately before the parent CompositorFrame that references them.
    pub fn TakeChildCompositorFrames(&self) -> Vec<PageChildCompositorFrame> {
        self.state.TakeChildFrames()
    }

}
