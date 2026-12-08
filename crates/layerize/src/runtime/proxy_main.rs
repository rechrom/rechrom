//! ProxyMain: the main-thread half of cc's threaded Proxy
//! (cc/trees/proxy_main.h:38-270 at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! It owns the main-side state of the main-frame pipeline. Requests reach
//! ProxyImpl as posted `MainToImpl` tasks (`ProxyTaskQueue`: a cross-thread
//! poster when the impl half runs on the compositor thread, or the
//! in-process queue of a single-sequence embedding, decision D1).
//! ProxyMain::BeginMainFrame (proxy_main.cc:174-580) runs as one call of the
//! embedder's main-frame task and returns its answer to ProxyImpl
//! (NotifyReadyToCommitOnImpl or BeginMainFrameAbortedOnImpl) as a
//! `MainFrameResult` value, which the embedder hands to the impl half's
//! `CompositorEngine::ReadyToCommit` / `BeginMainFrameAborted`.
//!
//! The main LayerizeEngine is passed as a `RefCell`: the embedder lifecycle
//! that ProxyMain calls (`LayerTreeHostClient::BeginMainFrame` /
//! `UpdateLayerTreeHost`, Blink's LayerTreeHost::BeginMainFrame +
//! RequestMainFrameUpdate, proxy_main.cc:355-377) itself borrows it for
//! PaintArtifactCompositor::Update, video ForeignLayers and direct animation
//! updates; ProxyMain borrows it only before and after each client call, so
//! a client call never runs under a ProxyMain borrow.
//!
//! The embedder is the `LayerTreeHostClient` (cc::LayerTreeHostClient, see
//! `layer_tree_host_client`): every LayerTreeHost / ProxyMain notification
//! is a direct call in the task that produced it.
use crate::{
    commit::{
        commit_state::{CommitState, CommitTimestamps},
        completion_event::CompletionEvent,
        compositor_commit_data::CompositorCommitData,
        geometry::PointF,
        input_types::ElementId,
        main_effects::{CompositorScrollState, PacScrollEffect},
        paint_holding::PaintHoldingReason,
        presentation_time_callback::FrameTimingDetails,
        property_tree_services::{PropertyTreeFeatures, PropertyTreesOwnerId},
        proxy::{
            BeginMainFrameAndCommitState, CommitEarlyOutReason, CommitPipelineStage,
            CompletionSignal, CompositorEmbedderNotification, ImplToMain, MainToImpl,
            ProtectedCommitLease, ProxyImplInit,
        },
        scroll_snap_data::TargetSnapAreaElementIds,
        scroll_source_type::ScrollSourceType,
        swap_promise::SwapPromise,
    },
    layerize_engine::LayerizeEngine,
};
use compositor_values::{
    begin_frame::{BeginFrameAck, BeginFrameArgs},
    frame_sequence_metrics::CustomTrackerResults,
    frame_skipped_reason::FrameSkippedReason,
};
use scroll_animation::{compositor_mutation::ScrollAnimationCompletion, TimeTicks};
use std::{cell::RefCell, sync::Arc};

pub use super::layer_tree_host_client::LayerTreeHostClient;

/// The ProxyMain state LayerTreeHost::proxy_ reaches lives with
/// the main host in the commit vocabulary.
pub use layerize_commit::runtime::proxy_main_state::ProxyMainState;

/// The LayerTreeHostClient (and AnimationDelegate) calls ProxyMain makes
/// into the embedder, as coarse effect values.
// R11: removed in wave 2. Replaced by `LayerTreeHostClient`; kept so the
// Page's effect adapter compiles until the WebFrameWidget implements the
// direct client (`ProxyMain::RunImplTaskWithClient` /
// `BeginMainFrameWithClient`).
// Kept: embedder service (LayerTreeHostClient), implemented by the Page.
pub trait ProxyMainClient {
    /// ProxyMain::StopDeferringCommits after the commit timeout
    /// (proxy_main.cc:331-335, 867-879).
    fn CommitDeferralChanged(&mut self, deferred: bool, reason: PaintHoldingReason);
    /// LayerTreeHostClient::ApplyViewportChanges after
    /// LayerTreeHost::ApplyCompositorChanges changed the page scale or the
    /// inner viewport scroll (layer_tree_host.cc:1207-1244).
    fn ApplyViewportChanges(&mut self, page_scale_factor: f32, data: &CompositorCommitData);
    /// The cc::AnimationDelegate notifications of the source scroll
    /// animations that LayerTreeHost::ApplyMutatorEvents finished
    /// (layer_tree_host.cc:1254; animation_host.cc:795-822).
    fn ScrollAnimationsFinished(
        &mut self,
        completions: Vec<scroll_animation::compositor_mutation::ScrollAnimationCompletion>,
    );
    /// LayerTreeHost::CommitComplete -> LayerTreeHostClient::DidCommit
    /// (layer_tree_host.cc:552-575).
    fn DidCommit(&mut self, source_frame_number: i32, timestamps: CommitTimestamps);
    /// The ProxyImpl -> ProxyMain notifications that ProxyMain forwards to
    /// LayerTreeHost(Client) unchanged.
    fn ImplNotification(&mut self, task: ImplToMain);
    /// cc::ScrollCallbacks (PAC's DidCompositorScroll,
    /// DidChangeScrollbarsHidden) and LayerTreeHostClient::
    /// UpdateCompositorScrollState from ApplyCompositorChanges.
    fn DidCompositorScroll(&mut self, effect: crate::commit::main_effects::PacScrollEffect);
}

/// The embedder of a main frame (LayerTreeHostClient).
// R11: removed in wave 2 (see `ProxyMainClient`).
// Kept: embedder service (LayerTreeHostClient), implemented by the Page.
pub trait MainFrameClient: ProxyMainClient {
    /// base::TimeTicks::Now on the main thread.
    fn Now(&self) -> TimeTicks;
    /// LayerTreeHost::BeginMainFrame + RequestMainFrameUpdate
    /// (proxy_main.cc:357-367): the embedder lifecycle. Its Paint pushes the
    /// artifact with the LayerizeEngine::Update door
    /// (LocalFrameView::PushPaintArtifactToCompositor).
    fn UpdateRendering(&mut self, args: &BeginFrameArgs);
}

/// How ProxyMain::BeginMainFrame ended (its answer was posted to ProxyImpl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainFrameResult {
    /// NotifyReadyToCommitOnImpl was posted for this source frame.
    ReadyToCommit { source_frame_number: i32 },
    /// BeginMainFrameAbortedOnImpl was posted with this reason.
    Aborted(CommitEarlyOutReason),
}

/// The answer of ProxyMain::BeginMainFrame to ProxyImpl.
enum MainFrameAnswer {
    /// ProxyImpl::NotifyReadyToCommitOnImpl (proxy_main.cc:550-560).
    ReadyToCommit {
        commit_state: Box<CommitState>,
        lease: ProtectedCommitLease,
        main_thread_start_time: TimeTicks,
        scroll_and_viewport_changes_synced: bool,
        commit_timeout: bool,
    },
    /// ProxyImpl::BeginMainFrameAbortedOnImpl.
    Aborted {
        reason: CommitEarlyOutReason,
        main_thread_start_time: TimeTicks,
        swap_promises: Vec<Box<SwapPromise>>,
        scroll_and_viewport_changes_synced: bool,
    },
}
impl MainFrameAnswer {
    fn Aborted(reason: CommitEarlyOutReason, start: TimeTicks, synced: bool) -> Self {
        Self::Aborted {
            reason,
            main_thread_start_time: start,
            swap_promises: Vec::new(),
            scroll_and_viewport_changes_synced: synced,
        }
    }
}

pub struct ProxyMain {
    endpoint: Arc<ProxyMainState>,
    // LayerTreeHost::IsVisible (layer_tree_host.cc:920-932 SetVisible).
    visible: bool,
    // proxy_main.h:240 block_on_next_commit_ (decision D5: stays false).
    block_on_next_commit: bool,
    started: bool,
    // proxy_main.h begin_frame_source_paused_ (proxy_main.cc:582-595).
    begin_frame_source_paused: bool,
    // Identity of the property trees of the next commit's CommitState.
    next_property_owner: u64,
}

impl ProxyMain {
    pub fn new(endpoint: Arc<ProxyMainState>, first_property_owner: u64) -> Self {
        Self {
            endpoint,
            // Source: cc/trees/layer_tree_host.h:1109 `bool visible_ = false;`.
            // The impl Scheduler also starts invisible; the widget's first
            // SetVisible(true) (WidgetBase::WasShown) posts SetVisibleOnImpl,
            // without which the Scheduler never sends a BeginMainFrame.
            visible: false,
            block_on_next_commit: false,
            started: false,
            begin_frame_source_paused: false,
            next_property_owner: first_property_owner,
        }
    }
    pub fn Endpoint(&self) -> &Arc<ProxyMainState> {
        &self.endpoint
    }

    /// Source: cc/trees/proxy_main.cc:898-914. The impl half is created on
    /// its own sequence from `init`; the main thread waits until it exists.
    /// A single-sequence embedding constructs its impl half itself and only
    /// marks the proxy started (`init == None`).
    pub fn Start(&mut self, init: Option<Box<ProxyImplInit>>) {
        debug_assert!(!self.started);
        if let Some(init) = init {
            let completion = CompletionEvent::new();
            self.endpoint.Post(MainToImpl::Initialize {
                completion: CompletionSignal::new(completion.clone()),
                init,
            });
            completion.Wait();
        }
        self.started = true;
    }

    /// Source: cc/trees/proxy_main.cc:916-946. The impl half is destroyed on
    /// its sequence before the main LayerTreeHost; the main thread waits (an
    /// abandoned completion means the impl sequence had already stopped).
    pub fn Stop(&mut self) {
        if !std::mem::take(&mut self.started) || self.endpoint.ImplQueueIsInProcess() {
            return;
        }
        let completion = CompletionEvent::new();
        self.endpoint.Post(MainToImpl::Stop {
            completion: CompletionSignal::new(completion.clone()),
        });
        completion.Wait();
    }

    /// Source: cc/trees/proxy_main.cc:701-706.
    pub fn SetVisible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.endpoint.Post(MainToImpl::SetVisible(visible));
    }

    /// Source: cc/trees/proxy_main.cc:840-846.
    pub fn SetInputResponsePending(&mut self) {
        self.block_on_next_commit = true;
    }

    /// Source: cc/trees/proxy_main.cc:792-815: the deferral changes, the
    /// client hears LayerTreeHost::OnDeferMainFrameUpdatesChanged
    /// (layer_tree_host.cc:766-769), then SetDeferBeginMainFrame is posted.
    /// Returns whether the request changed.
    pub fn SetDeferMainFrameUpdate(
        &mut self,
        defer_main_frame_update: bool,
        layerize: &mut LayerizeEngine,
        client: &mut dyn LayerTreeHostClient,
    ) -> bool {
        if !layerize
            .MainFrameLifecycleMut()
            .SetDeferMainFrameUpdates(defer_main_frame_update)
        {
            return false;
        }
        client.OnDeferMainFrameUpdatesChanged(defer_main_frame_update);
        self.endpoint
            .Post(MainToImpl::SetDeferBeginMainFrame(defer_main_frame_update));
        true
    }

    /// Source: cc/trees/proxy_main.cc:848-865. Does nothing while already
    /// deferring (the timeout stays the one of the first request); otherwise
    /// LayerTreeHost::OnDeferCommitsChanged(true, reason) reaches the client.
    pub fn StartDeferringCommits(
        &mut self,
        now: TimeTicks,
        timeout: std::time::Duration,
        reason: PaintHoldingReason,
        layerize: &mut LayerizeEngine,
        client: &mut dyn LayerTreeHostClient,
    ) -> bool {
        if !layerize
            .MainFrameLifecycleMut()
            .StartDeferringCommits(now, timeout, reason)
        {
            return false;
        }
        client.OnDeferCommitsChanged(true, reason);
        true
    }

    /// Source: cc/trees/proxy_main.cc:867-878.
    pub fn StopDeferringCommits(
        &mut self,
        layerize: &mut LayerizeEngine,
        client: &mut dyn LayerTreeHostClient,
    ) {
        if let Some(reason) = layerize.MainFrameLifecycleMut().StopDeferringCommits() {
            client.OnDeferCommitsChanged(false, reason);
        }
    }

    /// Runs one ProxyImpl -> ProxyMain task other than BeginMainFrame.
    // R11: removed in wave 2; the WebFrameWidget calls
    // `RunImplTaskWithClient` with its LayerTreeHostClient.
    pub fn RunImplTask(
        &mut self,
        task: ImplToMain,
        layerize: &mut LayerizeEngine,
        client: &mut dyn ProxyMainClient,
    ) {
        self.RunImplTaskWithClient(task, layerize, &mut LegacyImplClient(client))
    }

    /// Runs one ProxyImpl -> ProxyMain task other than BeginMainFrame, which
    /// is the embedder's main-frame task (`BeginMainFrameWithClient`). Each
    /// arm is the ProxyMain method of that posted task (proxy_main.cc:
    /// 98-146,582-643).
    pub fn RunImplTaskWithClient(
        &mut self,
        task: ImplToMain,
        layerize: &mut LayerizeEngine,
        client: &mut dyn LayerTreeHostClient,
    ) {
        match task {
            ImplToMain::BeginMainFrame(_) => {
                unreachable!("BeginMainFrame is the embedder's main-frame task")
            }
            // Source: proxy_main.cc:597-604 -> LayerTreeHost::CommitComplete
            // (layer_tree_host.cc:552-576).
            ImplToMain::DidCompleteCommit {
                source_frame_number,
                timestamps,
            } => {
                layerize.CommitComplete();
                let page_scale_animation_completed = layerize.TakeDidCompleteScaleAnimation();
                NotifyCommitComplete(
                    client,
                    source_frame_number,
                    timestamps,
                    page_scale_animation_completed,
                );
            }
            // Source: proxy_main.cc:111-119.
            ImplToMain::DidCommitAndDrawFrame(source_frame_number) => {
                client.DidCommitAndDrawFrame(source_frame_number)
            }
            // Source: proxy_main.cc:606-617 -> LayerTreeHost::
            // DidPresentCompositorFrame (layer_tree_host.cc:992-1005). The
            // frame's main presentation callbacks travelled with the commit
            // (CommitState::pending_presentation_callbacks) and ran when the
            // impl half received the presentation feedback; the client
            // notification follows them.
            ImplToMain::DidPresentCompositorFrame {
                frame_token,
                feedback,
            } => client.DidPresentCompositorFrame(frame_token, &feedback),
            // Source: proxy_main.cc:632-637 DCHECKs
            // kSendExplicitDecodeRequestsImmediately. The main half does not
            // take that path (`LayerizeEngine::QueueImageDecode` queues the
            // request in the CommitState), so each result comes back once,
            // in BeginMainFrameAndCommitState::completed_image_decode_requests
            // (proxy_main.cc:233-241, `RunBeginMainFrame`). The impl half
            // posts this task unconditionally (LayerTreeHostImpl::
            // ImageDecodeFinished, layer_tree_host_impl.cc:4465-4477, ->
            // the delegate); acting on it as well would run the callback
            // twice.
            ImplToMain::NotifyImageDecodeRequestFinished { .. } => {}
            // Source: proxy_main.cc:639-643 NotifyTransitionRequestFinished ->
            // LayerTreeHost::NotifyTransitionRequestsFinished.
            ImplToMain::NotifyTransitionRequestFinished { sequence_id, rects } => {
                layerize.NotifyTransitionRequestsFinished(sequence_id, &rects)
            }
            // Source: proxy_main.cc:143-146 -> LayerTreeHost::
            // DidCompletePageScaleAnimation (layer_tree_host.cc:1007-1010):
            // a flag the next CommitComplete reports.
            ImplToMain::DidCompletePageScaleAnimation => layerize.DidCompletePageScaleAnimation(),
            // Source: proxy_main.cc:582-595: ProxyMain's own state and trace.
            ImplToMain::DidChangeBeginFrameSourcePaused(paused) => {
                if self.begin_frame_source_paused != paused {
                    self.begin_frame_source_paused = paused;
                    browser_tracing::instant(
                        "layerize",
                        "Layerize.ProxyMain.SetBeginFrameSourcePaused",
                        &[("paused", paused as u8 as f64)],
                    );
                }
            }
            // Source: proxy_main.cc:98-102.
            ImplToMain::BeginMainFrameNotExpectedSoon => client.BeginMainFrameNotExpectedSoon(),
            // Source: proxy_main.cc:104-109.
            ImplToMain::BeginMainFrameNotExpectedUntil(time) => {
                client.BeginMainFrameNotExpectedUntil(time)
            }
            // Source: proxy_main.cc:121-125.
            ImplToMain::DidLoseLayerTreeFrameSink => client.DidLoseLayerTreeFrameSink(),
            ImplToMain::EmbedderNotification(notification) => {
                use CompositorEmbedderNotification as N;
                match notification {
                    N::PresentationPromiseSwapped {
                        request,
                        frame_token,
                        swap_time,
                    } => client.PresentationPromiseSwapped(request, frame_token, swap_time),
                    N::PresentationPromiseDidNotSwap {
                        request,
                        failure_time,
                    } => client.PresentationPromiseDidNotSwap(request, failure_time),
                    N::FrameNotProduced { ack, reason } => client.DidNotProduceFrame(ack, reason),
                    N::VideoBeginFrame { controller, args } => {
                        client.VideoBeginFrame(controller, args)
                    }
                    N::VideoNeedsBeginFrames { needs } => client.VideoNeedsBeginFrames(needs),
                    // Source: proxy_main.cc:619-622.
                    N::CompositorMetrics { results } => {
                        client.NotifyCompositorMetricsTrackerResults(results)
                    }
                }
            }
        }
    }

    /// Source: cc/trees/proxy_main.cc:174-580.
    // R11: removed in wave 2; the WebFrameWidget calls
    // `BeginMainFrameWithClient` with its LayerTreeHostClient.
    pub fn BeginMainFrame(
        &mut self,
        state: Box<BeginMainFrameAndCommitState>,
        layerize: &RefCell<LayerizeEngine>,
        features: &dyn PropertyTreeFeatures,
        client: &mut dyn MainFrameClient,
    ) -> MainFrameResult {
        self.BeginMainFrameWithClient(state, layerize, features, &mut LegacyFrameClient(client))
    }

    /// Source: cc/trees/proxy_main.cc:174-580. Translates `has_updates`
    /// (decision D3): UpdateLayers' result and the requested pipeline stage
    /// decide whether WillCommit produces a CommitState.
    pub fn BeginMainFrameWithClient(
        &mut self,
        state: Box<BeginMainFrameAndCommitState>,
        layerize: &RefCell<LayerizeEngine>,
        features: &dyn PropertyTreeFeatures,
        client: &mut dyn LayerTreeHostClient,
    ) -> MainFrameResult {
        let answer = self.RunBeginMainFrame(state, layerize, features, client);
        let mut post_trace = browser_tracing::span("layerize", "Layerize.ProxyMain.PostToImpl");
        // PAC scroll callbacks fired by the lifecycle's PAC update reach the
        // embedder in the same task (cc::ScrollCallbacks).
        DeliverScrollEffects(layerize, client);
        post_trace.set(
            "ready_to_commit",
            matches!(answer, MainFrameAnswer::ReadyToCommit { .. }) as u8 as f64,
        );
        match answer {
            MainFrameAnswer::ReadyToCommit {
                commit_state,
                lease,
                main_thread_start_time,
                scroll_and_viewport_changes_synced,
                commit_timeout,
            } => {
                let source_frame_number = commit_state.source_frame_number;
                // proxy_main.cc:550-560.
                self.endpoint.Post(MainToImpl::NotifyReadyToCommit {
                    lease,
                    commit_state,
                    main_thread_start_time,
                    scroll_and_viewport_changes_synced,
                    commit_timeout,
                });
                MainFrameResult::ReadyToCommit {
                    source_frame_number,
                }
            }
            MainFrameAnswer::Aborted {
                reason,
                main_thread_start_time,
                swap_promises,
                scroll_and_viewport_changes_synced,
            } => {
                self.endpoint.Post(MainToImpl::BeginMainFrameAborted {
                    reason,
                    main_thread_start_time,
                    swap_promises,
                    scroll_and_viewport_changes_synced,
                });
                MainFrameResult::Aborted(reason)
            }
        }
    }

    fn RunBeginMainFrame(
        &mut self,
        state: Box<BeginMainFrameAndCommitState>,
        layerize: &RefCell<LayerizeEngine>,
        features: &dyn PropertyTreeFeatures,
        client: &mut dyn LayerTreeHostClient,
    ) -> MainFrameAnswer {
        let mut state = *state;
        assert_eq!(
            self.endpoint.pipeline().current,
            CommitPipelineStage::NO_PIPELINE_STAGE,
            "ProxyMain::BeginMainFrame is not reentrant"
        );
        let main_thread_start_time = client.Now();
        // proxy_main.cc:233-241: the image decode callbacks run whether or
        // not this frame aborts, since the request ids travel only in
        // begin_main_frame_state (LayerTreeHost::ImageDecodesFinished,
        // layer_tree_host.cc:413-418). The callbacks run outside the engine
        // borrow.
        let finished_decodes = std::mem::take(&mut state.completed_image_decode_requests);
        if !finished_decodes.is_empty() {
            let callbacks = layerize.borrow_mut().TakeFinishedImageDecodes(finished_decodes);
            for (callback, succeeded) in callbacks {
                callback(succeeded);
            }
        }
        // proxy_main.cc:243-266.
        if !self.visible {
            return MainFrameAnswer::Aborted(
                CommitEarlyOutReason::kAbortedNotVisible,
                main_thread_start_time,
                false,
            );
        }
        // proxy_main.cc:268-271.
        {
            let mut pipeline = self.endpoint.pipeline();
            pipeline.final_stage = pipeline.max_requested;
            pipeline.max_requested = CommitPipelineStage::NO_PIPELINE_STAGE;
            pipeline.has_sent_urgent_commit_request = false;
        }
        // proxy_main.cc:273-303: deferred main frame updates skip the whole
        // pipeline and keep the requested stage.
        if layerize.borrow().MainFrameLifecycle().DeferMainFrameUpdates() {
            let mut pipeline = self.endpoint.pipeline();
            pipeline.deferred_final = pipeline.final_stage.max(pipeline.deferred_final);
            return MainFrameAnswer::Aborted(
                CommitEarlyOutReason::kAbortedDeferredMainFrameUpdate,
                main_thread_start_time,
                false,
            );
        }
        // proxy_main.cc:322-326.
        {
            let mut pipeline = self.endpoint.pipeline();
            pipeline.final_stage = pipeline.final_stage.max(pipeline.deferred_final);
            pipeline.deferred_final = CommitPipelineStage::NO_PIPELINE_STAGE;
            pipeline.current = CommitPipelineStage::ANIMATE_PIPELINE_STAGE;
        }
        let mut commit_timeout = false;
        let mut scroll_and_viewport_changes_synced = false;
        let apply_trace =
            browser_tracing::span("layerize", "Layerize.ProxyMain.ApplyImplChanges");
        // proxy_main.cc:328-335: StopDeferringCommits after the timeout
        // notifies LayerTreeHost::OnDeferCommitsChanged.
        let expired = layerize
            .borrow_mut()
            .MainFrameLifecycleMut()
            .Expire(main_thread_start_time);
        if let Some(reason) = expired {
            client.OnDeferCommitsChanged(false, reason);
            commit_timeout = true;
        }
        // proxy_main.cc:337-338.
        let blocking = std::mem::take(&mut self.block_on_next_commit);
        // proxy_main.cc:340-349: LayerTreeHost::ApplyCompositorChanges, whose
        // ApplyViewportChanges, cc::ScrollCallbacks and
        // UpdateCompositorScrollState reach the client in that order
        // (layer_tree_host.cc:1170-1246).
        let deferring = layerize.borrow().MainFrameLifecycle().IsDeferringCommits();
        if !deferring {
            let mut trace = browser_tracing::span(
                "layerize",
                "Layerize.LayerTreeHost.ApplyCompositorChanges",
            );
            trace.set("scrolls", state.commit_data.scrolls.len() as f64);
            let scale = layerize
                .borrow_mut()
                .ApplyCompositorChanges(&mut state.commit_data);
            drop(trace);
            if let Some(scale) = scale {
                client.ApplyViewportChanges(scale, &state.commit_data);
            }
            DeliverScrollEffects(layerize, client);
            scroll_and_viewport_changes_synced = true;
        }
        // proxy_main.cc:351-352.
        {
            let finished = {
                let _trace = browser_tracing::span(
                    "layerize",
                    "Layerize.LayerTreeHost.ApplyMutatorEvents",
                );
                layerize
                    .borrow_mut()
                    .ApplyMutatorEvents(state.mutator_events.take())
            };
            for completion in finished {
                client.NotifyScrollAnimationFinished(completion);
            }
        }
        drop(apply_trace);
        // proxy_main.cc:355-377: Blink's BeginMainFrame (animations, rAF)
        // and its lifecycle, including Paint and PaintArtifactCompositor::
        // Update (RequestMainFrameUpdate -> UpdateLayerTreeHost).
        client.BeginMainFrame(&state.begin_frame_args);
        client.UpdateLayerTreeHost();
        let mut main = layerize.borrow_mut();
        // proxy_main.cc:379-387.
        let skip_commit = main.MainFrameLifecycle().DeferMainFrameUpdates()
            || main.MainFrameLifecycle().IsDeferringCommits()
            || state.begin_frame_args.animate_only;
        if skip_commit {
            let mut pipeline = self.endpoint.pipeline();
            pipeline.current = CommitPipelineStage::NO_PIPELINE_STAGE;
            // proxy_main.cc:411-414.
            pipeline.deferred_final = pipeline.final_stage;
            return MainFrameAnswer::Aborted(
                CommitEarlyOutReason::kAbortedDeferredCommit,
                main_thread_start_time,
                scroll_and_viewport_changes_synced,
            );
        }
        // proxy_main.cc:434-460.
        let should_update_layers = {
            let mut pipeline = self.endpoint.pipeline();
            pipeline.current = CommitPipelineStage::UPDATE_LAYERS_PIPELINE_STAGE;
            pipeline.final_stage >= CommitPipelineStage::UPDATE_LAYERS_PIPELINE_STAGE
        };
        let updated = should_update_layers && {
            let mut trace = browser_tracing::span("layerize", "Layerize.ProxyMain.UpdateLayers");
            let updated = main.UpdateLayers(features);
            trace.set("updated", updated as u8 as f64);
            updated
        };
        let has_updates = {
            let mut pipeline = self.endpoint.pipeline();
            if updated {
                pipeline.final_stage = CommitPipelineStage::COMMIT_PIPELINE_STAGE;
            }
            // proxy_main.cc:466-470.
            pipeline.current = CommitPipelineStage::NO_PIPELINE_STAGE;
            pipeline.final_stage == CommitPipelineStage::COMMIT_PIPELINE_STAGE
        };
        let owner = PropertyTreesOwnerId::FromOwnerValue(self.next_property_owner);
        self.next_property_owner = self
            .next_property_owner
            .checked_add(1)
            .expect("native property-tree identity exhausted");
        // proxy_main.cc:472-478: MANUAL-reset completion; WillCommit stores
        // it and opens the protected sequence when it returns a CommitState.
        let completion = CompletionEvent::new();
        let will_commit = {
            let mut trace = browser_tracing::span("layerize", "Layerize.ProxyMain.WillCommit");
            trace.set("has_updates", has_updates as u8 as f64);
            main.WillCommit(has_updates, owner, completion.clone(), blocking)
        };
        let Some((mut commit_state, lease)) = will_commit else {
            // proxy_main.cc:480-521: kFinishedNoUpdates; from the embedder's
            // perspective the commit went through (LayerTreeHost::
            // CommitComplete, layer_tree_host.cc:552-576).
            completion.Signal();
            let source_frame_number = main.SourceFrameNumber();
            let page_scale_animation_completed = main.TakeDidCompleteScaleAnimation();
            drop(main);
            let finish = client.Now();
            NotifyCommitComplete(
                client,
                source_frame_number,
                CommitTimestamps {
                    start: TimeTicks::default(),
                    finish,
                },
                page_scale_animation_completed,
            );
            return MainFrameAnswer::Aborted(
                CommitEarlyOutReason::kFinishedNoUpdates,
                main_thread_start_time,
                true,
            );
        };
        commit_state.trace_id =
            crate::commit::commit_types::BeginMainFrameTraceId(state.trace_id as _);
        // block_on_next_commit_ (proxy_main.cc:563-564) is never set before
        // the input path wires SetInputResponsePending (decision D5); the
        // embedder would have to wait after posting the commit.
        debug_assert!(!blocking);
        MainFrameAnswer::ReadyToCommit {
            commit_state: Box::new(commit_state),
            lease,
            main_thread_start_time,
            scroll_and_viewport_changes_synced,
            commit_timeout,
        }
    }
}

/// LayerTreeHost::CommitComplete's client half (layer_tree_host.cc:571-576):
/// DidCommit, then DidCompletePageScaleAnimation when the impl half finished
/// a page-scale animation since the last commit.
fn NotifyCommitComplete(
    client: &mut dyn LayerTreeHostClient,
    source_frame_number: i32,
    timestamps: CommitTimestamps,
    page_scale_animation_completed: bool,
) {
    client.DidCommit(source_frame_number, timestamps);
    if page_scale_animation_completed {
        client.DidCompletePageScaleAnimation(source_frame_number);
    }
}

/// The cc::ScrollCallbacks PAC installed (and LayerTreeHostClient::
/// UpdateCompositorScrollState) for the scroll-tree changes just applied,
/// each a direct client call. The engine borrow ends before each call.
fn DeliverScrollEffects(layerize: &RefCell<LayerizeEngine>, client: &mut dyn LayerTreeHostClient) {
    loop {
        let effect = layerize.borrow().PopScrollEffect();
        let Some(effect) = effect else {
            return;
        };
        match effect {
            PacScrollEffect::DidUpdateCompositorScrollState(scroll_state) => {
                client.UpdateCompositorScrollState(scroll_state)
            }
            PacScrollEffect::DidCompositorScroll {
                sequence,
                element,
                offset,
                source,
                snap,
            } => client.DidCompositorScroll(sequence, element, offset, source, snap),
            PacScrollEffect::DidChangeScrollbarsHidden { element, hidden } => {
                client.DidChangeScrollbarsHidden(element, hidden)
            }
        }
    }
}

// R11: removed in wave 2 with `ProxyMainClient` / `MainFrameClient`. The
// direct client calls folded back into the coarse effect calls of the Page's
// current effect adapter, unchanged in meaning.
macro_rules! legacy_notifications {
    () => {
        fn BeginMainFrameNotExpectedSoon(&mut self) {
            self.0
                .ImplNotification(ImplToMain::BeginMainFrameNotExpectedSoon)
        }
        fn BeginMainFrameNotExpectedUntil(&mut self, time: TimeTicks) {
            self.0
                .ImplNotification(ImplToMain::BeginMainFrameNotExpectedUntil(time))
        }
        fn ApplyViewportChanges(&mut self, page_scale_factor: f32, data: &CompositorCommitData) {
            self.0.ApplyViewportChanges(page_scale_factor, data)
        }
        fn UpdateCompositorScrollState(&mut self, state: CompositorScrollState) {
            self.0
                .DidCompositorScroll(PacScrollEffect::DidUpdateCompositorScrollState(state))
        }
        fn DidCompositorScroll(
            &mut self,
            sequence: u64,
            element: ElementId,
            offset: PointF,
            source: ScrollSourceType,
            snap: Option<TargetSnapAreaElementIds>,
        ) {
            self.0.DidCompositorScroll(PacScrollEffect::DidCompositorScroll {
                sequence,
                element,
                offset,
                source,
                snap,
            })
        }
        fn DidChangeScrollbarsHidden(&mut self, element: ElementId, hidden: bool) {
            self.0
                .DidCompositorScroll(PacScrollEffect::DidChangeScrollbarsHidden { element, hidden })
        }
        fn NotifyScrollAnimationFinished(&mut self, completion: ScrollAnimationCompletion) {
            self.0.ScrollAnimationsFinished(vec![completion])
        }
        fn OnDeferMainFrameUpdatesChanged(&mut self, _deferred: bool) {}
        fn OnDeferCommitsChanged(&mut self, deferred: bool, reason: PaintHoldingReason) {
            self.0.CommitDeferralChanged(deferred, reason)
        }
        fn DidCommit(&mut self, source_frame_number: i32, timestamps: CommitTimestamps) {
            self.0.DidCommit(source_frame_number, timestamps)
        }
        fn DidCompletePageScaleAnimation(&mut self, _source_frame_number: i32) {
            self.0
                .ImplNotification(ImplToMain::DidCompletePageScaleAnimation)
        }
        fn DidCommitAndDrawFrame(&mut self, source_frame_number: i32) {
            self.0
                .ImplNotification(ImplToMain::DidCommitAndDrawFrame(source_frame_number))
        }
        fn DidPresentCompositorFrame(&mut self, frame_token: u32, details: &FrameTimingDetails) {
            self.0.ImplNotification(ImplToMain::DidPresentCompositorFrame {
                frame_token,
                feedback: details.clone(),
            })
        }
        fn DidLoseLayerTreeFrameSink(&mut self) {
            self.0.ImplNotification(ImplToMain::DidLoseLayerTreeFrameSink)
        }
        fn NotifyCompositorMetricsTrackerResults(&mut self, results: CustomTrackerResults) {
            self.0.ImplNotification(ImplToMain::EmbedderNotification(
                CompositorEmbedderNotification::CompositorMetrics { results },
            ))
        }
        fn DidNotProduceFrame(&mut self, ack: BeginFrameAck, reason: FrameSkippedReason) {
            self.0.ImplNotification(ImplToMain::EmbedderNotification(
                CompositorEmbedderNotification::FrameNotProduced { ack, reason },
            ))
        }
        fn PresentationPromiseSwapped(
            &mut self,
            request: u64,
            frame_token: u32,
            swap_time: TimeTicks,
        ) {
            self.0.ImplNotification(ImplToMain::EmbedderNotification(
                CompositorEmbedderNotification::PresentationPromiseSwapped {
                    request,
                    frame_token,
                    swap_time,
                },
            ))
        }
        fn PresentationPromiseDidNotSwap(&mut self, request: u64, failure_time: TimeTicks) {
            self.0.ImplNotification(ImplToMain::EmbedderNotification(
                CompositorEmbedderNotification::PresentationPromiseDidNotSwap {
                    request,
                    failure_time,
                },
            ))
        }
        fn VideoBeginFrame(&mut self, controller: u64, args: BeginFrameArgs) {
            self.0.ImplNotification(ImplToMain::EmbedderNotification(
                CompositorEmbedderNotification::VideoBeginFrame { controller, args },
            ))
        }
        fn VideoNeedsBeginFrames(&mut self, needs: bool) {
            self.0.ImplNotification(ImplToMain::EmbedderNotification(
                CompositorEmbedderNotification::VideoNeedsBeginFrames { needs },
            ))
        }
    };
}

// R11: removed in wave 2.
struct LegacyImplClient<'a>(&'a mut dyn ProxyMainClient);
impl LayerTreeHostClient for LegacyImplClient<'_> {
    fn Now(&self) -> TimeTicks {
        unreachable!("a ProxyImpl task other than BeginMainFrame reads no main clock")
    }
    fn BeginMainFrame(&mut self, _args: &BeginFrameArgs) {
        unreachable!("BeginMainFrame is the embedder's main-frame task")
    }
    fn UpdateLayerTreeHost(&mut self) {
        unreachable!("BeginMainFrame is the embedder's main-frame task")
    }
    legacy_notifications!();
}

// R11: removed in wave 2.
struct LegacyFrameClient<'a>(&'a mut dyn MainFrameClient);
impl LayerTreeHostClient for LegacyFrameClient<'_> {
    fn Now(&self) -> TimeTicks {
        self.0.Now()
    }
    // The Page's single lifecycle closure covers WidgetBase::BeginMainFrame
    // and UpdateVisualState together.
    fn BeginMainFrame(&mut self, args: &BeginFrameArgs) {
        self.0.UpdateRendering(args)
    }
    fn UpdateLayerTreeHost(&mut self) {}
    legacy_notifications!();
}
