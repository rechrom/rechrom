//! The thread-crossing halves of a dedicated worker: Chromium
//! ThreadedMessagingProxyBase + DedicatedWorkerMessagingProxy (the parent
//! side, core/workers/threaded_messaging_proxy_base.cc and
//! dedicated_worker_messaging_proxy.cc) and DedicatedWorkerObjectProxy (the
//! worker side, dedicated_worker_object_proxy.cc).
//!
//! Chromium posts cross-thread tasks: the parent posts
//! ProcessMessageFromWorkerObject to the worker thread's kPostedMessage
//! task runner, the worker posts PostMessageToWorkerObject /
//! DispatchErrorEvent / DidFailToFetchScript to the parent's task runners
//! (GetParentExecutionContextTaskRunners, dedicated_worker_object_proxy.cc:
//! 64-128). Here the worker thread's task runner is an `mpsc` channel its
//! event loop blocks on ([`WorkerTask`]); a post to the parent queues the
//! [`ParentTask`]'s data in [`WorkerChannels`] and wakes the document thread
//! through the Page's wake (`WorkerThreadHost::DocumentThreadWake`, the wake
//! network completions use). The Window takes the queue as a cross-thread
//! task source at the start of its next turn and runs one parent task per
//! posted entry: never synchronously, never polled.
//!
//! Only owned values cross: a message is its SerializedScriptValue storage
//! bytes (ArrayBuffer transfer contents travel inside them) and the
//! cross-thread pipe ends of the MessagePorts transferred with it
//! ([`CrossThreadPortEnd`]). A port's pipe wakes the worker loop through
//! the worker thread's task runner ([`WorkerChannels::WakeWorker`]).

use crate::workers::cross_thread_port::CrossThreadPortEnd;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

/// BlinkTransferableMessage as it crosses threads: the serialized value
/// (SerializedScriptValue storage, transferred ArrayBuffer contents
/// included) and the transferred MessagePorts' pipe ends (`ports`, the
/// MessagePortChannels). User activation is not carried.
pub struct TransferableMessage {
    pub message: Arc<[u8]>,
    pub ports: Vec<CrossThreadPortEnd>,
}

/// SourceLocation as it crosses threads (CrossThreadSourceLocation).
#[derive(Clone, Debug, Default)]
pub struct CrossThreadSourceLocation {
    pub url: String,
    pub line: u32,
    pub column: u32,
}

/// A task the worker posts to its parent's task runners.
pub enum ParentTask {
    /// DedicatedWorkerObjectProxy::PostMessageToWorkerObject
    /// (dedicated_worker_object_proxy.cc:64-72, TaskType::kPostedMessage)
    /// -> DedicatedWorkerMessagingProxy::PostMessageToWorkerObject.
    Message(TransferableMessage),
    /// DedicatedWorkerObjectProxy::ReportException
    /// (dedicated_worker_object_proxy.cc:101-112) ->
    /// DedicatedWorkerMessagingProxy::DispatchErrorEvent.
    Error {
        message: String,
        location: CrossThreadSourceLocation,
    },
    /// DedicatedWorkerObjectProxy::DidFailToFetchClassicScript
    /// (dedicated_worker_object_proxy.cc:114-120) ->
    /// DedicatedWorkerMessagingProxy::DidFailToFetchScript.
    ScriptFetchFailed,
}

/// A task the parent posts to the worker thread.
pub enum WorkerTask {
    /// DedicatedWorkerObjectProxy::ProcessMessageFromWorkerObject
    /// (dedicated_worker_object_proxy.cc:74-79) -> WorkerGlobalScope::
    /// ReceiveMessage.
    Message(TransferableMessage),
    /// A MessagePort pipe of the worker received a message or its peer
    /// closed: the worker loop wakes and takes it in its own task (the
    /// port connector's post to the worker's kPostedMessage task runner).
    Wake,
    /// A BeginFrame of the parent's frame (BeginFrameProvider::OnBeginFrame
    /// -> WorkerAnimationFrameProvider::BeginFrame): the worker's animation
    /// frame callbacks run at this frame time, then its OffscreenCanvases
    /// push their frames. Posted only while the worker asked for one
    /// ([`WorkerChannels::SetNeedsBeginFrame`]).
    BeginFrame(std::time::Instant),
}

/// Wakes the parent's document thread (the embedding's event loop wake,
/// callable from any thread).
pub type ParentThreadWake = Arc<dyn Fn() + Send + Sync>;

/// The state both threads of one worker share: the parent's task queue for
/// this worker, the termination request (WorkerThread::Terminate's
/// `requested_to_terminate_`), the thread's exit and the parent thread's
/// wake.
pub struct WorkerChannels {
    to_parent: Mutex<VecDeque<ParentTask>>,
    terminate_requested: Arc<AtomicBool>,
    exited: AtomicBool,
    wake_parent: ParentThreadWake,
    /// The worker thread's task runner, for wakes from the worker's
    /// MessagePort pipes; dropped on termination so the runner closes.
    worker_wake: Mutex<Option<mpsc::Sender<WorkerTask>>>,
    /// BeginFrameProvider::RequestBeginFrame: the worker wants the parent's
    /// next BeginFrame (a requestAnimationFrame callback is registered).
    needs_begin_frame: AtomicBool,
}

impl WorkerChannels {
    pub fn new(wake_parent: ParentThreadWake) -> Arc<Self> {
        Arc::new(Self {
            to_parent: Mutex::new(VecDeque::new()),
            terminate_requested: Arc::new(AtomicBool::new(false)),
            exited: AtomicBool::new(false),
            wake_parent,
            worker_wake: Mutex::new(None),
            needs_begin_frame: AtomicBool::new(false),
        })
    }
    /// BeginFrameProvider::RequestBeginFrame (the worker thread's side):
    /// the parent's frame scheduling sees the request at its next turn,
    /// which the parent thread's wake starts.
    pub fn SetNeedsBeginFrame(&self) {
        if !self.needs_begin_frame.swap(true, Ordering::AcqRel) {
            (self.wake_parent)();
        }
    }
    /// Whether the worker waits for a BeginFrame.
    pub fn NeedsBeginFrame(&self) -> bool {
        self.needs_begin_frame.load(Ordering::Acquire) && !self.IsRequestedToTerminate()
    }
    /// The parent's BeginFrame reaches a worker that asked for one (the
    /// request is consumed; the worker asks again for its next frame).
    fn TakeBeginFrameRequest(&self) -> bool {
        self.needs_begin_frame.swap(false, Ordering::AcqRel)
    }
    /// Wake the worker loop (a message arrived on one of the worker's
    /// MessagePort pipes). No-op once the worker was asked to terminate.
    pub fn WakeWorker(&self) {
        let sender = self
            .worker_wake
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(sender) = sender {
            let _ = sender.send(WorkerTask::Wake);
        }
    }
    /// PostCrossThreadTask of `task` to the parent: queue it, then wake the
    /// parent's thread (the worker thread's side).
    pub fn PostToParent(&self, task: ParentTask) {
        self.to_parent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(task);
        (self.wake_parent)();
    }
    /// The oldest task posted to the parent.
    pub fn TakeParentTask(&self) -> Option<ParentTask> {
        self.to_parent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
    }
    pub fn HasParentTask(&self) -> bool {
        !self
            .to_parent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_empty()
    }
    /// Drop every queued parent task (the Worker object is gone).
    pub fn ClearParentTasks(&self) {
        let cleared = std::mem::take(
            &mut *self
                .to_parent
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        );
        drop(cleared);
    }
    /// WorkerThread::Terminate (worker_thread.cc:265-306). Signal running
    /// script as well as the task loop waiting for work.
    pub fn RequestTermination(&self) {
        self.terminate_requested.store(true, Ordering::Release);
        let sender = self
            .worker_wake
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        drop(sender);
    }
    /// WorkerThread::IsRequestedToTerminate.
    pub fn IsRequestedToTerminate(&self) -> bool {
        self.terminate_requested.load(Ordering::Acquire)
    }
    pub(super) fn TerminationSignal(&self) -> Arc<AtomicBool> {
        self.terminate_requested.clone()
    }
    /// The worker thread finished (WorkerThread::PerformShutdownOnWorkerThread
    /// -> ThreadedMessagingProxyBase::WorkerThreadTerminated).
    pub fn MarkExited(&self) {
        self.exited.store(true, Ordering::Release);
        // The parent unregisters the worker's task source and drops its
        // pending-activity root in its next turn.
        (self.wake_parent)();
    }
    pub fn HasExited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }
}

/// DedicatedWorkerMessagingProxy's parent-side state (with
/// ThreadedMessagingProxyBase's AskedToTerminate): the worker thread's task
/// runner and the shared channels.
pub struct DedicatedWorkerMessagingProxy {
    channels: Arc<WorkerChannels>,
    to_worker: std::cell::RefCell<Option<mpsc::Sender<WorkerTask>>>,
    asked_to_terminate: std::cell::Cell<bool>,
}

impl DedicatedWorkerMessagingProxy {
    /// A proxy for a worker whose thread will receive from the returned
    /// receiver.
    pub fn new(channels: Arc<WorkerChannels>) -> (Self, mpsc::Receiver<WorkerTask>) {
        let (sender, receiver) = mpsc::channel();
        *channels
            .worker_wake
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(sender.clone());
        (
            Self {
                channels,
                to_worker: std::cell::RefCell::new(Some(sender)),
                asked_to_terminate: std::cell::Cell::new(false),
            },
            receiver,
        )
    }
    pub fn Channels(&self) -> &Arc<WorkerChannels> {
        &self.channels
    }
    /// DedicatedWorkerMessagingProxy::PostMessageToWorkerGlobalScope
    /// (dedicated_worker_messaging_proxy.cc:160-175): dropped once asked to
    /// terminate. A message posted before the script ran waits in the
    /// thread's queue until the script was evaluated (Chromium's
    /// `queued_early_tasks_`): the worker loop starts taking tasks only
    /// after evaluating it.
    pub fn PostMessageToWorkerGlobalScope(&self, message: TransferableMessage) {
        if self.asked_to_terminate.get() {
            return;
        }
        if let Some(sender) = self.to_worker.borrow().as_ref() {
            let _ = sender.send(WorkerTask::Message(message));
        }
    }
    /// The parent frame's BeginFrame forwarded to the worker thread
    /// (Rechrom: the worker's BeginFrameProvider is the parent frame's
    /// BeginFrame source, delivered at the parent's rendering opportunity),
    /// when the worker asked for one.
    pub fn BeginFrame(&self, frame_time: std::time::Instant) {
        if self.asked_to_terminate.get() || !self.channels.TakeBeginFrameRequest() {
            return;
        }
        if let Some(sender) = self.to_worker.borrow().as_ref() {
            let _ = sender.send(WorkerTask::BeginFrame(frame_time));
        }
    }
    /// ThreadedMessagingProxyBase::TerminateGlobalScope
    /// (threaded_messaging_proxy_base.cc:188-207): ask the thread to
    /// terminate once; closing its task runner wakes it and drops the
    /// messages still queued for it.
    pub fn TerminateGlobalScope(&self) {
        if self.asked_to_terminate.replace(true) {
            return;
        }
        self.channels.RequestTermination();
        let sender = self.to_worker.borrow_mut().take();
        drop(sender);
    }
    /// ThreadedMessagingProxyBase::AskedToTerminate.
    pub fn AskedToTerminate(&self) -> bool {
        self.asked_to_terminate.get()
    }
    /// DedicatedWorkerMessagingProxy::HasPendingActivity
    /// (dedicated_worker_messaging_proxy.cc:208-211).
    pub fn HasPendingActivity(&self) -> bool {
        !self.asked_to_terminate.get()
    }
}

impl Drop for DedicatedWorkerMessagingProxy {
    /// DedicatedWorker::Dispose -> ThreadedMessagingProxyBase::
    /// ParentObjectDestroyed (threaded_messaging_proxy_base.cc:145-155):
    /// the worker object is gone, so the thread terminates.
    fn drop(&mut self) {
        self.TerminateGlobalScope();
        self.channels.ClearParentTasks();
    }
}

/// DedicatedWorkerObjectProxy: the worker thread's handle to its parent.
#[derive(Clone)]
pub struct DedicatedWorkerObjectProxy {
    channels: Arc<WorkerChannels>,
}

impl DedicatedWorkerObjectProxy {
    pub fn new(channels: Arc<WorkerChannels>) -> Self {
        Self { channels }
    }
    /// DedicatedWorkerObjectProxy::PostMessageToWorkerObject.
    pub fn PostMessageToWorkerObject(&self, message: TransferableMessage) {
        self.channels.PostToParent(ParentTask::Message(message));
    }
    /// DedicatedWorkerObjectProxy::ReportException.
    pub fn ReportException(&self, message: String, location: CrossThreadSourceLocation) {
        self.channels
            .PostToParent(ParentTask::Error { message, location });
    }
    /// DedicatedWorkerObjectProxy::DidFailToFetchClassicScript.
    pub fn DidFailToFetchClassicScript(&self) {
        self.channels.PostToParent(ParentTask::ScriptFetchFailed);
    }
    /// BeginFrameProvider::RequestBeginFrame from the worker thread.
    pub fn RequestBeginFrame(&self) {
        self.channels.SetNeedsBeginFrame();
    }
    /// The parent document thread's wake (a placeholder canvas's frame
    /// notification from this worker's OffscreenCanvas).
    pub fn ParentThreadWake(&self) -> ParentThreadWake {
        self.channels.wake_parent.clone()
    }
    /// WorkerThread::IsRequestedToTerminate, as the global scope reads it.
    pub fn IsRequestedToTerminate(&self) -> bool {
        self.channels.IsRequestedToTerminate()
    }
    /// The worker thread's task runner wake its MessagePort pipes post
    /// through (each port's connector task runner).
    pub fn PortWake(&self) -> crate::workers::cross_thread_port::PortWake {
        let channels = self.channels.clone();
        Arc::new(move || channels.WakeWorker())
    }
}
