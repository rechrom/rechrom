//! The worker realm's natives of the [Exposed=(Window,Worker)] platform
//! APIs the Window binds through its wrapper store: Prioritized Task
//! Scheduling (core/scheduler dom_scheduler.cc, dom_task.cc,
//! dom_task_continuation.cc over WorkerSchedulerImpl's web scheduling task
//! queues), Web Locks (modules/locks lock_manager.cc, lock.cc),
//! Permissions (modules/permissions permissions.cc) and StorageManager
//! (modules/quota storage_manager.cc) at 6c1d401f.
//!
//! The bootstrap part `worker_platform.js` installs the interfaces
//! (Scheduler, TaskController, TaskSignal, TaskPriorityChangeEvent,
//! LockManager, Lock, Permissions, PermissionStatus, StorageManager) and
//! calls `__workerPlatform(operation, ...)`, answered here:
//!
//! - The scheduler's tasks go to the worker's web scheduling queues
//!   (`worker_task_queue`), selected by the worker loop at their queue's
//!   current TaskPriority. A postTask task runs in a WebSchedulingTaskState
//!   carrying its SchedulerTaskContext (the bootstrap's closure over its
//!   abort and priority sources), which the VM's continuation-preserved
//!   data carries into the callback's promise reactions, so a later
//!   scheduler.yield() inherits it (GetSchedulerTaskContextForYield).
//! - A worker's lock requests join the same process-wide [`LockTable`] as
//!   every Window's, under the worker's origin: a lock a Window holds blocks
//!   a worker's request of the same origin and name, and the reverse, as the
//!   browser-side LockManager arbitrates every context's LockManager pipe.
//!   The table's answers reach the worker's inbox (which wakes the worker
//!   loop) and run as kWebLocks tasks of the worker.
//! - Permissions.query parses its descriptor as the Window does
//!   (`permissions::ParsePermissionDescriptor`) and answers the default
//!   state for the worker's secure-context state in a later task.
//! - StorageManager answers the Window's fixed estimate and persistence.
//!
//! Every reply settles in its own worker task, as the mojo replies do.

use crate::locks::{self, LockEvent, LockInbox, LockMode, LockTable};
use crate::workers::worker_global_scope::WorkerGlobalScopeState;
use crate::workers::worker_task_queue::WorkerSchedulerTaskContext;
use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostRuntime,
};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use webapi_bindings::idl::IDLException;

/// A lock request of the worker, pending or held: its origin's key and the
/// bootstrap's answer function (called with "granted", "failed" or
/// "broken").
struct LockRequestRecord {
    key: String,
    answer: JavaScriptFunction,
}

/// The worker global scope's LockManager client (the renderer half of its
/// LockManager pipe): its inbox, the origins it requested under, its client
/// id and its pending and held requests.
#[derive(Default)]
pub struct WorkerLockClient {
    inbox: RefCell<Option<Arc<LockInbox>>>,
    keys: RefCell<Vec<String>>,
    client_id: OnceCell<String>,
    pending: RefCell<HashMap<u64, LockRequestRecord>>,
    held: RefCell<HashMap<u64, LockRequestRecord>>,
}

impl WorkerLockClient {
    /// LockManager::ContextDestroyed / Lock::ContextDestroyed: the worker's
    /// requests and locks leave the table and its inbox closes.
    pub fn Dispose(&self) {
        let inbox = self.inbox.borrow_mut().take();
        if let Some(inbox) = inbox {
            inbox.Close();
            for key in self.keys.borrow().iter() {
                LockTable::Get().ReleaseClient(key, &inbox);
            }
        }
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        drop(pending);
        let held = std::mem::take(&mut *self.held.borrow_mut());
        drop(held);
    }
}

/// The key the worker's locks live under: its origin's serialization (a
/// dedicated worker's origin is its URL's, a blob: URL's inner origin);
/// `None` for an opaque origin (SecurityOrigin::CanAccessLocks).
fn LockKey(state: &WorkerGlobalScopeState) -> Option<String> {
    let origin = state.Url().origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// The worker's inbox; the table's answers wake the worker loop.
fn Inbox(state: &WorkerGlobalScopeState) -> Arc<LockInbox> {
    let client = state.Locks();
    if let Some(inbox) = client.inbox.borrow().as_ref() {
        return inbox.clone();
    }
    let inbox = LockTable::Get().NewInbox(Some(state.PortWake()));
    *client.inbox.borrow_mut() = Some(inbox.clone());
    inbox
}

/// The table's answers delivered to the worker's inbox, posted as worker
/// tasks (LockRequestImpl's receiver on TaskType::kWebLocks), each with its
/// EnqueueOrder. The loop calls this when it looks for work; the worker's
/// own requests and releases call it at once, so their answers keep their
/// order before the worker's later replies (as the LockManager pipe's
/// replies arrive in message order).
pub fn DrainLockInbox(state: &Rc<WorkerGlobalScopeState>) {
    let inbox = state.Locks().inbox.borrow().clone();
    let Some(inbox) = inbox else {
        return;
    };
    while let Some(event) = inbox.TakeEvent() {
        let weak: Weak<WorkerGlobalScopeState> = Rc::downgrade(state);
        state.Tasks().Post(Box::new(move |runtime| {
            if let Some(state) = weak.upgrade() {
                RunLockEvent(&state, event, runtime);
            }
        }));
    }
}

/// One answer of the table in its worker task (LockRequestImpl::Granted /
/// Failed, Lock::OnConnectionError).
fn RunLockEvent(state: &Rc<WorkerGlobalScopeState>, event: LockEvent, runtime: &mut dyn JavaScriptHostRuntime) {
    let client = state.Locks();
    match event {
        LockEvent::Granted(id) => {
            let request = client.pending.borrow_mut().remove(&id);
            let Some(request) = request else {
                // Aborted meanwhile: the grant is released.
                if !client.held.borrow().contains_key(&id) {
                    if let Some(key) = LockKey(state) {
                        LockTable::Get().ReleaseLock(&key, id);
                        DrainLockInbox(state);
                    }
                }
                return;
            };
            let answer = request.answer.clone();
            client.held.borrow_mut().insert(id, request);
            Call(runtime, &answer, &[HostValue::String("granted".into())]);
        }
        LockEvent::Failed(id) => {
            let request = client.pending.borrow_mut().remove(&id);
            if let Some(request) = request {
                Call(runtime, &request.answer, &[HostValue::String("failed".into())]);
            }
        }
        LockEvent::Broken(id) => {
            let held = client.held.borrow_mut().remove(&id);
            if let Some(held) = held {
                Call(runtime, &held.answer, &[HostValue::String("broken".into())]);
            }
        }
    }
}

fn Call(runtime: &mut dyn JavaScriptHostRuntime, function: &JavaScriptFunction, arguments: &[HostValue]) {
    let result = runtime.CallValue(
        &HostValue::JavaScriptFunction(function.clone()),
        &HostValue::default(),
        arguments,
    );
    if let Some(thrown) = result.thrown {
        runtime.ReportException(&thrown);
    }
}

fn Value(value: HostValue) -> HostResult {
    HostResult {
        value,
        ..Default::default()
    }
}

fn Illegal() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

fn Text(value: &HostValue) -> String {
    match value {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        _ => String::new(),
    }
}

fn Number(value: &HostValue) -> f64 {
    match value {
        HostValue::Number(number) => *number,
        _ => f64::NAN,
    }
}

fn Boolean(value: &HostValue) -> bool {
    matches!(value, HostValue::Boolean(true))
}

/// A non-negative integral id or count the bootstrap passed.
fn Id(value: &HostValue) -> u64 {
    let number = Number(value);
    if number.is_finite() && number > 0.0 {
        number.min(u64::MAX as f64) as u64
    } else {
        0
    }
}

fn Function(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> Option<JavaScriptFunction> {
    match value {
        HostValue::JavaScriptFunction(function) => Some(function.clone()),
        HostValue::Undefined(_) | HostValue::Null(_) => None,
        other => runtime.CallableFunction(other),
    }
}

/// Post a worker task settling `function` with `value()` (a mojo reply).
fn Reply(
    state: &Rc<WorkerGlobalScopeState>,
    function: JavaScriptFunction,
    value: Box<dyn FnOnce() -> Vec<HostValue>>,
) {
    let weak = Rc::downgrade(state);
    state.Tasks().Post(Box::new(move |runtime| {
        if weak.upgrade().is_none() {
            return;
        }
        let arguments = value();
        Call(runtime, &function, &arguments);
    }));
}

/// `__workerPlatform(operation, ...)`: one platform member of the worker.
pub fn Invoke(
    state: &Rc<WorkerGlobalScopeState>,
    args: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let operation = match args.first() {
        Some(HostValue::String(operation)) => operation.as_str(),
        _ => return Illegal(),
    };
    let rest = args.get(1..).unwrap_or(&[]);
    let argument = |index: usize| rest.get(index).cloned().unwrap_or_default();
    match operation {
        // ---- the scheduler's web scheduling task queues ----
        // WorkerSchedulerImpl::CreateWebSchedulingTaskQueue (priority
        // index, continuation queue): the queue's id. DOMScheduler keeps
        // one queue per fixed priority and one per TaskSignal.
        "schedulerQueue" => {
            let priority = Id(&argument(0)).min(2) as u8;
            let id = state.Tasks().CreateWebSchedulingQueue(priority, Boolean(&argument(1)));
            Value(HostValue::Number(id as f64))
        }
        // WebSchedulingTaskQueue::SetPriority (DOMScheduler::
        // OnPriorityChange of a TaskSignal's queues).
        "schedulerSetPriority" => {
            let priority = Id(&argument(1)).min(2) as u8;
            state.Tasks().SetWebSchedulingPriority(Id(&argument(0)), priority);
            HostResult::default()
        }
        // The queue's TaskSignal was collected.
        "schedulerReleaseQueue" => {
            state.Tasks().ReleaseWebSchedulingQueue(Id(&argument(0)));
            HostResult::default()
        }
        // DOMTask / DOMTaskContinuation: PostDelayedCancellableTask of
        // (queue, delay, task body, SchedulerTaskContext closure) with the
        // posting task's attribution; the task's handle.
        "schedulerPost" => {
            let queue = Id(&argument(0));
            let delay = Id(&argument(1));
            let Some(run) = Function(runtime, &argument(2)) else {
                return Illegal();
            };
            let context = Function(runtime, &argument(3));
            let parent = runtime.TaskAttributionTracker().CurrentTaskState();
            let id = state.Tasks().PostWebSchedulingTask(queue, delay, run, context, parent);
            Value(HostValue::Number(id as f64))
        }
        // TaskHandle::Cancel (DOMTask::OnAbort before the task ran).
        "schedulerCancel" => {
            state.Tasks().CancelWebSchedulingTask(Id(&argument(0)));
            HostResult::default()
        }
        // DOMScheduler::GetSchedulerTaskContextForYield: the running
        // postTask task's context closure, or undefined.
        "schedulerCurrent" => {
            let context = runtime
                .TaskAttributionTracker()
                .CurrentSchedulerTaskContext()
                .and_then(|context| context.downcast::<WorkerSchedulerTaskContext>().ok());
            Value(context.map_or(HostValue::default(), |context| {
                HostValue::JavaScriptFunction(context.context.clone())
            }))
        }

        // ---- Web Locks ----
        // LockManager::request (name, exclusive, ifAvailable, steal,
        // has signal, signal aborted, answer): the option checks, then the
        // request's id, or -1 when the signal was already aborted (the
        // bootstrap rejects with its reason).
        "lockRequest" => {
            let Some(key) = LockKey(state) else {
                return IDLException::DOM("SecurityError", "Access to the Locks API is denied in this context.")
                    .IntoHostResult();
            };
            let name = Text(&argument(0));
            let mode = if Boolean(&argument(1)) {
                LockMode::Exclusive
            } else {
                LockMode::Shared
            };
            let wait = match locks::ValidateLockRequest(
                &name,
                mode,
                Boolean(&argument(2)),
                Boolean(&argument(3)),
                Boolean(&argument(4)),
            ) {
                Ok(wait) => wait,
                Err(error) => return error.IntoHostResult(),
            };
            if Boolean(&argument(5)) {
                return Value(HostValue::Number(-1.0));
            }
            let Some(answer) = Function(runtime, &argument(6)) else {
                return Illegal();
            };
            let table = LockTable::Get();
            let id = table.NextRequestId();
            let inbox = Inbox(state);
            let client = state.Locks();
            if !client.keys.borrow().contains(&key) {
                client.keys.borrow_mut().push(key.clone());
            }
            client.pending.borrow_mut().insert(
                id,
                LockRequestRecord {
                    key: key.clone(),
                    answer,
                },
            );
            let client_id = client.client_id.get_or_init(locks::NewClientId).clone();
            table.RequestLock(&key, &name, mode, wait, &client_id, &inbox, id);
            DrainLockInbox(state);
            Value(HostValue::Number(id as f64))
        }
        // LockRequestImpl::Abort: a pending request leaves the table;
        // whether it was pending (the bootstrap then rejects).
        "lockAbort" => {
            let id = Id(&argument(0));
            let request = state.Locks().pending.borrow_mut().remove(&id);
            let Some(request) = request else {
                return Value(HostValue::Boolean(false));
            };
            LockTable::Get().ReleaseLock(&request.key, id);
            DrainLockInbox(state);
            Value(HostValue::Boolean(true))
        }
        // Lock::ReleaseIfHeld when the callback's result settled: whether
        // the lock was still held (a broken one already rejected).
        "lockRelease" => {
            let id = Id(&argument(0));
            let held = state.Locks().held.borrow_mut().remove(&id);
            let Some(held) = held else {
                return Value(HostValue::Boolean(false));
            };
            LockTable::Get().ReleaseLock(&held.key, id);
            DrainLockInbox(state);
            Value(HostValue::Boolean(true))
        }
        // LockManager::query: the origin's snapshot, read in the reply task.
        "lockQuery" => {
            let Some(key) = LockKey(state) else {
                return IDLException::DOM("SecurityError", "Access to the Locks API is denied in this context.")
                    .IntoHostResult();
            };
            let Some(resolve) = Function(runtime, &argument(0)) else {
                return Illegal();
            };
            Reply(state, resolve, Box::new(move || vec![locks::QuerySnapshot(&key)]));
            HostResult::default()
        }

        // ---- Permissions ----
        // Permissions::query (descriptor, resolve): the descriptor's
        // default state for the worker's secure-context state, as
        // (name, state) in the permission service's reply task.
        "permissionsQuery" => {
            let descriptor = match crate::permissions::ParsePermissionDescriptor(runtime, &argument(0)) {
                Ok(descriptor) => descriptor,
                Err(error) => return error.IntoHostResult(),
            };
            let Some(resolve) = Function(runtime, &argument(1)) else {
                return Illegal();
            };
            let permission = crate::permissions::DefaultState(&descriptor, state.IsSecureContext());
            let name = descriptor.mojom_name;
            Reply(
                state,
                resolve,
                Box::new(move || {
                    vec![
                        HostValue::String(name.into()),
                        HostValue::String(crate::permissions::PermissionStateName(permission).into()),
                    ]
                }),
            );
            HostResult::default()
        }

        // ---- StorageManager ----
        // (member, resolve, reject): persisted() and estimate() of a
        // tuple origin resolve in the QuotaManagerHost's reply task;
        // getDirectory() rejects with the NotSupportedError record.
        "storage" => {
            let member = Text(&argument(0));
            let (Some(resolve), Some(reject)) = (Function(runtime, &argument(1)), Function(runtime, &argument(2)))
            else {
                return Illegal();
            };
            match member.as_str() {
                "persisted" | "estimate" => {
                    if LockKey(state).is_none() {
                        return HostResult::Failure(
                            JavaScriptExceptionKind::kTypeError,
                            crate::storage_manager::UNIQUE_ORIGIN_ERROR,
                        );
                    }
                    let estimate = member == "estimate";
                    Reply(
                        state,
                        resolve,
                        Box::new(move || {
                            vec![if estimate {
                                crate::storage_manager::Estimate()
                            } else {
                                HostValue::Boolean(false)
                            }]
                        }),
                    );
                }
                "getDirectory" => Reply(
                    state,
                    reject,
                    Box::new(|| {
                        vec![HostValue::Record(vec![
                            ("exceptionName".into(), HostValue::String("NotSupportedError".into())),
                            (
                                "message".into(),
                                HostValue::String(crate::storage_manager::NO_FILE_SYSTEM_ERROR.into()),
                            ),
                        ])]
                    }),
                ),
                _ => return Illegal(),
            }
            HostResult::default()
        }
        _ => Illegal(),
    }
}
