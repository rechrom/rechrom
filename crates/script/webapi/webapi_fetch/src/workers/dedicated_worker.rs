//! DedicatedWorker (core/workers/dedicated_worker.cc at 6c1d401f), the
//! `Worker` interface object of its parent Window, behind the generated
//! `WorkerImpl` (idl/worker.idl, abstract_worker.idl, worker_options.idl),
//! and the parent-side tasks of DedicatedWorkerMessagingProxy
//! (dedicated_worker_messaging_proxy.cc).
//!
//! The Worker is a native of the Window's wrapper store with its own
//! EventTarget (its onmessage / onerror attribute listeners and
//! addEventListener records live in the facade's host graph). Its
//! constructor resolves the URL (AbstractWorker::ResolveURL), creates the
//! messaging proxy and asks the Page's `WorkerThreadHost` for the backing
//! thread (DedicatedWorker::Start -> ContinueStart -> WorkerThread::Start).
//! Tasks the worker posts to its parent wait in the proxy's queue; one
//! Window task (the parent task runner the facade binds,
//! [`WorkerTaskRunner`]) takes one of them at a time and dispatches it at
//! the Worker (PostMessageToWorkerObject, DispatchErrorEvent,
//! DidFailToFetchScript). A Worker whose thread lives is an
//! [ActiveScriptWrappable] root (DedicatedWorker::HasPendingActivity).

use crate::doors::WorkerThreadHost;
use crate::idl::{PostMessageOptions, WorkerImpl, WorkerOptions, WorkerType};
use crate::window_fetch::{WindowEventInvocation, WindowFetch, WindowFetchStore};
use crate::workers::messaging_proxy::{
    DedicatedWorkerMessagingProxy, ParentTask, TransferableMessage, WorkerChannels,
};
use crate::workers::worker_global_scope::WorkerGlobalScopeParams;
use crate::workers::worker_script_loader::WorkerMainScript;
use crate::workers::worker_thread::{self, WorkerStartup};
use crate::wrapper_store::{FetchExecutionContext, NativeEventWrappers, NativeWrapperStore};
use interaction::abort::AbortSignalInvocation;
use interaction::events::{
    ErrorEvent, Event, EventInit, EventRef, EventTarget, EventTargetRef, MessageEvent,
};
use interaction::script::{ScriptNativeObject, ScriptSourceLocation, SerializedScriptValue};
use javascript::javascript_runtime::{
    HostObjectRef, HostObjectTraceChange as C, HostResult, HostValue, JavaScriptHostRuntime,
};
use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use url::{Origin, Url};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult, ScriptException};

/// [ActiveScriptWrappable] root reason of a Worker whose thread lives (the
/// reason the Window store's ports and requests in flight use).
const PENDING_ACTIVITY_ROOT: u64 = 13;

/// Posts one task on the parent Window's task runner, runnable once its
/// readiness holds (the worker thread posted a task, or exited): the
/// parent ExecutionContext's task runners DedicatedWorkerObjectProxy
/// posts to (GetParentExecutionContextTaskRunners).
pub type WorkerTaskRunner =
    Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>, Rc<dyn Fn() -> bool>)>;

/// The dedicated workers of one Window (its ExecutionContext's workers).
#[derive(Default)]
pub struct WindowWorkersState {
    /// The Page's worker thread service.
    host: OnceCell<Arc<dyn WorkerThreadHost>>,
    /// The Window's task runner for its workers' parent tasks.
    task_runner: OnceCell<WorkerTaskRunner>,
    /// Every Worker this Window created (ContextLifecycleObserver).
    live: RefCell<Vec<Weak<DedicatedWorker>>>,
    /// The Worker wrappers rooted by pending activity.
    pending: RefCell<HashSet<u64>>,
}

impl WindowWorkersState {
    pub fn BindHost(&self, host: Arc<dyn WorkerThreadHost>) {
        let _ = self.host.set(host);
    }
    pub fn BindTaskRunner(&self, runner: WorkerTaskRunner) {
        let _ = self.task_runner.set(runner);
    }
}

/// DedicatedWorker: the Worker object in its parent Window.
pub struct DedicatedWorker {
    target: Rc<EventTarget>,
    proxy: DedicatedWorkerMessagingProxy,
}

impl DedicatedWorker {
    pub fn Target(&self) -> &Rc<EventTarget> {
        &self.target
    }
    /// DedicatedWorker::HasPendingActivity (dedicated_worker.cc:331-336):
    /// the proxy's, until the worker thread terminated and its last
    /// parent task ran.
    pub fn HasPendingActivity(&self) -> bool {
        let channels = self.proxy.Channels();
        self.proxy.HasPendingActivity() && (!channels.HasExited() || channels.HasParentTask())
    }
    /// DedicatedWorker::terminate / ContextDestroyed.
    pub fn Terminate(&self) {
        self.proxy.TerminateGlobalScope();
    }
}

impl ScriptNativeObject for DedicatedWorker {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Worker"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
}

/// The receiver of one generated Worker member: wrapper `receiver` of the
/// Window's store (0 for the constructor) with the current script runtime
/// ([CallWith=ScriptState]).
pub struct WorkerBinding<'a, S: WindowFetchStore> {
    pub store: &'a S,
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
    pub receiver: u64,
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// The origin a Window's security origin stands for: its Document URL's,
/// else its base URL's (an about:blank Document inherits its creator's).
fn WindowOrigin(document_url: &str, base_url: &str) -> Origin {
    [document_url, base_url]
        .into_iter()
        .filter_map(|url| Url::parse(url).ok())
        .map(|url| url.origin())
        .find(Origin::is_tuple)
        .unwrap_or_else(|| Url::parse("data:,").expect("data URL").origin())
}

impl<S: WindowFetchStore> WorkerBinding<'_, S> {
    fn Native(&self) -> IDLResult<Rc<DedicatedWorker>> {
        let object: Rc<dyn Any> = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        object.downcast::<DedicatedWorker>().map_err(|_| Illegal())
    }

    /// The (USVString or TrustedScriptURL) argument as a URL string (a
    /// TrustedScriptURL converts with its stringifier).
    fn ScriptURL(&mut self, value: &HostValue) -> IDLResult<String> {
        match value {
            HostValue::String(text) => return Ok(text.clone()),
            HostValue::String16(units) => return Ok(String::from_utf16_lossy(units)),
            _ => {}
        }
        let converted = self.runtime.ToString(value);
        if converted.thrown.is_some() || converted.exception.is_some() {
            return Err(IDLException::Script(ScriptException {
                thrown: converted.thrown,
                exception: converted.exception,
            }));
        }
        Ok(match &converted.value {
            HostValue::String(text) => text.clone(),
            HostValue::String16(units) => String::from_utf16_lossy(units),
            other => self
                .runtime
                .PrimitiveString(other)
                .map(|units| String::from_utf16_lossy(&units))
                .unwrap_or_default(),
        })
    }

    /// DedicatedWorker::postMessage (dedicated_worker.cc:152-211):
    /// PostMessageHelper::SerializeMessageByMove with the transfer list's
    /// ArrayBuffers, then PostMessageToWorkerGlobalScope. MessagePorts
    /// cannot be transferred to a worker yet (a DataCloneError).
    fn Post(&mut self, message: HostValue, transfer: Vec<HostValue>) -> IDLResult<()> {
        let worker = self.Native()?;
        for (index, item) in transfer.iter().enumerate() {
            let port = match item {
                HostValue::Object(object) => self
                    .store
                    .ScriptObject(object.id)
                    .is_some_and(|native| native.ScriptInterfaceName() == "MessagePort"),
                HostValue::Retained(..) => true,
                _ => false,
            };
            if port {
                return Err(IDLException::DOM(
                    "DataCloneError",
                    format!(
                        "Value at index {index} is a MessagePort, which cannot be transferred to a worker yet."
                    ),
                ));
            }
        }
        let serialized = self
            .runtime
            .SerializeWithTransfer(&message, &transfer)
            .map_err(|error| match error {
                javascript::JavaScriptSerializationError::DataCloneError(message) => {
                    IDLException::DOM("DataCloneError", message)
                }
                javascript::JavaScriptSerializationError::Exception { value, exception } => {
                    IDLException::Script(ScriptException {
                        thrown: Some(value),
                        exception: Some(exception),
                    })
                }
            })?;
        worker
            .proxy
            .PostMessageToWorkerGlobalScope(TransferableMessage {
                message: serialized.StorageBytes(),
            });
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/workers/dedicated_worker.cc
impl<S: WindowFetchStore> WorkerImpl for WorkerBinding<'_, S> {
    /// DedicatedWorker::Create (dedicated_worker.cc:70-106) with
    /// AbstractWorker::ResolveURL (abstract_worker.cc:51-89), then
    /// DedicatedWorker::Start (:271-318).
    fn Constructor(&mut self, script_url: HostValue, options: WorkerOptions) -> IDLResult<HostObjectRef> {
        if self.store.IsContextDestroyed() {
            return Err(IDLException::DOM(
                "InvalidAccessError",
                "The context provided is invalid.".into(),
            ));
        }
        let url_text = self.ScriptURL(&script_url)?;
        let base_url = self.store.BaseURL();
        let base = Url::parse(&base_url).ok();
        let url = Url::options()
            .base_url(base.as_ref())
            .parse(&url_text)
            .map_err(|_| {
                IDLException::DOM("SyntaxError", format!("'{url_text}' is not a valid URL."))
            })?;
        // SecurityOrigin::CanReadContent: same origin (a blob: URL by its
        // inner origin), or a data: URL (an opaque-origin worker).
        let origin = WindowOrigin(&self.store.DocumentURL(), &base_url);
        if url.scheme() != "data" && !(origin.is_tuple() && url.origin() == origin) {
            return Err(IDLException::DOM(
                "SecurityError",
                format!(
                    "Script at '{}' cannot be accessed from origin '{}'.",
                    url.as_str(),
                    origin.ascii_serialization()
                ),
            ));
        }
        // Module workers need the module loader on the worker thread.
        if options.r#type == WorkerType::Module {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "Module scripts are not supported by dedicated workers yet.".into(),
            ));
        }
        let state = &self.store.FetchState().workers;
        let Some(host) = state.host.get().cloned() else {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "Dedicated workers are not available in this browsing context.".into(),
            ));
        };
        let id = self.store.Allocate();
        let target = self.store.CreateEventTarget(id).ok_or_else(|| {
            IDLException::DOM("InvalidAccessError", "The context provided is invalid.".into())
        })?;
        let channels = WorkerChannels::new();
        let (proxy, inbox) = DedicatedWorkerMessagingProxy::new(channels.clone());
        let worker = Rc::new(DedicatedWorker { target, proxy });
        self.store.StoreAt(id, worker.clone());
        self.store.Trace(worker.clone());
        state.live.borrow_mut().push(Rc::downgrade(&worker));
        // DedicatedWorker::Start: a blob: URL resolves in the Window's
        // PublicURLManager now (ResolveAsBlobURLToken); its bytes travel
        // to the worker thread.
        let main_script = if url.scheme() == "blob" {
            let blob = self.store.Document().and_then(|document| {
                let document = document.borrow();
                let manager = document.GetDocument().SecurityContext().PublicURLManager();
                manager.Read(url.as_str())
            });
            match blob {
                Some(blob) => Some(WorkerMainScript::Blob {
                    bytes: blob.bytes.clone(),
                    content_type: blob.content_type.clone(),
                }),
                None => None,
            }
        } else {
            Some(WorkerMainScript::Fetch)
        };
        let document_url = self.store.DocumentURL();
        let secure_context = Url::parse(&document_url).is_ok_and(|document| {
            matches!(document.scheme(), "https" | "wss" | "file")
                || matches!(document.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        });
        let started = main_script.ok_or(()).and_then(|main_script| {
            let startup = WorkerStartup {
                params: WorkerGlobalScopeParams {
                    url,
                    name: options.name.ToText(),
                    user_agent: host.UserAgent(),
                    hardware_concurrency: host.HardwareConcurrency(),
                    referrer: document_url,
                    secure_context,
                },
                main_script,
            };
            let thread_host = host.clone();
            let thread_channels = channels.clone();
            host.SpawnWorkerThread(
                "DedicatedWorker thread".into(),
                Box::new(move || {
                    worker_thread::Run(startup, thread_channels, inbox, thread_host)
                }),
            )
            .map_err(|_| ())
        });
        if started.is_err() {
            // DedicatedWorker::OnScriptLoadStartFailed: the worker never
            // starts; its error event arrives in a task.
            channels.PostToParent(ParentTask::ScriptFetchFailed);
            channels.MarkExited();
        }
        ScheduleParentTask(self.store, &worker);
        UpdateWorkerActivity(self.store, &worker);
        Ok(HostObjectRef { id })
    }
    /// DedicatedWorker::terminate (dedicated_worker.cc:320-323).
    fn terminate(&mut self) -> IDLResult<()> {
        let worker = self.Native()?;
        worker.Terminate();
        UpdateWorkerActivity(self.store, &worker);
        Ok(())
    }
    fn postMessage(&mut self, message: HostValue, transfer: Vec<HostValue>) -> IDLResult<()> {
        self.Post(message, transfer)
    }
    fn postMessage_1(&mut self, message: HostValue, options: PostMessageOptions) -> IDLResult<()> {
        self.Post(message, options.transfer)
    }
}

/// Post the next parent task of `worker` on the Window's task runner.
fn ScheduleParentTask<S: WindowFetchStore>(store: &S, worker: &Rc<DedicatedWorker>) {
    let Some(post) = store.FetchState().workers.task_runner.get().cloned() else {
        return;
    };
    let channels = worker.proxy.Channels().clone();
    let ready: Rc<dyn Fn() -> bool> =
        Rc::new(move || channels.HasParentTask() || channels.HasExited());
    let owner = store.WeakSelf();
    let worker = Rc::downgrade(worker);
    post(
        Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let (Some(owner), Some(worker)) = (owner.upgrade(), worker.upgrade()) else {
                return;
            };
            RunParentTask(&*owner, &worker, runtime);
        }),
        ready,
    );
}

/// One parent task of `worker`, then the next one is posted while its
/// thread lives or tasks remain.
fn RunParentTask<S: WindowFetchStore>(
    store: &S,
    worker: &Rc<DedicatedWorker>,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    if store.IsContextDestroyed() {
        return;
    }
    let channels = worker.proxy.Channels().clone();
    if let Some(task) = channels.TakeParentTask() {
        match task {
            ParentTask::Message(message) => PostMessageToWorkerObject(store, worker, message, runtime),
            ParentTask::Error { message, location } => DispatchErrorEvent(
                store,
                worker,
                message,
                ScriptSourceLocation {
                    url: location.url,
                    line: location.line,
                    column: location.column,
                },
                runtime,
            ),
            ParentTask::ScriptFetchFailed => DidFailToFetchScript(store, worker, runtime),
        }
    }
    if channels.HasParentTask() || !channels.HasExited() {
        ScheduleParentTask(store, worker);
    }
    UpdateWorkerActivity(store, worker);
}

/// Dispatch trusted `event` at the Worker's EventTarget in the Window's
/// event invocation.
fn DispatchAtWorker<S: WindowFetchStore>(
    store: &S,
    worker: &DedicatedWorker,
    event: &EventRef,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    event.borrow_mut().BaseEventMut().SetTrusted(true);
    let target = worker.target.clone();
    if target.GetExecutionContext().is_none() {
        return;
    }
    store.WithEventInvocation(runtime, &mut |invocation| {
        let current: EventTargetRef = target.clone();
        target.DispatchEventInternalWithTarget(
            event,
            current,
            Some(invocation.Signal().EventListenerInvoker()),
        );
    });
}

/// DedicatedWorkerMessagingProxy::PostMessageToWorkerObject
/// (dedicated_worker_messaging_proxy.cc:309-338): dropped once asked to
/// terminate; a MessageEvent with the serialized value (no origin, no
/// source) whose data deserializes in the Window's world when read.
fn PostMessageToWorkerObject<S: WindowFetchStore>(
    store: &S,
    worker: &Rc<DedicatedWorker>,
    message: TransferableMessage,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    if worker.proxy.AskedToTerminate() {
        return;
    }
    let Some(clock) = store.Clock() else {
        return;
    };
    let serialized: Rc<dyn SerializedScriptValue> =
        navigation_history::StoredSerializedScriptValue::new(message.message);
    let event = MessageEvent::CreateSerialized(serialized, Vec::new(), clock.as_ref());
    let event = EventRef::FromShared(Rc::new(RefCell::new(event)));
    DispatchAtWorker(store, worker, &event, runtime);
}

/// DedicatedWorkerMessagingProxy::DispatchErrorEvent
/// (dedicated_worker_messaging_proxy.cc:340-382): a cancelable ErrorEvent
/// at the Worker, dispatched even after terminate(); an uncanceled one
/// propagates to the parent context (reported through the Window realm's
/// error channel).
fn DispatchErrorEvent<S: WindowFetchStore>(
    store: &S,
    worker: &Rc<DedicatedWorker>,
    message: String,
    location: ScriptSourceLocation,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    let Some(clock) = store.Clock() else {
        return;
    };
    let event = EventRef::new(ErrorEvent::Create(message.clone().into(), location, clock.as_ref()));
    DispatchAtWorker(store, worker, &event, runtime);
    if event.borrow().BaseEvent().defaultPrevented() {
        return;
    }
    runtime.ReportException(&HostValue::String(message));
}

/// DedicatedWorkerMessagingProxy::DidFailToFetchScript
/// (dedicated_worker_messaging_proxy.cc:213-219) -> DedicatedWorker::
/// DispatchErrorEventForScriptFetchFailure (dedicated_worker.cc:383-387):
/// a cancelable plain `error` Event.
fn DidFailToFetchScript<S: WindowFetchStore>(
    store: &S,
    worker: &Rc<DedicatedWorker>,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    if worker.proxy.AskedToTerminate() {
        return;
    }
    let Some(clock) = store.Clock() else {
        return;
    };
    let event = EventRef::new(Event::CreateWithInitializer(
        "error",
        &EventInit {
            bubbles: false,
            cancelable: true,
            composed: false,
        },
        clock.as_ref(),
    ));
    DispatchAtWorker(store, worker, &event, runtime);
}

/// [ActiveScriptWrappable] DedicatedWorker::HasPendingActivity: a Worker
/// whose thread lives roots its wrapper, so its listeners survive.
fn UpdateWorkerActivity<S: WindowFetchStore>(store: &S, worker: &Rc<DedicatedWorker>) {
    let Some(id) = store.WrapperId(worker.ScriptIdentity()) else {
        return;
    };
    let pending = worker.HasPendingActivity() && !store.IsContextDestroyed();
    let state = &store.FetchState().workers;
    let changed = if pending {
        state.pending.borrow_mut().insert(id)
    } else {
        state.pending.borrow_mut().remove(&id)
    };
    if changed {
        store.PublishChange(C::Root {
            id,
            reason: PENDING_ACTIVITY_ROOT,
            rooted: pending,
        });
    }
}

/// Whether `interface` is this module's generated interface.
pub fn IsWorker(interface: &str) -> bool {
    interface == "Worker"
}

/// One generated Worker member on wrapper `receiver` (0 for the
/// constructor).
pub fn DispatchWorker<S: WindowFetchStore>(
    store: &S,
    runtime: &mut dyn JavaScriptHostRuntime,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = WorkerBinding {
        store,
        runtime,
        receiver,
    };
    crate::idl::DispatchWorker(&mut binding, operation, member, arguments)
}

/// DedicatedWorker::ContextDestroyed (dedicated_worker.cc:325-329) for
/// every Worker of the Window: their threads terminate and their queued
/// parent tasks are dropped.
pub fn WorkersContextDestroyed<S: WindowFetchStore>(store: &S) {
    let state = &store.FetchState().workers;
    let live = std::mem::take(&mut *state.live.borrow_mut());
    for worker in live.iter().filter_map(Weak::upgrade) {
        worker.Terminate();
        worker.proxy.Channels().ClearParentTasks();
        UpdateWorkerActivity(store, &worker);
    }
}

/// The Window store's binding of the Page's worker thread service.
pub fn BindWorkerThreadHost<S: WindowFetchStore>(store: &S, host: Arc<dyn WorkerThreadHost>) {
    store.FetchState().workers.BindHost(host);
}

/// The Window store's binding of its workers' parent task runner.
pub fn BindWorkerTaskRunner<S: WindowFetchStore>(store: &S, runner: WorkerTaskRunner) {
    store.FetchState().workers.BindTaskRunner(runner);
}


