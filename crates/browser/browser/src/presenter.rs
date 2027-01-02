//! The Page's external LayerTreeFrameSink and impl compositor. A Page
//! keeps its selected engine across shutdown and reattachment. The embedding
//! supplies the task runners, the output destination and physical pulses.
use crate::page::{
    CompositorWheelResult, ImplToMainQueue, PageCompositorClockMapping, PageCompositorFrame,
    PageFramePresentationFeedback, PageReturnedResource, PresentationFeedbackDetails,
};
use compositor::{
    frame::BeginFrameId, mutation::CompositorMutation, output::CompositorOutput,
    CompositorServices, MainToImplTask, ProxyImplInit,
};
use std::{io, time::Instant};

pub enum FrameSignal {
    DidNotProduce(BeginFrameId),
    LateDeadline(BeginFrameId),
}

pub struct PageCompositor {
    engine: Box<dyn crate::IImplCompositorEngine>,
    services: CompositorServices,
    clock: PageCompositorClockMapping,
    signal: Box<dyn Fn(FrameSignal)>,
    active: bool,
    frames: Vec<PageCompositorFrame>,
    effects: Vec<compositor::output::CompositorInputEffect>,
    needs_begin_frames: bool,
    needs_poll: bool,
    awaiting_commit: bool,
    awaiting_metadata: bool,
}

impl crate::PageAssembly {
    /// Build the impl half on its own sequence, using the same selection as
    /// the main half. The document must bind this exact presentation clock.
    pub fn presenter(
        &self,
        compositor: std::sync::Arc<dyn executor::Executor>,
        raster: std::sync::Arc<dyn executor::Executor>,
        fonts: raster::FontRenderSettings,
        allocator: crate::MemoryAllocator,
        discardable_memory: Option<crate::DiscardableMemoryAllocator>,
        signal: impl Fn(FrameSignal) + 'static,
    ) -> (PageCompositor, PageCompositorClockMapping) {
        let (services, clock) = crate::page::CompositorServices(
            compositor, raster, (self.compositor.raster)(fonts, allocator), discardable_memory,
        );
        let engine = (self.compositor.compositor)();
        (PageCompositor::new(engine, services, clock, signal), clock)
    }
}

impl PageCompositor {
    pub fn new(
        engine: Box<dyn crate::IImplCompositorEngine>,
        services: CompositorServices,
        clock: PageCompositorClockMapping,
        signal: impl Fn(FrameSignal) + 'static,
    ) -> Self {
        Self {
            engine,
            services,
            clock,
            signal: Box::new(signal),
            active: false,
            frames: Vec::new(),
            effects: Vec::new(),
            needs_begin_frames: false,
            needs_poll: false,
            awaiting_commit: false,
            awaiting_metadata: false,
        }
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn needs_begin_frames(&self) -> bool {
        self.active && self.needs_begin_frames
    }

    pub fn needs_poll(&self) -> bool {
        self.active && self.needs_poll
    }

    pub fn nonblocking_touch_action_at(
        &mut self,
        x: f64,
        y: f64,
    ) -> Option<interaction::queries::TouchAction> {
        if !self.active {
            return None;
        }
        let action = self.engine.NonBlockingTouchActionAt(x, y)?;
        Some(interaction::queries::TouchAction(action.bits() as u8))
    }

    /// ProxyMain::InitializeOnImplThread (proxy_main.cc:80-89).
    pub fn initialize(
        &mut self,
        init: Box<ProxyImplInit>,
        to_main: ImplToMainQueue,
    ) -> io::Result<()> {
        assert!(!self.active);
        self.engine
            .Initialize(self.services.clone(), init, to_main)
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.active = true;
        Ok(())
    }

    pub fn stop(&mut self) {
        if self.active {
            self.active = false;
            self.engine.Shutdown();
        }
    }

    /// A synchronous draw may arrive before the new main-frame metadata.
    /// An older active-tree draw is still eligible while the commit is pending.
    pub fn main_frame_finished(&mut self) {
        self.awaiting_commit = false;
        self.awaiting_metadata = false;
    }

    pub fn take_frames(&mut self) -> Vec<PageCompositorFrame> {
        if self.awaiting_metadata {
            Vec::new()
        } else {
            std::mem::take(&mut self.frames)
        }
    }

    /// Acknowledge at the FrameSink boundary, before Viz draws. An ACK can
    /// yield another submission. The last output owns scheduling demand.
    fn accept_output(&mut self, mut output: CompositorOutput) -> io::Result<bool> {
        let mut submitted = false;
        for _ in 0..64 {
            self.needs_begin_frames = output.needs_begin_frames;
            self.effects.append(&mut output.input_effects);
            if let Some(id) = output.did_not_produce_frame {
                (self.signal)(FrameSignal::DidNotProduce(id));
            }
            let Some(frame) = output.frame else {
                self.needs_poll |= output.work_pending;
                return Ok(submitted);
            };
            if self.awaiting_commit
                && !output.main_commit_pending
                && output.frame_matches_latest_commit
            {
                self.awaiting_metadata = true;
            }
            self.frames.push(frame);
            submitted = true;
            output = self
                .engine
                .Apply(CompositorMutation::DidReceiveCompositorFrameAck)
                .map_err(|e| io::Error::other(e.to_string()))?;
        }
        Err(io::Error::other(
            "compositor output did not reach a stable frame boundary",
        ))
    }

    fn output_result(&mut self, output: CompositorOutput) -> io::Result<CompositorWheelResult> {
        let submitted = self.accept_output(output)?;
        let mut result = self.take_input_result();
        result.submitted = submitted;
        Ok(result)
    }

    /// Effects from non-input operations (redraw and resource returns)
    /// are delivered at the end of the current owner turn.
    pub fn take_input_result(&mut self) -> CompositorWheelResult {
        let mut result = CompositorWheelResult::default();
        for effect in self.effects.drain(..) {
            result.AddInputEffect(effect);
        }
        result
    }

    pub fn run_main_thread_task(
        &mut self,
        task: MainToImplTask,
    ) -> io::Result<CompositorWheelResult> {
        if !self.active {
            // Dropping a stopped proxy's task releases its completion guards.
            return Ok(CompositorWheelResult::default());
        }
        if matches!(task, MainToImplTask::NotifyReadyToCommit { .. }) {
            self.awaiting_commit = true;
        }
        let output = self
            .engine
            .RunMainThreadTask(task)
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.output_result(output)
    }

    pub fn begin_frame(
        &mut self,
        args: foundation::begin_frame::BeginFrameArgs,
        sampled_input: bool,
    ) -> io::Result<CompositorWheelResult> {
        use compositor::frame::{BeginFrameArgs, BeginFrameArgsType, BeginFrameId};
        if !self.active {
            return Ok(CompositorWheelResult::default());
        };
        let mut trace = browser_tracing::span("compositor", "PageCompositor.PhysicalBeginFrame");
        trace.set("source_id", args.source_id as f64);
        trace.set("sequence", args.sequence_number as f64);
        let interval = compositor::frame::TimeDelta::Microseconds(
            args.interval.as_micros().min(i64::MAX as u128) as i64,
        );
        let frame_id = BeginFrameId {
            source_id: args.source_id,
            sequence_number: args.sequence_number,
        };
        let output = self
            .engine
            .BeginFrame(BeginFrameArgs {
                frame_time: self.clock.TimeTicks(args.frame_time),
                deadline: self.clock.TimeTicks(args.deadline),
                interval,
                unthrottled_interval: interval,
                frame_id,
                trace_id: args.sequence_number.min(i64::MAX as u64) as i64,
                dispatch_time: self.clock.TimeTicks(Instant::now()),
                client_arrival_time: self.clock.TimeTicks(Instant::now()),
                type_: BeginFrameArgsType::NORMAL,
                ..BeginFrameArgs::default()
            })
            .map_err(|error| io::Error::other(error.to_string()))?;
        // A sampled input batch needs the active tree's response. A LATE
        // deadline leaves only a possible document update. Animation-only
        // ticks still wait for that update (e.g. requestAnimationFrame).
        if sampled_input
            && output.frame.is_none()
            && !output.work_pending
            && !output.main_commit_pending
            && self.engine.HasLateDeadline(frame_id)
        {
            (self.signal)(FrameSignal::LateDeadline(frame_id));
        }
        self.output_result(output)
    }

    /// A poll consumes the previous request. Only the output of this
    /// drain may request another turn after exhausting the budget.
    pub fn poll(&mut self) -> io::Result<CompositorWheelResult> {
        if !self.active {
            return Ok(CompositorWheelResult::default());
        }
        let output = self
            .engine
            .Poll()
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.needs_poll = false;
        self.output_result(output)
    }

    pub fn reclaim_resources(&mut self, resources: Vec<PageReturnedResource>) -> io::Result<()> {
        if self.active && !resources.is_empty() {
            let output = self
                .engine
                .Apply(CompositorMutation::ReclaimResources(resources))
                .map_err(|e| io::Error::other(e.to_string()))?;
            self.accept_output(output)?;
        }
        Ok(())
    }

    pub fn request_redraw(&mut self) -> io::Result<()> {
        let output = self.apply(CompositorMutation::SetNeedsRedraw)?;
        self.accept_output(output)?;
        Ok(())
    }

    pub fn receive_presentation_feedback(
        &mut self,
        feedback: PageFramePresentationFeedback,
    ) -> io::Result<CompositorWheelResult> {
        let Some((frame_token, details)) = PresentationFeedbackDetails(feedback, self.clock) else {
            return Ok(CompositorWheelResult::default());
        };
        let output = self.apply(CompositorMutation::DidPresentCompositorFrame {
            frame_token,
            details,
        })?;
        self.output_result(output)
    }

    pub fn input(
        &mut self,
        input: compositor::input::CompositorInput,
    ) -> io::Result<CompositorWheelResult> {
        let output = self.apply(CompositorMutation::Input(input))?;
        self.output_result(output)
    }

    fn apply(&mut self, mutation: CompositorMutation) -> io::Result<CompositorOutput> {
        if !self.active {
            return Err(io::Error::other("external Page compositor is not started"));
        }
        self.engine
            .Apply(mutation)
            .map_err(|e| io::Error::other(e.to_string()))
    }
}

impl Drop for PageCompositor {
    fn drop(&mut self) {
        self.stop();
    }
}
