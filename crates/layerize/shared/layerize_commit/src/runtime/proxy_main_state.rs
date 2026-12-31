//! The ProxyMain members the LayerTreeHost's cc::Proxy reaches
//! (cc/trees/proxy_main.h:38-270).
//!
//! cc's LayerTreeHost holds its Proxy (`LayerTreeHost::proxy_`) and calls
//! SetNeedsCommit / SetNeedsUpdateLayers / SetNeedsAnimate on it from inside
//! the main-frame lifecycle. The main host and the main layers live below,
//! in `layerize_layer_tree`, and reach this state only through that cc::Proxy
//! interface (`ProxyMainSink`, implemented below), as cc/trees/proxy_main.h
//! sits above layer_tree_host.h; ProxyMain itself (the BeginMainFrame driver,
//! `layerize::host::ProxyMain`) reads and updates the pipeline stages
//! through [`ProxyMainState::pipeline`].
use crate::{
    main_callbacks::TaskRunner,
    main_effects::MainHostEffect,
    proxy::{CommitPipelineStage, MainToImpl, ProxyTaskQueue},
    runtime::layer_tree_host_proxy::ProxyMainSink,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard,
};

/// Source: proxy_main.h:211-225 max_requested_pipeline_stage_,
/// current_pipeline_stage_, final_pipeline_stage_,
/// deferred_final_pipeline_stage_. Shared with the LayerTreeHost's
/// cc::Proxy, which calls SetNeedsCommit / SetNeedsUpdateLayers from inside
/// the main-frame lifecycle (PaintArtifactCompositor::Update, Layer setters).
pub struct PipelineState {
    pub max_requested: CommitPipelineStage,
    pub current: CommitPipelineStage,
    pub final_stage: CommitPipelineStage,
    pub deferred_final: CommitPipelineStage,
    pub has_sent_urgent_commit_request: bool,
}

/// The ProxyMain state the LayerTreeHost's Proxy (LayerTreeHost::proxy_)
/// reaches. It is not a Chromium class of its own: it holds the part of
/// ProxyMain (proxy_main.h:38-270) that LayerTreeHost reaches through proxy_:
/// the request bits of the pipeline and the posted impl tasks. It is the
/// owner-thread identity of the main LayerTreeHost
/// (LayerTreeHost::IsOwnerThread, layer_tree_host.cc:329-332).
pub struct ProxyMainState {
    to_impl: ProxyTaskQueue<MainToImpl>,
    pipeline: Mutex<PipelineState>,
    // LayerTreeHost::visible_ (layer_tree_host.h:1109 `bool visible_ =
    // false;`), set through ProxyMain::SetVisible.
    visible: AtomicBool,
    owner: std::thread::ThreadId,
    task_runner: TaskRunner,
    trace: Arc<dyn Fn(bool) + Send + Sync>,
}

impl ProxyMainState {
    pub fn new(
        to_impl: ProxyTaskQueue<MainToImpl>,
        task_runner: TaskRunner,
        trace: Arc<dyn Fn(bool) + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            to_impl,
            pipeline: Mutex::new(PipelineState {
                max_requested: CommitPipelineStage::NO_PIPELINE_STAGE,
                current: CommitPipelineStage::NO_PIPELINE_STAGE,
                final_stage: CommitPipelineStage::NO_PIPELINE_STAGE,
                deferred_final: CommitPipelineStage::NO_PIPELINE_STAGE,
                has_sent_urgent_commit_request: false,
            }),
            // The impl Scheduler also starts invisible; the widget's first
            // SetVisible(true) (WidgetBase::WasShown) posts SetVisibleOnImpl,
            // without which the Scheduler never sends a BeginMainFrame.
            visible: AtomicBool::new(false),
            owner: std::thread::current().id(),
            task_runner,
            trace,
        })
    }
    pub fn pipeline(&self) -> MutexGuard<'_, PipelineState> {
        self.pipeline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Whether the impl half runs on this sequence (the in-process
    /// `ProxyTaskQueue` of a single-sequence embedding); ProxyMain::Stop
    /// reads it.
    pub fn ImplQueueIsInProcess(&self) -> bool {
        self.to_impl.IsInProcess()
    }
    pub fn Post(&self, task: MainToImpl) {
        // A stopped impl sequence drops the task; its completion guards and
        // commit lease signal as abandoned.
        let _ = self.to_impl.PostTask(task);
    }
    /// Source: cc/trees/proxy_main.cc:1112-1144. The throttling-related
    /// unthrottle bits are not translated (`unthrottle_next` stays false,
    /// as before S1b-7).
    fn SendCommitRequestToImplThreadIfNeeded(
        &self,
        required_stage: CommitPipelineStage,
        urgent: bool,
    ) -> bool {
        debug_assert_ne!(required_stage, CommitPipelineStage::NO_PIPELINE_STAGE);
        {
            let mut pipeline = self.pipeline();
            let already_posted = pipeline.max_requested != CommitPipelineStage::NO_PIPELINE_STAGE;
            pipeline.max_requested = pipeline.max_requested.max(required_stage);
            if already_posted && (!urgent || pipeline.has_sent_urgent_commit_request) {
                return false;
            }
            pipeline.has_sent_urgent_commit_request |= urgent;
        }
        self.Post(MainToImpl::SetNeedsCommit {
            urgent,
            unthrottle_next: false,
        });
        true
    }
    /// Source: cc/trees/proxy_main.cc:715-723 (ProxyMain::SetNeedsAnimate).
    pub fn SetNeedsAnimate(&self, urgent: bool) {
        self.SendCommitRequestToImplThreadIfNeeded(
            CommitPipelineStage::ANIMATE_PIPELINE_STAGE,
            urgent,
        );
    }
    /// Source: cc/trees/proxy_main.cc:725-739.
    pub fn SetNeedsUpdateLayers(&self) {
        {
            let mut pipeline = self.pipeline();
            if pipeline.current == CommitPipelineStage::ANIMATE_PIPELINE_STAGE {
                pipeline.final_stage = pipeline
                    .final_stage
                    .max(CommitPipelineStage::UPDATE_LAYERS_PIPELINE_STAGE);
                return;
            }
        }
        self.SendCommitRequestToImplThreadIfNeeded(
            CommitPipelineStage::UPDATE_LAYERS_PIPELINE_STAGE,
            false,
        );
    }
    /// Source: cc/trees/proxy_main.cc:741-756.
    pub fn SetNeedsCommit(&self, urgent: bool) {
        {
            let mut pipeline = self.pipeline();
            if pipeline.current == CommitPipelineStage::ANIMATE_PIPELINE_STAGE {
                pipeline.final_stage = pipeline
                    .final_stage
                    .max(CommitPipelineStage::COMMIT_PIPELINE_STAGE);
                return;
            }
        }
        self.SendCommitRequestToImplThreadIfNeeded(
            CommitPipelineStage::COMMIT_PIPELINE_STAGE,
            urgent,
        );
    }
    /// Source: cc/trees/proxy_main.cc:895-899 (ProxyMain::CommitRequested).
    pub fn CommitRequested(&self) -> bool {
        let pipeline = self.pipeline();
        pipeline.current != CommitPipelineStage::NO_PIPELINE_STAGE
            || pipeline.max_requested == CommitPipelineStage::COMMIT_PIPELINE_STAGE
    }
    /// Source: cc/trees/proxy_main.cc:701-706 (LayerTreeHost::SetVisible,
    /// layer_tree_host.cc:920-932): an unchanged visibility posts nothing.
    /// The widget may call it while ProxyMain runs BeginMainFrame; that
    /// frame already read its visibility (proxy_main.cc:243-266).
    pub fn SetVisible(&self, visible: bool) {
        if self.visible.swap(visible, Ordering::Relaxed) == visible {
            return;
        }
        self.Post(MainToImpl::SetVisible(visible));
    }
    /// LayerTreeHost::IsVisible.
    pub fn IsVisible(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
    }
}

/// The LayerTreeHost -> Proxy calls of the main host (cc::Proxy, implemented
/// by ProxyMain; cc/trees/layer_tree_host.cc:321-337,520-547,835-849,877-880).
impl ProxyMainState {
    pub fn RunsTasksInCurrentSequence(&self) -> bool {
        // Every ProtectedSequence field access of a main Layer asks this
        // (LayerTreeHost::IsOwnerThread, layer_tree_host.cc:328-331). Read the
        // calling thread's id from thread-local storage instead of cloning the
        // current `Thread` handle on each access.
        thread_local! {
            static CURRENT_THREAD: std::thread::ThreadId = std::thread::current().id();
        }
        CURRENT_THREAD.with(|current| *current == self.owner)
    }
    pub fn PostEffect(&self, effect: MainHostEffect) {
        match effect {
            MainHostEffect::NeedsUpdateLayers => self.SetNeedsUpdateLayers(),
            MainHostEffect::NeedsCommit { urgent } => self.SetNeedsCommit(urgent),
            // Source: cc/trees/proxy_main.cc:767-774 SetTargetLocalSurfaceId,
            // 1196-1201 NotifyNewLocalSurfaceIdExpectedWhilePaused.
            MainHostEffect::SetTargetLocalSurfaceId(id) => {
                self.Post(MainToImpl::SetTargetLocalSurfaceId(id))
            }
            MainHostEffect::NewLocalSurfaceIdExpectedWhilePaused => {
                self.Post(MainToImpl::NotifyNewLocalSurfaceIdExpectedWhilePaused)
            }
            // Source: cc/trees/layer_tree_host.cc:820-848: SetNeedsAnimate /
            // SetNeedsUpdateLayers / SetNeedsCommit call the LayerTreeHost's
            // own `events_metrics_manager_.SaveActiveEventMetrics()`, which
            // moves the metrics of the active EventsMetricsManager::
            // ScopedMonitor into the saved list. No embedder sees it. The
            // main host opens no ScopedMonitor (Blink's
            // WidgetInputHandlerManager monitors are not translated on the
            // main side), so there is nothing to save.
            MainHostEffect::SaveActiveEventMetrics => {}
            // Source: cc/trees/layer_tree_host.cc:538-546
            // (UpdateDeferMainFrameUpdateInternal) -> proxy_->
            // SetDeferMainFrameUpdate(MainFrameUpdatesAreDeferred()). Its
            // only caller, SetLocalSurfaceIdFromParent (layer_tree_host.cc:
            // 1757-1776), has just stored a valid parent LocalSurfaceId,
            // and the main host takes no ScopedDeferMainFrameUpdate
            // (defer_main_frame_update_count_ stays 0): the recomputed value
            // equals ProxyMain's current request, so
            // ProxyMain::SetDeferMainFrameUpdate returns unchanged
            // (proxy_main.cc:792-795). Embedder deferral goes through
            // `ProxyMain::SetDeferMainFrameUpdate` directly.
            MainHostEffect::UpdateDeferMainFrameUpdate => {}
        }
    }
    pub fn TraceCommitRequest(&self, urgent: bool) {
        (self.trace)(urgent)
    }
    pub fn MainThreadTaskRunner(&self) -> TaskRunner {
        self.task_runner.clone()
    }
}

/// The cc::Proxy interface of the main LayerTreeHost (cc/trees/proxy.h:40-164),
/// which ProxyMain implements (cc/trees/proxy_main.h:38-41).
impl ProxyMainSink for ProxyMainState {
    fn OwnerThread(&self) -> std::thread::ThreadId {
        self.owner
    }
    fn PostEffect(&self, effect: MainHostEffect) {
        ProxyMainState::PostEffect(self, effect)
    }
    fn TraceCommitRequest(&self, urgent: bool) {
        ProxyMainState::TraceCommitRequest(self, urgent)
    }
    fn MainThreadTaskRunner(&self) -> TaskRunner {
        ProxyMainState::MainThreadTaskRunner(self)
    }
}

#[test]
fn commit_lease_changes_the_owner_role_only_on_a_shared_sequence() {
    use crate::{
        completion_event::CompletionEvent, main_callbacks::ResultTaskRunner,
        runtime::layer_tree_host_proxy::Proxy,
    };
    struct NoTasks;
    impl ResultTaskRunner for NoTasks {
        fn PostTask(&self, _: Box<dyn FnOnce() + Send>) {
            unreachable!()
        }
    }

    let host = |queue: ProxyTaskQueue<MainToImpl>| {
        let shared = queue.IsInProcess();
        let sink = ProxyMainState::new(queue, Arc::new(NoTasks), Arc::new(|_| {}));
        let proxy = Proxy::new(sink, shared);
        let done = CompletionEvent::new();
        proxy.BeginProtectedSequence(done.clone());
        (proxy, done)
    };

    let (shared, done) = host(ProxyTaskQueue::default());
    {
        let _lease = shared.EnterCommitLease();
        assert!(!shared.IsMainThread());
    }
    assert!(shared.IsMainThread());
    done.Signal();

    let (threaded, done) = host(ProxyTaskQueue::Posting(Arc::new(Err)));
    std::thread::scope(|scope| {
        let (entered, ready) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let proxy = &threaded;
        scope.spawn(move || {
            {
                let _lease = proxy.EnterCommitLease();
                entered.send(proxy.IsMainThread()).unwrap();
                wait.recv().unwrap();
            }
            done.Signal();
        });
        let impl_is_main = ready.recv().unwrap();
        let owner_is_main = threaded.IsMainThread();
        release.send(()).unwrap();
        threaded.WaitForCommitCompletion();
        assert!(!impl_is_main);
        assert!(owner_is_main);
    });
}
