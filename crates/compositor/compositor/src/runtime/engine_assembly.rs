//! Private canonical Scheduler/Host command loop. No layer/tile/job/frame plan
//! crosses the Engine command/effect boundary.
pub(crate) mod input;
use super::{
    engine_core::EngineCore,
    execution::{EngineTask, EngineTaskQueue},
    host_lifecycle::{HostLifecycleEffect, HostLifecycleEffects},
    resource_events::{ResourceEffect, ResourceEffects},
    resources::RasterReturnedResource,
    scheduler_services::{EngineSchedulerHost, SchedulerEffect, SchedulerEffects, TimingHistory},
};
use compositor_scheduler::begin_frame::BeginFrameArgs;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplContext;
use crate::cc::scheduler::scheduler::Scheduler;
use crate::cc::scheduler::scheduler_settings::SchedulerSettings;
use crate::cc::trees::layer_tree_host_impl::{
    tile_engine::TileEvent,
    WithCpuTileManagerContext,
};
use crate::engine::CompositorEmbedderNotification;
use crate::engine::CompositorError;
use crate::engine::CompositorOutput;
use crate::engine::CompositorViewportState;
use crate::performance::CompositorPackage;
use crate::performance::Span;
use layerize_commit::proxy::ImplToMain;
use std::sync::Arc;
use crate::frame::assembly::{HostEngines, IProxyImpl};
use crate::input::{CompositorInput, CompositorInputContext, CompositorInputResult, ICompositorInputEngine};
use crate::cc::base::delayed_unique_notifier::DelayedUniqueNotifier;

/// Declared after the scheduler so cancellation also follows scheduler
/// destruction on the implicit drop path (cc/trees/proxy_impl.cc:175-182).
struct SmoothnessNotifier(Arc<DelayedUniqueNotifier>);

impl Drop for SmoothnessNotifier {
    fn drop(&mut self) {
        self.0.Shutdown();
    }
}

pub(crate) struct EngineAssembly {
    core: EngineCore,
    scheduler: Scheduler,
    commands: EngineTaskQueue,
    lifecycle: HostLifecycleEffects,
    scheduler_effects: SchedulerEffects,
    needs_begin_frames: bool,
    /// LayerTreeFrameSink::DidNotProduceFrame's ack, returned to the frame
    /// sink owner with this turn's output (`CompositorOutput`).
    did_not_produce_frame: Option<compositor_scheduler::begin_frame::BeginFrameId>,
    deferred: Option<HostLifecycleEffect>,
    resource_effects: ResourceEffects,
    latency_monitors: super::latency_info_swap_promise_monitor::LatencyMonitorRegistry,
    smoothness_priority_expiration_notifier: SmoothnessNotifier,
    shut_down: bool,
}
impl EngineAssembly {
    pub(crate) fn new(
        mut core: EngineCore,
        scheduler_engine: std::rc::Rc<dyn crate::frame::ISchedulerEngine>,
        settings: &SchedulerSettings,
        scheduler_host: Arc<EngineSchedulerHost>,
        timing: Arc<TimingHistory>,
        commands: EngineTaskQueue,
        lifecycle: HostLifecycleEffects,
        scheduler_effects: SchedulerEffects,
        resource_effects: ResourceEffects,
        latency_monitors: super::latency_info_swap_promise_monitor::LatencyMonitorRegistry,
    ) -> Self {
        // Host and Scheduler share the exact same reporting allocation. Event
        // metrics submission is the canonical move-only SubmitInfo, not an ID.
        let reporting = core
            .host
            .as_ref()
            .unwrap()
            .Base()
            .compositor_frame_reporting_controller()
            .expect("source reporting owner")
            .0
            .clone();
        let id = core.host.as_ref().unwrap().Base().id();
        let scheduler = Scheduler::new(
            &mut core,
            scheduler_engine,
            settings,
            id,
            scheduler_host,
            timing,
            reporting,
        );
        // Source: cc/trees/proxy_impl.cc:154.
        debug_assert_eq!(scheduler.visible(), core.host.as_ref().unwrap().Base().visible());
        // Source: cc/trees/proxy_impl.cc:61-63,131-135. This notifier owns
        // only its runner and command payload, never the Engine/Host receiver.
        let runner = core
            .host
            .as_ref()
            .unwrap()
            .Base()
            .GetTaskRunner(&HostImplContext {
                services: &mut core.services,
            });
        let task_runner =
            compositor_trees::runtime::host_services::CpuHostServices::ResolveSequencedTaskRunner(
                &core.services,
                runner,
            );
        let delivery = commands.clone();
        let smoothness_priority_expiration_notifier =
            DelayedUniqueNotifier::new(
                task_runner,
                Arc::new(move || delivery.Push(EngineTask::RenewTreePriority)),
                compositor_scheduler::TimeDelta::Milliseconds(250),
            );
        Self {
            core,
            scheduler,
            commands,
            lifecycle,
            scheduler_effects,
            needs_begin_frames: false,
            did_not_produce_frame: None,
            deferred: None,
            resource_effects,
            latency_monitors,
            smoothness_priority_expiration_notifier: SmoothnessNotifier(
                smoothness_priority_expiration_notifier,
            ),
            shut_down: false,
        }
    }
    fn Task(&mut self, task: EngineTask) -> Result<(), CompositorError> {
        if matches!(&task, EngineTask::RenewTreePriority) {
            return self.RenewTreePriority();
        }

        let query = self
            .core
            .scheduler_queries
            .Enter(self.scheduler.IsReadyToActivate());
        let host = self.core.host.as_mut().unwrap().BaseMutable();
        let mut context = HostImplContext {
            services: &mut self.core.services,
        };
        match task {
            EngineTask::PaintWorkletState { delegate, state } => {
                assert_eq!(delegate, host.delegate_for_testing());
                drop(query);
                self.scheduler
                    .NotifyPaintWorkletStateChange(state, &mut self.core);
            }

            EngineTask::AnimationWorkletState {
                delegate,
                state,
                list,
            } => {
                assert_eq!(delegate, host.delegate_for_testing());
                let state = if state
                    == compositor_trees::cc::trees::layer_tree_host_impl::services::AnimationWorkletMutationState::STARTED
                {
                    crate::cc::scheduler::scheduler_state_machine::AnimationWorkletState::PROCESSING
                } else {
                    crate::cc::scheduler::scheduler_state_machine::AnimationWorkletState::IDLE
                };
                let tree = if list == compositor_trees::cc::trees::layer_tree_impl::services::ElementListType::ACTIVE {
                    crate::cc::scheduler::scheduler_state_machine::TreeType::ACTIVE
                } else {
                    crate::cc::scheduler::scheduler_state_machine::TreeType::PENDING
                };
                drop(query);
                self.scheduler
                    .NotifyAnimationWorkletStateChange(state, tree, &mut self.core);
            }

            EngineTask::RemoveLatencyMonitor { owner, id } => {
                if owner.IsValid() {
                    let current = host.AsWeakPtr();
                    assert_eq!(owner.owner, current.owner);
                    assert!(owner.alive.ptr_eq(&current.alive));
                    host.RemoveLatencyInfoSwapPromiseMonitor(id);
                }
                self.latency_monitors.Remove(id);
            }

            EngineTask::DidNotProduceFrame { ack, reason } => {
                // LayerTreeFrameSink::DidNotProduceFrame: the impl-thread
                // frame sink sends the ack to Viz
                // (cc/mojo_embedder/async_layer_tree_frame_sink.cc
                // DidNotProduceFrame -> CompositorFrameSinkSupport::
                // DidNotProduceFrame), so the display stops waiting for this
                // surface. The newest ack wins; Viz ignores stale ones
                // (display_damage_tracker.cc:118-132).
                if self
                    .did_not_produce_frame
                    .is_none_or(|previous| previous.sequence_number <= ack.frame_id.sequence_number)
                {
                    self.did_not_produce_frame = Some(ack.frame_id);
                }
                self.core.proxy_impl.PostToMain(ImplToMain::EmbedderNotification(
                    CompositorEmbedderNotification::FrameNotProduced { ack, reason },
                ))
            }
            // ProxyImpl -> ProxyMain::DidChangeBeginFrameSourcePaused.
            EngineTask::BeginFrameSourcePaused { paused } => self
                .core
                .proxy_impl
                .PostToMain(ImplToMain::DidChangeBeginFrameSourcePaused(paused)),

            EngineTask::CheckerNeedsInvalidation { delegate: _ } => {
                drop(query);
                self.scheduler
                    .SetNeedsImplSideInvalidation(false, &mut self.core);
            }
            EngineTask::Autoscroll { owner, task } => {
                host.RunAutoscrollTask(owner, task, &mut context)
            }
            EngineTask::ScrollbarAnimation { delegate, task } => {
                host.RunScrollbarAnimationTask(delegate, task, &mut context)
            }
            EngineTask::ImageAnimation(task) => host.RunImageAnimationTask(task, &mut context),
            EngineTask::ImageDecoded {
                callback,
                succeeded,
            } => host.RunImageDecodeCallback(callback, succeeded, &mut context),
            EngineTask::Host(task) => host.RunTask(task, &mut context),
            EngineTask::PostedHost(task) => host.RunPostedCompositorTask(task, &mut context),
            EngineTask::Metrics { target, results } => {
                if target.IsValid() {
                    let resident = host.AsWeakPtr();
                    assert_eq!(target.owner, resident.owner);
                    assert!(target.alive.ptr_eq(&resident.alive));
                    host.NotifyCompositorMetricsTrackerResults(&results, &mut context);
                }
            }
            EngineTask::Scheduler(task) => {
                drop(query);
                self.scheduler.RunTask(task, &mut self.core);
            }
            EngineTask::PoolEviction(owner) => {
                if let Some(pool) = host.resource_pool() {
                    pool.RunEvictionTask(owner);
                }
            }
            EngineTask::Tile {
                owner,
                alive,
                command,
            } => {
                WithCpuTileManagerContext(host, &mut context, |manager, runtime| {
                    TileEvent::Command { owner, alive, command }.Dispatch(manager, runtime)
                });
            }
            EngineTask::TileTasksFinished {
                owner,
                alive,
                start,
                all_tiles_done: has_pending_queries,
            } => {
                WithCpuTileManagerContext(host, &mut context, |manager, runtime| {
                    TileEvent::Completed { owner, alive, start, has_pending_queries }.Dispatch(manager, runtime)
                });
            }
            EngineTask::PostedClosure(closure) => {
                // End the entire source-call borrow phase before a native once
                // closure can post more typed completion/deadline commands.
                drop(context);
                drop(query);
                closure();
            }
            // The worker already delivered original task-set callbacks. This
            // entry is only a wake signal, never a second completion algorithm.
            EngineTask::RasterWorkCompleted => {}
            EngineTask::RasterFailure(error) => return Err(error.into()),
            EngineTask::RenewTreePriority => unreachable!("handled before the live Host borrow"),
        }
        Ok(())
    }
    // Source: cc/trees/proxy_impl.cc:595-650. All queries below borrow the
    // current canonical Host; no scrolling/viewport state is cached here.
    fn RenewTreePriority(&mut self) -> Result<(), CompositorError> {
        use crate::cc::{
            input::actively_scrolling_type::ActivelyScrollingType,
            tiles::tile_priority::TreePriority,
        };
        let is_current_scroll_main_painted;
        let tree_priority;
        {
            let _query = self
                .core
                .scheduler_queries
                .Enter(self.scheduler.IsReadyToActivate());
            let host = self.core.host.as_mut().expect("resident Host");
            let mut context = HostImplContext {
                services: &mut self.core.services,
            };
            let precise = host.BaseMutable().GetActivelyScrollingType(&mut context)
                == ActivelyScrollingType::kPrecise;
            let checkerboarded_scroll =
                context.services.NewContentForCheckerboardedScrollsEnabled()
                    && host.Base().PrioritizeNewContentDueToCheckerboarding();
            let avoid = checkerboarded_scroll
                || (precise
                    && host
                        .BaseMutable()
                        .IsCurrentScrollMainRepainted(&mut context));
            let non_scroll =
                host.Base().IsPinchGestureActive() || host.Base().page_scale_animation_active();
            is_current_scroll_main_painted = host
                .BaseMutable()
                .IsCurrentScrollMainRepainted(&mut context);
            if (non_scroll || precise) && !avoid {
                self.smoothness_priority_expiration_notifier.0.Schedule();
            }
            let mut priority = TreePriority::SAME_PRIORITY_FOR_BOTH_TREES;
            if self
                .smoothness_priority_expiration_notifier.0
                .HasPendingNotification()
            {
                priority = TreePriority::SMOOTHNESS_TAKES_PRIORITY;
            }
            let viewport = host
                .Base()
                .active_tree()
                .expect("source active tree")
                .GetDeviceViewportWithExternal(*host.Base().external_viewport());
            if viewport.IsEmpty()
                || host.Base().EvictedUIResourcesExist()
                || is_current_scroll_main_painted
            {
                host.BaseMutable().SetRequiresHighResToDraw();
                priority = TreePriority::NEW_CONTENT_TAKES_PRIORITY;
            }
            drop(context);
            host.SetTreePriority(
                priority,
                &mut compositor_trees::cc::trees::client_layer_tree_host_impl::services::ClientHostContext {
                    services: &mut self.core.services,
                },
            );
            tree_priority = priority;
        }
        self.scheduler.SetTreePrioritiesAndScrollState(
            tree_priority,
            is_current_scroll_main_painted,
            &mut self.core,
        );
        Ok(())
    }
    fn Lifecycle(&mut self, effect: HostLifecycleEffect) -> Result<(), CompositorError> {
        use HostLifecycleEffect as E;
        match effect {
            E::NotifyReadyToActivate { .. } => self.scheduler.NotifyReadyToActivate(&mut self.core),
            E::NotifyReadyToDraw { .. } => self.scheduler.NotifyReadyToDraw(&mut self.core),
            E::TilePreparation(event) => self.core.ApplyTilePreparation(event, &mut self.scheduler),
            // Source: cc/trees/proxy_impl.cc:763-782. An impl-side commit
            // request enters Scheduler; the Scheduler's SEND_BEGIN_MAIN_FRAME
            // action owns delta collection and the embedder request ordering.
            E::SetNeedsCommit { .. } => {
                self.scheduler
                    .SetNeedsBeginMainFrame(false, false, &mut self.core)
            }
            E::SetNeedsImplSideInvalidation {
                needs_first_draw_on_activation,
                ..
            } => self
                .scheduler
                .SetNeedsImplSideInvalidation(needs_first_draw_on_activation, &mut self.core),
            E::SetHasActiveThreadedScroll { active, .. } => self.scheduler.SetIsScrolling(active),
            E::SetWaitingForScrollEvent { waiting, .. } => {
                self.scheduler.SetWaitingForScrollEvent(waiting)
            }
            E::SetDeferBeginMainFrameFromImpl { defer, .. } => self
                .core
                .SetDeferBeginMainFrameFromImpl(defer, &mut self.scheduler),
            E::SetNeedsOneBeginImplFrame { .. } => {
                self.scheduler.SetNeedsOneBeginImplFrame(&mut self.core)
            }
            E::SetNeedsRedraw { .. } => self.scheduler.SetNeedsRedraw(&mut self.core),
            E::RenewTreePriority { .. } => self.RenewTreePriority()?,
            E::DidReceiveCompositorFrameAck { .. } => {
                self.scheduler.DidReceiveCompositorFrameAck(&mut self.core)
            }
            E::OnDrawForLayerTreeFrameSink {
                resourceless, skip, ..
            } => self
                .scheduler
                .OnDrawForLayerTreeFrameSink(resourceless, skip, &mut self.core),
            E::ClearHistory { .. } => self.scheduler.ClearHistory(&mut self.core),
            E::ReturnResource { resource, .. } => {
                let _query = self
                    .core
                    .scheduler_queries
                    .Enter(self.scheduler.IsReadyToActivate());
                self.core.ReclaimResources(vec![resource]);
            }
            E::ImageDecodeRequestFinished {
                request_id,
                speculative,
                succeeded,
                ..
            // ProxyImpl::NotifyImageDecodeRequestFinished posts to ProxyMain.
            } => self.core.proxy_impl.PostToMain(
                ImplToMain::NotifyImageDecodeRequestFinished {
                    request_id,
                    speculative,
                    decode_succeeded: succeeded,
                },
            ),
            // Preserve the original typed effect until its actual destination
            // is wired; never silently acknowledge an unimplemented callback.
            pending => {
                self.deferred = Some(pending);
                return Err(CompositorError::NotReady {
                    stage: "native scheduler auxiliary effect destination",
                });
            }
        }
        Ok(())
    }
    // Source: cc/trees/proxy_impl.cc:711-737,759-766.
    // Only native values/once callbacks cross this same-sequence mailbox. The
    // original compositor callbacks have already run synchronously at the C
    // delegate call; Scheduler feedback precedes the posted main callbacks.
    fn ResourceEffect(&mut self, effect: ResourceEffect) {
        let delegate = self
            .core
            .host
            .as_ref()
            .unwrap()
            .Base()
            .delegate_for_testing();
        match effect {
            ResourceEffect::DidLoseLayerTreeFrameSink { delegate: target } => {
                assert_eq!(target, delegate);
                self.scheduler.DidLoseLayerTreeFrameSink(&mut self.core);
                // ProxyImpl::DidLoseLayerTreeFrameSinkOnImplThread posts
                // ProxyMain::DidLoseLayerTreeFrameSink (proxy_impl.cc).
                self.core
                    .proxy_impl
                    .PostToMain(ImplToMain::DidLoseLayerTreeFrameSink);
            }
            ResourceEffect::CanDrawStateChanged { delegate: target } => {
                assert_eq!(target, delegate);
                // Source delivers this delegate callback synchronously. Our typed
                // mailbox may consume it after activation, so the captured value
                // can describe an older tree. Query the same resident Host at the
                // delivery point and preserve source ordering semantics.
                let can_draw = self
                    .core
                    .host
                    .as_ref()
                    .unwrap()
                    .Base()
                    .CanDraw(&HostImplContext {
                        services: &mut self.core.services,
                    });
                self.scheduler.SetCanDraw(can_draw, &mut self.core);
            }
            ResourceEffect::PageScaleAnimationCompleted { delegate: target } => {
                assert_eq!(target, delegate);
                // ProxyImpl::DidCompletePageScaleAnimationOnImplThread posts
                // ProxyMain::DidCompletePageScaleAnimation (proxy_impl.cc).
                self.core
                    .proxy_impl
                    .PostToMain(ImplToMain::DidCompletePageScaleAnimation);
            }
            ResourceEffect::VideoBeginFrame { controller, args } => {
                self.core.proxy_impl.PostToMain(ImplToMain::EmbedderNotification(
                    CompositorEmbedderNotification::VideoBeginFrame {
                        controller: controller.0,
                        args,
                    },
                ));
            }
            ResourceEffect::VideoNeedsBeginFrames {
                delegate: target,
                needs,
            } => {
                assert_eq!(target, delegate);
                self.core.proxy_impl.PostToMain(ImplToMain::EmbedderNotification(
                    CompositorEmbedderNotification::VideoNeedsBeginFrames { needs },
                ));
            }
            ResourceEffect::Presented {
                delegate: target,
                token,
                mut callbacks,
                details,
            } => {
                assert_eq!(target, delegate);
                self.scheduler.DidPresentCompositorFrame(token, &details);
                for callback in callbacks.main_callbacks.drain(..) {
                    callback(&details.presentation_feedback);
                }
                for callback in callbacks.main_successful_callbacks.drain(..) {
                    callback(&details);
                }
                // LayerTreeHost.cc:998-1003: client notification follows
                // the source main-thread presentation callback lists; it is
                // ProxyMain::DidPresentCompositorFrame (proxy_impl.cc
                // DidPresentCompositorFrameOnImplThread).
                self.core
                    .proxy_impl
                    .PostToMain(ImplToMain::DidPresentCompositorFrame {
                        frame_token: token,
                        feedback: details.clone(),
                    });
            }
            ResourceEffect::TransitionFinished {
                delegate: target,
                sequence,
                rects,
            } => {
                assert_eq!(target, delegate);
                // ProxyImpl::NotifyTransitionRequestFinished posts to
                // ProxyMain (proxy_impl.cc DidFinishViewTransition...).
                self.core.proxy_impl.PostToMain(
                    layerize_commit::proxy::ImplToMain::NotifyTransitionRequestFinished {
                        sequence_id: sequence,
                        rects,
                    },
                );
            }
            ResourceEffect::CustomMetrics {
                delegate: target,
                results,
            } => {
                assert_eq!(target, delegate);
                self.core.proxy_impl.PostToMain(ImplToMain::EmbedderNotification(
                    CompositorEmbedderNotification::CompositorMetrics { results },
                ));
            }
        }
    }
}

impl IProxyImpl for EngineAssembly {
    fn NoTouchHandlerAt(&mut self, input: &mut dyn ICompositorInputEngine, x: f64, y: f64) -> bool {
        input.NoTouchHandlerAt(CompositorInputContext(self), x, y)
    }

    fn Input(
        &mut self,
        engine: Option<&mut (dyn ICompositorInputEngine + 'static)>,
        event: CompositorInput,
    ) -> Result<CompositorOutput, CompositorError> {
        let result = match engine {
            Some(engine) => engine.Dispatch(event, CompositorInputContext(self))?,
            None => CompositorInputResult::Unhandled(event),
        };
        Ok(CompositorOutput {
            frame: None,
            did_not_produce_frame: None,
            frame_matches_latest_commit: false,
            input_effects: result.effects,
            needs_begin_frames: self.needs_begin_frames || result.work_pending,
            work_pending: result.work_pending,
            main_commit_pending: self.core.HasReadyCommit(),
        })
    }

    fn HasLateDeadline(&self, id: compositor_scheduler::begin_frame::BeginFrameId) -> bool {
        self.scheduler.HasLateDeadline(id)
    }

    fn BeginFrame(
        &mut self,
        args: BeginFrameArgs,
    ) {
        let mut trace = Span(
            CompositorPackage::Scheduler,
            "Compositor.Scheduler.BeginFrame",
        );
        trace.set("sequence", args.frame_id.sequence_number as f64);
        self.scheduler.OnBeginFrame(&args, &mut self.core);
    }

    /// ProxyMain -> ProxyImpl tasks, including NotifyReadyToCommit
    /// (proxy_impl.cc:425-493) and BeginMainFrameAborted (proxy_impl.cc:306-323).
    fn RunMainThreadTask(
        &mut self,
        task: layerize_commit::proxy::MainToImpl,
    ) {
        self.core.RunMainThreadTask(task, &mut self.scheduler);
    }

    /// Requests a new compositor submission from the resident active tree.
    /// This is ProxyImpl::SetNeedsRedrawOnImplThread: no main-tree state is
    /// copied or rebuilt, and the normal Scheduler/BeginFrame path still owns
    /// the draw opportunity.
    fn RequestRedraw(&mut self) {
        // SetNeedsRedraw schedules a draw, while viewport damage makes that
        // draw produce a CompositorFrame even when every layer pixel is
        // retained. Chromium pairs these in embedder-driven full redraws.
        self.core.SetFullViewportDamage();
        self.scheduler.SetNeedsRedraw(&mut self.core);
    }
    fn DidReceiveFrameAck(&mut self) {
        let _query = self
            .core
            .scheduler_queries
            .Enter(self.scheduler.IsReadyToActivate());
        self.core
            .host
            .as_mut()
            .unwrap()
            .BaseMutable()
            .DidReceiveCompositorFrameAck(&mut HostImplContext {
                services: &mut self.core.services,
            });
    }
    fn DidPresentFrame(
        &mut self,
        token: u32,
        details: super::metadata::FrameTimingDetails,
    ) {
        let _query = self
            .core
            .scheduler_queries
            .Enter(self.scheduler.IsReadyToActivate());
        self.core
            .host
            .as_mut()
            .unwrap()
            .BaseMutable()
            .DidPresentCompositorFrame(
                token,
                &details,
                &mut HostImplContext {
                    services: &mut self.core.services,
                },
            );
    }
    fn ReclaimResources(
        &mut self,
        resources: Vec<RasterReturnedResource>,
    ) {
        let _query = self
            .core
            .scheduler_queries
            .Enter(self.scheduler.IsReadyToActivate());
        self.core.ReclaimResources(resources);
    }

    fn Shutdown(mut self: Box<Self>) -> HostEngines {
        self.Close().expect("attached host engines")
    }

    fn Poll(&mut self) -> Result<CompositorOutput, CompositorError> {
        let mut poll_trace = Span(
            CompositorPackage::Scheduler,
            "Compositor.Scheduler.OwnerTurn",
        );
        const OWNER_TURN_BUDGET: std::time::Duration = std::time::Duration::from_micros(1_000);
        let turn_started = std::time::Instant::now();
        let mut budget_exhausted = false;
        let mut tasks_processed = 0usize;
        let mut turns = 0usize;
        if let Some(effect) = self.deferred.take() {
            self.Lifecycle(effect)?;
        }
        loop {
            turns += 1;
            let mut progressed = false;
            while let Some(task) = self.commands.Pop() {
                let (task_package, task_name) = match &task {
                    EngineTask::RenewTreePriority => (CompositorPackage::Tile, "Compositor.Tile.RenewPriority"),
                    EngineTask::PaintWorkletState { .. } => (CompositorPackage::Layerize, "Compositor.Layerize.PaintWorkletState"),
                    EngineTask::AnimationWorkletState { .. } => (CompositorPackage::Animation, "Compositor.Animation.WorkletState"),
                    EngineTask::RemoveLatencyMonitor { .. } => (CompositorPackage::Input, "Compositor.Input.RemoveLatencyMonitor"),
                    EngineTask::ScrollbarAnimation { .. } => (CompositorPackage::Animation, "Compositor.Animation.Scrollbar"),
                    EngineTask::DidNotProduceFrame { .. } => (CompositorPackage::Scheduler, "Compositor.Scheduler.DidNotProduceFrame"),
                    EngineTask::BeginFrameSourcePaused { .. } => (CompositorPackage::Scheduler, "Compositor.Scheduler.SourcePaused"),
                    EngineTask::CheckerNeedsInvalidation { .. } => (CompositorPackage::Tile, "Compositor.Tile.CheckerInvalidation"),
                    EngineTask::Autoscroll { .. } => (CompositorPackage::Input, "Compositor.Input.Autoscroll"),
                    EngineTask::ImageAnimation(_) => (CompositorPackage::Animation, "Compositor.Animation.Image"),
                    EngineTask::ImageDecoded { .. } => (CompositorPackage::Resource, "Compositor.Resource.ImageDecoded"),
                    EngineTask::Host(_) => (CompositorPackage::Tree, "Compositor.Tree.HostTask"),
                    EngineTask::Metrics { .. } => (CompositorPackage::Scheduler, "Compositor.Scheduler.Metrics"),
                    EngineTask::PostedHost(_) => (CompositorPackage::Tree, "Compositor.Tree.PostedHostTask"),
                    EngineTask::Scheduler(task) => match task.kind {
                        compositor_scheduler::scheduler_host::SchedulerTaskKind::BeginImplFrameDeadline =>
                            (CompositorPackage::Scheduler, "Compositor.Scheduler.BeginImplFrameDeadline"),
                        compositor_scheduler::scheduler_host::SchedulerTaskKind::PendingBeginFrame =>
                            (CompositorPackage::Scheduler, "Compositor.Scheduler.PendingBeginFrame"),
                    },
                    EngineTask::PoolEviction(_) => (CompositorPackage::Resource, "Compositor.Resource.PoolEviction"),
                    EngineTask::Tile { command, .. } => match command {
                        crate::cc::tiles::tile_manager::TileManagerCommand::CheckIfMoreTilesNeedToBePrepared =>
                            (CompositorPackage::Tile, "Compositor.Tile.CheckIfMoreNeedPreparation"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::CheckForCompletedTasksAndIssueSignals =>
                            (CompositorPackage::Tile, "Compositor.Tile.CheckCompletedTasks"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::ReduceTileMemoryWhenIdle =>
                            (CompositorPackage::Resource, "Compositor.Resource.ReduceTileMemory"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::TrimPrepaintTiles =>
                            (CompositorPackage::Tile, "Compositor.Tile.TrimPrepaint"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::CheckRasterFinishedQueries =>
                            (CompositorPackage::Raster, "Compositor.Raster.CheckFinishedQueries"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::CheckPendingGpuWorkAndIssueSignals =>
                            (CompositorPackage::Raster, "Compositor.Raster.CheckPendingWork"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::DidFinishRunningTileTasksRequiredForActivation =>
                            (CompositorPackage::Raster, "Compositor.Raster.ActivationTasksFinished"),
                        crate::cc::tiles::tile_manager::TileManagerCommand::DidFinishRunningTileTasksRequiredForDraw =>
                            (CompositorPackage::Raster, "Compositor.Raster.DrawTasksFinished"),
                    },
                    EngineTask::TileTasksFinished { .. } => (CompositorPackage::Raster, "Compositor.Raster.TileTasksFinished"),
                    EngineTask::PostedClosure(_) => (CompositorPackage::Scheduler, "Compositor.Scheduler.PostedClosure"),
                    EngineTask::RasterWorkCompleted => (CompositorPackage::Raster, "Compositor.Raster.WorkCompleted"),
                    EngineTask::RasterFailure(_) => (CompositorPackage::Raster, "Compositor.Raster.Failure"),
                };
                let mut task_trace = Span(task_package, task_name);
                if let EngineTask::DidNotProduceFrame { reason, ack } = &task {
                    task_trace.set("source_id", ack.frame_id.source_id as f64);
                    task_trace.set("id", ack.frame_id.sequence_number as f64);
                    task_trace.set("reason", *reason as u8 as f64);
                }
                self.Task(task)?;
                tasks_processed += 1;
                progressed = true;
                if turn_started.elapsed() >= OWNER_TURN_BUDGET {
                    budget_exhausted = true;
                    break;
                }
            }
            while let Some(effect) = self.lifecycle.Pop() {
                self.Lifecycle(effect)?;
                progressed = true;
            }
            while let Some(effect) = self.resource_effects.Pop() {
                self.ResourceEffect(effect);
                progressed = true;
            }
            while let Some(effect) = self.scheduler_effects.Pop() {
                let SchedulerEffect::NeedsBeginFrameChanged { needed } = effect;
                self.needs_begin_frames = needed;
            }
            let can_draw = {
                let _query = self
                    .core
                    .scheduler_queries
                    .Enter(self.scheduler.IsReadyToActivate());
                self.core
                    .host
                    .as_ref()
                    .unwrap()
                    .Base()
                    .CanDraw(&HostImplContext {
                        services: &mut self.core.services,
                    })
            };
            self.scheduler.SetCanDraw(can_draw, &mut self.core);

            if budget_exhausted {
                break;
            }
            if !progressed
                && self.commands.IsEmpty()
                && self.lifecycle.IsEmpty()
                && self.resource_effects.IsEmpty()
                && self.scheduler_effects.IsEmpty()
            {
                break;
            }
        }
        if let Some(error) = self.core.failure.take() {
            return Err(error);
        }
        let work_pending = self.deferred.is_some()
            || !self.commands.IsEmpty()
            || !self.lifecycle.IsEmpty()
            || !self.resource_effects.IsEmpty()
            || !self.scheduler_effects.IsEmpty();
        poll_trace.set("budget_exhausted", budget_exhausted as u8 as f64);
        poll_trace.set("work_pending", work_pending as u8 as f64);
        poll_trace.set("tasks", tasks_processed as f64);
        poll_trace.set("turns", turns as f64);
        let (frame, frame_matches_latest_commit) = self.core.TakeFrame();
        Ok(CompositorOutput {
            frame,
            did_not_produce_frame: self.did_not_produce_frame.take(),
            frame_matches_latest_commit,
            input_effects: Vec::new(),
            needs_begin_frames: self.needs_begin_frames,
            work_pending,
            main_commit_pending: self.core.HasReadyCommit(),
        })
    }
}
impl EngineAssembly {
    // Source: cc/trees/proxy_impl.cc:157-182. Stop scheduled actions
    // before releasing the sink. The scheduler must outlive host callbacks.
    fn Close(&mut self) -> Option<HostEngines> {
        if std::mem::replace(&mut self.shut_down, true) {
            return None;
        }
        self.scheduler.Stop();
        // Teardown may query the same scheduler through source Picture hooks.
        // Keep that query valid only for this synchronous destruction call.
        let queries = self.core.scheduler_queries.clone();
        let _query = queries.Enter(self.scheduler.IsReadyToActivate());
        self.core.Shutdown(Some(&mut self.scheduler))
    }
}
impl Drop for EngineAssembly {
    fn drop(&mut self) {
        drop(self.Close());
    }
}
