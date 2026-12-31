//! ProxyImpl: the impl-thread half of cc's threaded Proxy
//! (cc/trees/proxy_impl.{h,cc} at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! As in Chromium, the impl owner of LayerTreeHostImpl and the Scheduler
//! client is ProxyImpl; here that is `EngineCore`, whose SchedulerClient
//! callbacks touch only impl state. Main-thread work is posted to ProxyMain
//! (ProxyMain, on the document thread) as `ImplToMain`
//! tasks; ProxyMain's `MainToImpl` tasks arrive through `RunMainThreadTask`.
use super::engine_core::EngineCore;
use compositor_scheduler::begin_frame::BeginFrameArgs;
use compositor_trees::cc::trees::client_layer_tree_host_impl::services::ClientHostContext;
use compositor_trees::cc::trees::layer_tree_host_impl::services::HostImplContext;
use crate::cc::scheduler::commit_earlyout_reason::CommitEarlyOutReason;
use crate::cc::scheduler::scheduler::Scheduler;
use crate::performance::CompositorPackage;
use crate::performance::Span;
use layerize_commit::{
    commit_state::{CommitState, CommitTimestamps},
    completion_event::CompletionEvent,
    proxy::{
        BeginMainFrameAndCommitState, ImplToMain, MainToImpl, ProtectedCommitLease,
        ProxyTaskQueue,
    },
};

/// Ensures that the commit CompletionEvent is always signaled.
/// Source: cc/trees/proxy_impl.cc:81-120. Rust extension (S1b-2): a commit
/// dropped before FinishCommit ran signals the event as abandoned.
pub(crate) struct ScopedCommitCompletionEvent {
    source_frame_number: i32,
    event: Option<CompletionEvent>,
    commit_timestamps: CommitTimestamps,
    notify_main: bool,
    main_thread_task_runner: ProxyTaskQueue<ImplToMain>,
    finished: bool,
}
impl ScopedCommitCompletionEvent {
    fn new(
        source_frame_number: i32,
        event: CompletionEvent,
        start_time: compositor_scheduler::TimeTicks,
        main_thread_task_runner: ProxyTaskQueue<ImplToMain>,
        notify_main: bool,
    ) -> Self {
        Self {
            source_frame_number,
            event: Some(event),
            commit_timestamps: CommitTimestamps {
                start: start_time,
                finish: Default::default(),
            },
            notify_main,
            main_thread_task_runner,
            finished: false,
        }
    }
    fn SetFinishTime(&mut self, finish_time: compositor_scheduler::TimeTicks) {
        self.commit_timestamps.finish = finish_time;
        self.finished = true;
    }
}
impl Drop for ScopedCommitCompletionEvent {
    fn drop(&mut self) {
        if let Some(event) = self.event.take() {
            if self.finished {
                event.Signal();
            } else {
                event.SignalAbandoned();
            }
        }
        if self.notify_main {
            let _ = self
                .main_thread_task_runner
                .PostTask(ImplToMain::DidCompleteCommit {
                    source_frame_number: self.source_frame_number,
                    timestamps: self.commit_timestamps,
                });
        }
    }
}

/// Source: cc/trees/proxy_impl.h:243-261. The protected lease is the
/// `unsafe_state` pointer; `commit_timestamps` is not translated because
/// the main thread does not block on the commit (decision D5).
struct DataForCommit {
    commit_completion_event: ScopedCommitCompletionEvent,
    commit_state: Box<CommitState>,
    unsafe_state: ProtectedCommitLease,
}

/// The ProxyImpl members that are not LayerTreeHostImpl or Scheduler
/// (proxy_impl.h:225-290).
pub(crate) struct ProxyImpl {
    main_thread_task_runner: ProxyTaskQueue<ImplToMain>,
    data_for_commit: Option<DataForCommit>,
    activation_completion_event: Option<ScopedCommitCompletionEvent>,
    main_wants_defer_begin_main_frame: bool,
    impl_wants_defer_begin_main_frame: bool,
}
impl ProxyImpl {
    pub(crate) fn new(main_thread_task_runner: ProxyTaskQueue<ImplToMain>) -> Self {
        Self {
            main_thread_task_runner,
            data_for_commit: None,
            activation_completion_event: None,
            main_wants_defer_begin_main_frame: false,
            impl_wants_defer_begin_main_frame: false,
        }
    }
    pub(crate) fn HasDataForCommit(&self) -> bool {
        self.data_for_commit.is_some()
    }
    /// ProxyImpl destruction (proxy_impl.cc:139-170): a ready commit and a
    /// commit held for activation release the main thread.
    pub(crate) fn DropCommits(&mut self) {
        self.data_for_commit = None;
        self.activation_completion_event = None;
    }
    // Source: cc/trees/proxy_impl.cc ShouldDeferBeginMainFrame.
    fn ShouldDeferBeginMainFrame(&self) -> bool {
        self.main_wants_defer_begin_main_frame || self.impl_wants_defer_begin_main_frame
    }
    pub(crate) fn PostToMain(&self, task: ImplToMain) {
        // A stopped main thread drops the task.
        let _ = self.main_thread_task_runner.PostTask(task);
    }
}

impl EngineCore {
    /// Runs one ProxyMain -> ProxyImpl task. Initialize and Stop are run by
    /// the embedder that owns this engine (construction and Shutdown).
    pub(crate) fn RunMainThreadTask(&mut self, task: MainToImpl, scheduler: &mut Scheduler) {
        match task {
            MainToImpl::NotifyReadyToCommit {
                lease,
                commit_state,
                main_thread_start_time,
                scroll_and_viewport_changes_synced,
                commit_timeout,
            } => self.NotifyReadyToCommitOnImpl(
                lease,
                commit_state,
                main_thread_start_time,
                scroll_and_viewport_changes_synced,
                commit_timeout,
                scheduler,
            ),
            MainToImpl::BeginMainFrameAborted {
                reason,
                main_thread_start_time,
                swap_promises,
                scroll_and_viewport_changes_synced,
            } => self.BeginMainFrameAbortedOnImpl(
                reason,
                main_thread_start_time,
                swap_promises,
                scroll_and_viewport_changes_synced,
                scheduler,
            ),
            // Source: proxy_impl.cc:294-298 -> SetNeedsCommitOnImplThread.
            MainToImpl::SetNeedsCommit {
                urgent,
                unthrottle_next,
            } => scheduler.SetNeedsBeginMainFrame(urgent, unthrottle_next, self),
            MainToImpl::SetDeferBeginMainFrame(defer) => {
                self.SetDeferBeginMainFrameFromMain(defer, scheduler)
            }
            // Source: proxy_impl.cc:325-329.
            MainToImpl::SetVisible(visible) => {
                self.SetHostVisible(visible);
                scheduler.SetVisible(visible, self);
            }
            MainToImpl::SetNeedsRedraw(_) => {
                self.SetFullViewportDamage();
                scheduler.SetNeedsRedraw(self);
            }
            MainToImpl::SetTargetLocalSurfaceId(id) => self
                .host
                .as_mut()
                .unwrap()
                .BaseMutable()
                .SetTargetLocalSurfaceId(
                    &id,
                    &mut HostImplContext {
                        services: &mut self.services,
                    },
                ),
            MainToImpl::NotifyNewLocalSurfaceIdExpectedWhilePaused => self
                .host
                .as_mut()
                .unwrap()
                .BaseMutable()
                .NotifyNewLocalSurfaceIdExpectedWhilePaused(&mut HostImplContext {
                    services: &mut self.services,
                }),
            MainToImpl::Initialize { .. } | MainToImpl::Stop { .. } => {
                unreachable!("the embedder runs Initialize and Stop")
            }
            MainToImpl::SetPauseRendering { .. }
            | MainToImpl::SetMutator(_)
            | MainToImpl::QueueImageDecode { .. } => {
                unreachable!("ProxyMain does not post this task yet")
            }
        }
    }

    /// Source: cc/trees/proxy_impl.cc:801-848.
    pub(crate) fn SendBeginMainFrame(&mut self, args: &BeginFrameArgs) {
        // proxy_impl.cc:812-815.
        let next_bmf = self.proxy_impl.data_for_commit.is_some();
        let host = self.host.as_mut().expect("resident Host").BaseMutable();
        let mut context = HostImplContext {
            services: &mut self.services,
        };
        let commit_data = host.ProcessCompositorDeltasForPipeline(next_bmf, &mut context);
        let mutator_events = host.TakeMutatorEvents(&mut context);
        // proxy_impl.cc:818-821: the explicit image decodes finished since
        // the last BeginMainFrame (LayerTreeHost::ImageDecodesFinished on
        // the main side runs their callbacks).
        let completed_image_decode_requests = host.TakeCompletedImageDecodeRequests();
        let state = BeginMainFrameAndCommitState {
            begin_frame_args: args.clone(),
            commit_data,
            completed_image_decode_requests,
            mutator_events,
            active_sequence_trackers: 0,
            // cc/trees/proxy_impl.cc:823-824. A hidden widget can lose
            // scrollbar resources even when Viz keeps its last frame.
            evicted_ui_resources: host.EvictedUIResourcesExist(),
            trace_id: args.trace_id,
            consecutive_no_damage_main_frames: 0,
        };
        self.proxy_impl
            .PostToMain(ImplToMain::BeginMainFrame(Box::new(state)));
        if !host.settings().is_layer_tree_for_ui {
            use browser_tracing::timeline as tl;
            tl::instant(tl::FRAMES, "RequestMainThreadFrame", &|| tl::json!({"layerTreeId":host.id()}));
        }
    }

    /// Source: cc/trees/proxy_impl.cc:425-493.
    pub(crate) fn NotifyReadyToCommitOnImpl(
        &mut self,
        mut unsafe_state: ProtectedCommitLease,
        commit_state: Box<CommitState>,
        main_thread_start_time: compositor_scheduler::TimeTicks,
        scroll_and_viewport_changes_synced: bool,
        commit_timeout: bool,
        scheduler: &mut Scheduler,
    ) {
        assert!(self.proxy_impl.data_for_commit.is_none());
        debug_assert!(scheduler.CommitPending());
        // proxy_impl.cc:440.
        scheduler.NotifyBeginMainFrameStarted(main_thread_start_time);
        let start_time = self.services.core.MonotonicTimeNow();
        let query = self.scheduler_queries.Enter(scheduler.IsReadyToActivate());
        self.host.as_mut().unwrap().ReadyToCommit(
            scroll_and_viewport_changes_synced,
            None,
            commit_timeout,
            &mut ClientHostContext {
                services: &mut self.services,
            },
        );
        drop(query);
        let notify_main = !unsafe_state.IsBlocking();
        self.proxy_impl.data_for_commit = Some(DataForCommit {
            commit_completion_event: ScopedCommitCompletionEvent::new(
                commit_state.source_frame_number,
                unsafe_state.TakeCompletion(),
                start_time,
                self.proxy_impl.main_thread_task_runner.clone(),
                notify_main,
            ),
            commit_state,
            unsafe_state,
        });
        scheduler.NotifyReadyToCommit(None, self);
        // proxy_impl.cc:488-492: deltas the main thread did not apply
        // (deferred commits) need another BeginMainFrame.
        if !scroll_and_viewport_changes_synced {
            scheduler.SetNeedsBeginMainFrame(false, false, self);
        }
    }

    /// Source: cc/trees/proxy_impl.cc:306-323.
    pub(crate) fn BeginMainFrameAbortedOnImpl(
        &mut self,
        reason: CommitEarlyOutReason,
        main_thread_start_time: compositor_scheduler::TimeTicks,
        swap_promises: Vec<Box<super::host_owners::SwapPromise>>,
        scroll_and_viewport_changes_synced: bool,
        scheduler: &mut Scheduler,
    ) {
        debug_assert!(scheduler.CommitPending());
        // proxy_impl.cc:318.
        scheduler.NotifyBeginMainFrameStarted(main_thread_start_time);
        let args = scheduler.last_dispatched_begin_main_frame_args().clone();
        let next_bmf = self.proxy_impl.data_for_commit.is_some();
        self.host.as_mut().unwrap().BeginMainFrameAborted(
            reason,
            swap_promises,
            &args,
            next_bmf,
            scroll_and_viewport_changes_synced,
            &mut ClientHostContext {
                services: &mut self.services,
            },
        );
        scheduler.BeginMainFrameAborted(reason, self);
    }

    /// Source: cc/trees/proxy_impl.cc:868-899. The live main synchronization
    /// context borrows the very same resident ThreadUnsafeCommitState through
    /// the protected lease posted with ReadyToCommit.
    pub(crate) fn ScheduledActionCommitOnImpl(&mut self) {
        let _trace = Span(CompositorPackage::Tree, "Compositor.Tree.Commit");
        let DataForCommit {
            mut commit_completion_event,
            mut commit_state,
            mut unsafe_state,
        } = self
            .proxy_impl
            .data_for_commit
            .take()
            .expect("source ready-to-commit state");
        let committed_source_frame_number = commit_state.source_frame_number;
        let host = self.host.as_mut().unwrap();
        let mut context = ClientHostContext {
            services: &mut self.services,
        };
        host.BeginCommit(
            commit_state.source_frame_number,
            commit_state.trace_id,
            &mut context,
        );
        let trace = unsafe_state.PaintServices().clone();
        unsafe_state.WithCommitContext(|unsafe_state, layer, main_host| {
            let mut main_context = super::sync::MainSynchronizationContext {
                main: layer,
                host: main_host,
                trace: trace.as_ref(),
            };
            host.FinishCommit(
                &*self.engines.tree_sync,
                &mut commit_state,
                unsafe_state,
                &mut main_context,
                &mut context,
            );
        });
        let finish_time = self.services.core.MonotonicTimeNow();
        commit_completion_event.SetFinishTime(finish_time);
        drop(unsafe_state);
        if commit_state.commit_waits_for_activation {
            // For some layer types in impl-side painting, the commit is held
            // until the sync tree is activated.
            self.proxy_impl.activation_completion_event = Some(commit_completion_event);
        } else {
            // Signals the completion and posts DidCompleteCommit.
            drop(commit_completion_event);
        }
        self.last_committed_source_frame_number = Some(committed_source_frame_number);
    }

    /// Source: cc/trees/proxy_impl.cc DidActivateSyncTree (:660-668).
    pub(crate) fn DidActivateSyncTreeOnImpl(&mut self) {
        self.proxy_impl.activation_completion_event = None;
    }

    /// Source: cc/trees/proxy_impl.cc SetDeferBeginMainFrameFromMain.
    fn SetDeferBeginMainFrameFromMain(&mut self, defer_begin_main_frame: bool, scheduler: &mut Scheduler) {
        let was_deferring = self.proxy_impl.ShouldDeferBeginMainFrame();
        self.proxy_impl.main_wants_defer_begin_main_frame = defer_begin_main_frame;
        let should_defer = self.proxy_impl.ShouldDeferBeginMainFrame();
        if was_deferring != should_defer {
            scheduler.SetDeferBeginMainFrame(should_defer, self);
        }
    }

    /// Source: cc/trees/proxy_impl.cc SetDeferBeginMainFrameFromImpl.
    pub(crate) fn SetDeferBeginMainFrameFromImpl(
        &mut self,
        defer_begin_main_frame: bool,
        scheduler: &mut Scheduler,
    ) {
        let was_deferring = self.proxy_impl.ShouldDeferBeginMainFrame();
        self.proxy_impl.impl_wants_defer_begin_main_frame = defer_begin_main_frame;
        let should_defer = self.proxy_impl.ShouldDeferBeginMainFrame();
        if was_deferring != should_defer {
            scheduler.SetDeferBeginMainFrame(should_defer, self);
        }
    }
}
