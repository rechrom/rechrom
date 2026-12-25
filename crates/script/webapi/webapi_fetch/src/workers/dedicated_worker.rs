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
//! A task the worker posts to its parent is queued in the proxy's channels
//! and wakes the document thread (DedicatedWorkerObjectProxy's
//! PostCrossThreadTask onto the parent ExecutionContext's task runner);
//! the Worker is a cross-thread task source of its Window's task runner
//! ([`WorkerTaskRunner`]), whose next turn posts one Window task per entry
//! that dispatches it at the Worker (PostMessageToWorkerObject,
//! DispatchErrorEvent, DidFailToFetchScript). Nothing polls. WorkerOptions'
//! type and credentials select the classic script or the module tree fetch
//! on the worker thread; MessagePorts in a transfer list travel both ways
//! as cross-thread pipes (`port_bridge`). A Worker whose
//! thread lives is an [ActiveScriptWrappable] root
//! (DedicatedWorker::HasPendingActivity).

use crate::doors::WorkerThreadHost;
use crate::idl::{PostMessageOptions, RequestCredentials, WorkerImpl, WorkerOptions, WorkerType};
use crate::messaging::MessagePort;
use crate::window_fetch::{WindowEventInvocation, WindowFetch, WindowFetchStore};
use crate::workers::messaging_proxy::{
    DedicatedWorkerMessagingProxy, ParentTask, TransferableMessage, WorkerChannels,
};
use crate::workers::port_bridge;
use crate::workers::worker_global_scope::{
    WorkerBlobURLStore, WorkerCredentials, WorkerGlobalScopeParams, WorkerScriptType,
};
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
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use url::{Origin, Url};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult, ScriptException};

/// [ActiveScriptWrappable] root reason of a Worker whose thread lives (the
/// reason the Window store's ports and requests in flight use).
const PENDING_ACTIVITY_ROOT: u64 = 13;

/// The parent Window's task runner as its workers post to it (the parent
/// ExecutionContext's task runners DedicatedWorkerObjectProxy posts to,
/// GetParentExecutionContextTaskRunners), bound by the facade over the
/// Window's host task queue.
#[derive(Clone)]
pub struct WorkerTaskRunner {
    /// Post one task on the Window's task runner (kPostedMessage).
    pub post: Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>)>,
    /// Register a cross-thread task source: `has_posted` reads whether the
    /// worker queued parent tasks, `take` moves them onto the Window's
    /// queue at the start of its next turn. Returns the source's id.
    pub register: Rc<dyn Fn(Rc<dyn Fn() -> bool>, Rc<dyn Fn()>) -> u64>,
    /// Unregister a cross-thread task source.
    pub unregister: Rc<dyn Fn(u64)>,
}

/// Bound once per Window. Only owned strings travel to WorkerGlobalScope.
pub struct WorkerEnvironment {
    pub host: Arc<dyn WorkerThreadHost>,
    pub user_agent: String,
    pub navigator_platform: Rc<str>,
    pub gzip_os_code: u8,
}

/// The dedicated workers of one Window (its ExecutionContext's workers).
#[derive(Default)]
pub struct WindowWorkersState {
    /// The Page's worker thread service.
    environment: OnceCell<WorkerEnvironment>,
    /// The Window's task runner for its workers' parent tasks.
    task_runner: OnceCell<WorkerTaskRunner>,
    /// Every Worker this Window created (ContextLifecycleObserver).
    live: RefCell<Vec<Weak<DedicatedWorker>>>,
    /// The Worker wrappers rooted by pending activity.
    pending: RefCell<HashSet<u64>>,
}

impl WindowWorkersState {
    pub fn BindTaskRunner(&self, runner: WorkerTaskRunner) {
        let _ = self.task_runner.set(runner);
    }
    pub(crate) fn Host(&self) -> Option<Arc<dyn WorkerThreadHost>> {
        self.environment.get().map(|env| env.host.clone())
    }
    pub(crate) fn TaskRunner(&self) -> Option<WorkerTaskRunner> {
        self.task_runner.get().cloned()
    }
}

/// DedicatedWorker: the Worker object in its parent Window.
pub struct DedicatedWorker {
    target: Rc<EventTarget>,
    proxy: DedicatedWorkerMessagingProxy,
    /// The Worker's cross-thread task source on its Window's task runner.
    source: Rc<Cell<Option<u64>>>,
    /// Parent tasks moved onto the Window's queue and not run yet.
    posted_tasks: Cell<usize>,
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
        self.proxy.HasPendingActivity()
            && (!channels.HasExited() || channels.HasParentTask() || self.posted_tasks.get() > 0)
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
    /// DedicatedWorker is ActiveScriptWrappable (dedicated_worker.h).
    fn IsActiveScriptWrappable(&self) -> bool {
        true
    }
    fn HasPendingActivity(&self) -> bool {
        DedicatedWorker::HasPendingActivity(self)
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
    IDLException::TypeError("Illegal invocation".to_owned())
}

/// The origin a Window's security origin stands for: its Document URL's,
/// else its base URL's (an about:blank Document inherits its creator's).
pub(crate) fn WindowOrigin(document_url: &str, base_url: &str) -> Origin {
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
    /// PostMessageHelper::SerializeMessageByMove (post_message_helper.cc)
    /// splits the transfer list into MessagePorts and ArrayBuffers,
    /// serializes with the buffers, disentangles the ports (their pipe ends
    /// travel, `port_bridge`), then PostMessageToWorkerGlobalScope.
    fn Post(&mut self, message: HostValue, transfer: Vec<HostValue>) -> IDLResult<()> {
        let worker = self.Native()?;
        let store = self.store;
        let mut ports: Vec<Rc<MessagePort>> = Vec::new();
        let mut port_values = Vec::new();
        let mut buffers = Vec::with_capacity(transfer.len());
        for (index, item) in transfer.into_iter().enumerate() {
            // An ImageBitmap or OffscreenCanvas of the transfer list is a
            // platform transferable the serializer writes and detaches
            // (V8ScriptValueSerializer::ExtractTransferable /
            // FinalizeTransfer); the worker's bootstrap reads it into its
            // own canvas objects (`worker_canvas`).
            let port = match &item {
                HostValue::Object(object) => store.ScriptObject(object.id).and_then(|native| {
                    let native: Rc<dyn Any> = native;
                    native.downcast::<MessagePort>().ok()
                }),
                HostValue::Retained(..) => {
                    webapi_bindings::native_reference::RetainedNativeOwner::<MessagePort>(&item)
                }
                _ => None,
            };
            match port {
                Some(port) => {
                    if ports.iter().any(|earlier| Rc::ptr_eq(earlier, &port)) {
                        return Err(IDLException::DOM(
                            "DataCloneError",
                            format!("Message port at index {index} is a duplicate of an earlier port."),
                        ));
                    }
                    ports.push(port);
                    port_values.push(item);
                }
                None => buffers.push(item),
            }
        }
        // The ports lead the platform transferables (a port the value
        // holds is written by its index among them, kMessagePortTag).
        let transferables = port_values.into_iter().chain(buffers).collect::<Vec<_>>();
        let serialized = self
            .runtime
            .SerializeWithTransfer(&message, &transferables)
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
        let channels = port_bridge::DisentanglePortsForWorker(store, &ports)?;
        // A transferred port is neutered: its wrapper is no longer rooted
        // by pending activity.
        for port in &ports {
            store.UpdateMessagePortActivity(port);
        }
        worker
            .proxy
            .PostMessageToWorkerGlobalScope(TransferableMessage {
                message: serialized.StorageBytes(),
                ports: channels,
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
                "The context provided is invalid.".to_owned(),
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
        let mut settings = self.store.FetchSettings().ok_or_else(Illegal)?;
        if url.scheme() != "data" && !settings.origin.IsSameOrigin(url.as_str()) {
            return Err(IDLException::DOM(
                "SecurityError",
                format!(
                    "Script at '{}' cannot be accessed from origin '{}'.",
                    url.as_str(),
                    settings.origin.Serialize()
                ),
            ));
        }
        // WorkerOptions.type / credentials (dedicated_worker.cc:271-318:
        // a module worker fetches its tree with the options' credentials
        // mode, a classic worker's top-level script is same-origin).
        let script_type = if options.r#type == WorkerType::Module {
            WorkerScriptType::Module
        } else {
            WorkerScriptType::Classic
        };
        let credentials = match options.credentials {
            RequestCredentials::Omit => WorkerCredentials::Omit,
            RequestCredentials::Include => WorkerCredentials::Include,
            _ => WorkerCredentials::SameOrigin,
        };
        let state = &self.store.FetchState().workers;
        let Some(environment) = state.environment.get() else {
            return Err(IDLException::DOM(
                "NotSupportedError",
                "Dedicated workers are not available in this browsing context.".to_owned(),
            ));
        };
        let id = self.store.Allocate();
        let target = self.store.CreateEventTarget(id).ok_or_else(|| {
            IDLException::DOM("InvalidAccessError", "The context provided is invalid.".to_owned())
        })?;
        // The worker's posts to its parent wake this document thread
        // through the Page's wake (WorkerThreadHost::DocumentThreadWake).
        let host = &environment.host;
        let channels = WorkerChannels::new(host.DocumentThreadWake());
        let (proxy, inbox) = DedicatedWorkerMessagingProxy::new(channels.clone());
        let worker = Rc::new(DedicatedWorker {
            target,
            proxy,
            source: Rc::new(Cell::new(None)),
            posted_tasks: Cell::new(0),
        });
        self.store.StoreAt(id, worker.clone());
        self.store.Trace(worker.clone());
        state.live.borrow_mut().push(Rc::downgrade(&worker));
        // DedicatedWorker::Start: a blob: URL resolves in the Window's
        // PublicURLManager now (ResolveAsBlobURLToken); its bytes travel
        // to the worker thread.
        // The worker's PublicURLManager shares the parent's Blob URL store
        // and storage key (WorkerGlobalScope's BlobURLStore is bound to the
        // same partition); a data: worker's opaque origin has none.
        let blob_urls = if url.scheme() == "data" {
            None
        } else {
            self.store.Document().map(|document| {
                let document = document.borrow();
                let manager = document.GetDocument().SecurityContext().PublicURLManager();
                let key = manager.StorageKey().clone();
                let registry = manager.Registry();
                WorkerBlobURLStore::new(registry, key)
            })
        };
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
        // Freeze the outside settings before the worker crosses threads.
        {
            let document = self.store.Document().ok_or_else(Illegal)?;
            let document = document.borrow();
            let document = document.GetDocument();
            settings.policy = document.ContentSecurityPolicy().WorkerSnapshot();
            if url.scheme() == "data" {
                let opaque = document.SecurityContext().Origin().DeriveNewOpaqueOrigin();
                settings.origin = loader::network::FetchOrigin::Opaque(opaque.OpaqueNonce().unwrap());
                settings.storage_key = Arc::new(weborigin::security::StorageKey::CreateFirstParty(opaque.Key()));
            }
        }
        let started = main_script.ok_or(()).and_then(|main_script| {
            let startup = WorkerStartup {
                params: WorkerGlobalScopeParams {
                    settings,
                    url,
                    name: options.name.ToText(),
                    user_agent: environment.user_agent.clone(),
                    navigator_platform: environment.navigator_platform.to_string(),
                    gzip_os_code: environment.gzip_os_code,
                    hardware_concurrency: host.HardwareConcurrency(),
                    referrer: document_url,
                    secure_context,
                    script_type,
                    credentials,
                    blob_urls,
                },
                main_script,
            };
            let thread_host = host.clone();
            let thread_channels = channels.clone();
            host.SpawnWorkerThread(
                "DedicatedWorker thread".to_owned(),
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
        RegisterParentTaskSource(self.store, &worker);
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

/// Make `worker` a cross-thread task source of its Window's task runner.
/// The worker thread queues each parent task and wakes the document
/// thread; the Window's next turn calls `take`, which posts one Window task
/// per queued entry (DedicatedWorkerObjectProxy's PostCrossThreadTask to
/// the parent task runner, dedicated_worker_object_proxy.cc:64-128). Once
/// the thread exited and its last task was taken, the source unregisters
/// (ThreadedMessagingProxyBase::WorkerThreadTerminated).
fn RegisterParentTaskSource<S: WindowFetchStore>(store: &S, worker: &Rc<DedicatedWorker>) {
    let Some(runner) = store.FetchState().workers.task_runner.get().cloned() else {
        return;
    };
    let channels = worker.proxy.Channels().clone();
    let has_posted: Rc<dyn Fn() -> bool> =
        Rc::new(move || channels.HasParentTask() || channels.HasExited());
    let owner = store.WeakSelf();
    let weak_worker = Rc::downgrade(worker);
    let unregister = runner.unregister.clone();
    let post = runner.post.clone();
    let source = worker.source.clone();
    let take: Rc<dyn Fn()> = Rc::new(move || {
        let Some(worker) = weak_worker.upgrade() else {
            // The Worker object is gone (its proxy terminated the thread
            // and dropped the queued tasks): the source leaves.
            if let Some(id) = source.take() {
                unregister(id);
            }
            return;
        };
        let channels = worker.proxy.Channels().clone();
        // Read the exit first: every task the thread posted before exiting
        // is queued by then, so none is left behind the unregistration.
        let exited = channels.HasExited();
        while let Some(task) = channels.TakeParentTask() {
            worker.posted_tasks.set(worker.posted_tasks.get() + 1);
            let owner = owner.clone();
            let task_worker = Rc::downgrade(&worker);
            post(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
                let (Some(owner), Some(worker)) = (owner.upgrade(), task_worker.upgrade()) else {
                    return;
                };
                worker.posted_tasks.set(worker.posted_tasks.get().saturating_sub(1));
                RunParentTask(&*owner, &worker, task, runtime);
            }));
        }
        if exited {
            if let Some(id) = worker.source.take() {
                unregister(id);
            }
            if let Some(owner) = owner.upgrade() {
                UpdateWorkerActivity(&*owner, &worker);
            }
        }
    });
    worker.source.set(Some((runner.register)(has_posted, take)));
}

/// The Worker's cross-thread task source leaves its Window's task runner.
fn UnregisterParentTaskSource<S: WindowFetchStore>(store: &S, worker: &DedicatedWorker) {
    if let (Some(id), Some(runner)) = (
        worker.source.take(),
        store.FetchState().workers.task_runner.get(),
    ) {
        (runner.unregister)(id);
    }
}

/// One parent task of `worker`, in its own Window task.
fn RunParentTask<S: WindowFetchStore>(
    store: &S,
    worker: &Rc<DedicatedWorker>,
    task: ParentTask,
    runtime: &mut dyn JavaScriptHostRuntime,
) {
    if store.IsContextDestroyed() {
        return;
    }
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
    // MessagePort::EntanglePorts: the transferred pipe ends become new
    // ports of this Window (bridged to the worker thread's pipes).
    let channels = message
        .ports
        .into_iter()
        .map(|end| port_bridge::EntangleCrossThreadEnd(store, end))
        .collect();
    let (entangled, ports) = MessagePort::EntanglePorts(store, channels);
    if let Some(runner) = store.MessagePortTaskRunner() {
        for port in &entangled {
            port.BindTaskRunner(runner.clone());
        }
    }
    let event = MessageEvent::CreateSerialized(serialized, ports, clock.as_ref());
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
        UnregisterParentTaskSource(store, &worker);
        UpdateWorkerActivity(store, &worker);
    }
}

/// The Window store's binding of the Page's worker thread service.
pub fn BindWorkerThreadHost<S: WindowFetchStore>(store: &S, environment: WorkerEnvironment) {
    let _ = store.FetchState().workers.environment.set(environment);
}

/// The Window store's binding of its workers' parent task runner.
pub fn BindWorkerTaskRunner<S: WindowFetchStore>(store: &S, runner: WorkerTaskRunner) {
    store.FetchState().workers.BindTaskRunner(runner);
}

/// Whether a live worker of the Window registered an animation frame
/// callback and waits for the parent frame's next BeginFrame
/// (WorkerAnimationFrameProvider's BeginFrameProvider::RequestBeginFrame).
pub fn WorkersNeedBeginFrame<S: WindowFetchStore>(store: &S) -> bool {
    store
        .FetchState()
        .workers
        .live
        .borrow()
        .iter()
        .filter_map(Weak::upgrade)
        .any(|worker| worker.proxy.Channels().NeedsBeginFrame())
}

/// The parent frame's rendering opportunity reaches the Window's workers
/// that asked for a BeginFrame (BeginFrameProvider::OnBeginFrame on each
/// worker's thread): each gets one BeginFrame task at `frame_time`.
pub fn ForwardBeginFrameToWorkers<S: WindowFetchStore>(store: &S, frame_time: std::time::Instant) {
    let workers: Vec<Rc<DedicatedWorker>> = store
        .FetchState()
        .workers
        .live
        .borrow()
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    for worker in workers {
        worker.proxy.BeginFrame(frame_time);
    }
}

/// HTMLCanvasElement::SetOffscreenCanvasResource's main-thread task for a
/// placeholder canvas of this Window (`did_draw` is the canvas's DidDraw,
/// the Page's paint-resource invalidation): a frame an OffscreenCanvas
/// pushed from a worker thread (CanvasResourceDispatcher::
/// PostImageToPlaceholder -> UpdatePlaceholderImage, posted to the
/// placeholder's task runner) wakes the document thread, and the Window's
/// next turn takes it as a cross-thread task source that posts one task.
/// The source leaves once the placeholder is gone.
pub fn RegisterOffscreenCanvasPlaceholder<S: WindowFetchStore>(
    store: &S,
    placeholder: &Arc<canvas::offscreen_canvas_placeholder::OffscreenCanvasPlaceholder>,
    did_draw: Rc<dyn Fn()>,
) {
    let workers = &store.FetchState().workers;
    let (Some(runner), Some(host)) = (workers.TaskRunner(), workers.Host()) else {
        return;
    };
    placeholder.SetFrameNotifier(Some(host.DocumentThreadWake()));
    let weak = Arc::downgrade(placeholder);
    let has_posted: Rc<dyn Fn() -> bool> = {
        let weak = weak.clone();
        Rc::new(move || weak.upgrade().is_none_or(|placeholder| placeholder.HasUnseenFrame()))
    };
    let source = Rc::new(Cell::new(None::<u64>));
    let take: Rc<dyn Fn()> = {
        let source = source.clone();
        let unregister = runner.unregister.clone();
        let post = runner.post.clone();
        Rc::new(move || {
            let Some(placeholder) = weak.upgrade() else {
                if let Some(id) = source.take() {
                    unregister(id);
                }
                return;
            };
            if placeholder.TakeUnseenFrame() {
                let did_draw = did_draw.clone();
                post(Box::new(move |_runtime: &mut dyn JavaScriptHostRuntime| did_draw()));
            }
        })
    };
    source.set(Some((runner.register)(has_posted, take)));
}


