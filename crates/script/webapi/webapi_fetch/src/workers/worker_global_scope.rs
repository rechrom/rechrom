//! WorkerGlobalScope / DedicatedWorkerGlobalScope (core/workers/
//! worker_global_scope.cc, dedicated_worker_global_scope.cc at 6c1d401f):
//! the realm global host of a worker's own runtime, on the worker thread.
//!
//! [`WorkerGlobalScopeState`] is the global scope's native state: its URL
//! (WorkerGlobalScope::Url, the response URL once the main script loaded),
//! name, closing flag (WorkerGlobalScope::close), DOMTimers
//! ([`WorkerTimers`], DOMTimerCoordinator), fetches in flight, the worker's
//! transport and its DedicatedWorkerObjectProxy. [`DedicatedWorkerGlobalScope`]
//! is the `JavaScriptHostBindings` the runtime installs as the realm's
//! global: its native members (`__worker*`) are captured by the bootstrap
//! script (`worker_global_scope.js`), which installs the [Exposed=Worker]
//! interfaces over them. Every native member runs as a prepared
//! continuation, outside the host's borrow, because serialization,
//! importScripts and promise resolution run author code.

use crate::workers::messaging_proxy::{
    CrossThreadSourceLocation, DedicatedWorkerObjectProxy, TransferableMessage,
};
use crate::workers::worker_script_loader;
use javascript::javascript_runtime::{
    HostArgumentPolicy, HostCall, HostContinuation, HostMethodRef, HostObjectId, HostOperation,
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostBindings,
    JavaScriptHostRuntime, JavaScriptNull,
};
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::{quirks, Url};

/// The worker realm's bootstrap (the [Exposed=Worker] interfaces).
pub const BOOTSTRAP_SOURCE: &str = include_str!("worker_global_scope.js");

/// The global host's native members, captured and removed by the bootstrap.
const NATIVES: &[&str] = &[
    "__workerPostMessage",
    "__workerClose",
    "__workerImportScripts",
    "__workerSetTimer",
    "__workerClearTimer",
    "__workerStructuredClone",
    "__workerFetch",
    "__workerExceptionInfo",
    "__workerForwardError",
    "__workerRegister",
    "__workerScopeInfo",
    "__workerLocationHref",
    "__workerNow",
    "__workerParseURL",
    "__workerSetURL",
    "__workerEncodeUTF8",
    "__workerDecodeUTF8",
    "__workerRandomBytes",
];

/// The largest response body a worker fetch() of a data: URL decodes.
const MAX_DATA_URL_BYTES: usize = 256 * 1024 * 1024;

// DOMTimer (core/frame/dom_timer.cc): nested timers beyond this level are
// clamped to the minimum interval, as the Window's DOMTimers are.
const MAX_TIMER_NESTING_LEVEL: u32 = 6;
const MINIMUM_NESTED_TIMER_INTERVAL_MS: f64 = 4.0;

/// A DOMTimer's handler: a function, or source text to evaluate.
#[derive(Clone)]
pub enum TimerHandler {
    Function(JavaScriptFunction),
    Source(String),
}

/// One installed DOMTimer of the worker.
#[derive(Clone)]
pub struct WorkerTimer {
    pub handler: TimerHandler,
    pub arguments: Vec<HostValue>,
    pub due: Instant,
    pub interval_ms: f64,
    pub repeating: bool,
    pub nesting_level: u32,
}

/// DOMTimerCoordinator of the worker global scope: the installed timers by
/// id with an exact deadline index.
#[derive(Default)]
pub struct WorkerTimers {
    next_id: i32,
    timers: HashMap<i32, WorkerTimer>,
    deadlines: BTreeSet<(Instant, i32)>,
    /// The nesting level of the firing timer (DOMTimer::Fired).
    pub nesting_level: u32,
}

impl WorkerTimers {
    /// DOMTimer::DOMTimer through DOMTimerCoordinator::InstallNewTimeout
    /// (dom_timer_coordinator.cc: ids are positive and wrap).
    pub fn Install(
        &mut self,
        handler: TimerHandler,
        arguments: Vec<HostValue>,
        timeout_ms: f64,
        repeating: bool,
    ) -> i32 {
        self.next_id = if self.next_id >= i32::MAX || self.next_id < 1 {
            1
        } else {
            self.next_id + 1
        };
        let id = self.next_id;
        let timeout = if timeout_ms.is_finite() {
            timeout_ms.clamp(0.0, 2147483647.0)
        } else {
            0.0
        };
        let nesting_level = self.nesting_level.saturating_add(1);
        let timeout = if nesting_level > MAX_TIMER_NESTING_LEVEL {
            timeout.max(MINIMUM_NESTED_TIMER_INTERVAL_MS)
        } else {
            timeout
        };
        let due = Instant::now() + Duration::from_secs_f64(timeout / 1000.0);
        if let Some(previous) = self.timers.insert(
            id,
            WorkerTimer {
                handler,
                arguments,
                due,
                interval_ms: timeout.max(1.0),
                repeating,
                nesting_level,
            },
        ) {
            self.deadlines.remove(&(previous.due, id));
        }
        self.deadlines.insert((due, id));
        id
    }
    /// DOMTimer::RemoveByID.
    pub fn Remove(&mut self, id: i32) {
        if let Some(timer) = self.timers.remove(&id) {
            self.deadlines.remove(&(timer.due, id));
        }
    }
    pub fn NextDue(&self) -> Option<Instant> {
        self.deadlines.first().map(|&(due, _)| due)
    }
    /// The earliest timer due at `now`; a repeating timer is rescheduled
    /// (with the nesting clamp) before its handler runs.
    pub fn TakeDue(&mut self, now: Instant) -> Option<WorkerTimer> {
        let &(due, id) = self.deadlines.first()?;
        if due > now {
            return None;
        }
        self.deadlines.remove(&(due, id));
        let mut timer = self.timers.get(&id)?.clone();
        if timer.repeating {
            timer.nesting_level = timer.nesting_level.saturating_add(1);
            if timer.nesting_level > MAX_TIMER_NESTING_LEVEL {
                timer.interval_ms = timer.interval_ms.max(MINIMUM_NESTED_TIMER_INTERVAL_MS);
            }
            let next = Instant::now() + Duration::from_secs_f64(timer.interval_ms / 1000.0);
            if let Some(stored) = self.timers.get_mut(&id) {
                stored.due = next;
                stored.interval_ms = timer.interval_ms;
                stored.nesting_level = timer.nesting_level;
            }
            self.deadlines.insert((next, id));
        } else {
            self.timers.remove(&id);
        }
        Some(timer)
    }
    /// The global scope's teardown stops its timers.
    pub fn Clear(&mut self) {
        self.timers.clear();
        self.deadlines.clear();
    }
}

/// A fetch() of the worker in flight (FetchManager::Loader over the
/// worker's transport): its promise's resolving functions.
struct PendingFetch {
    operation: Box<dyn XMLHttpRequestOperation>,
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    url: String,
}

/// A completed fetch() the worker loop settles in its own task.
pub struct FetchCompletion {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    url: String,
    response: Result<XMLHttpResponseData, ()>,
}

/// GlobalScopeCreationParams: what the parent hands the worker thread.
pub struct WorkerGlobalScopeParams {
    pub url: Url,
    pub name: String,
    pub user_agent: String,
    pub hardware_concurrency: u32,
    /// The parent Document's URL (the worker's referrer).
    pub referrer: String,
    /// The parent's secure context state (isSecureContext).
    pub secure_context: bool,
}

/// WorkerGlobalScope / DedicatedWorkerGlobalScope native state.
pub struct WorkerGlobalScopeState {
    url: RefCell<Url>,
    name: String,
    user_agent: String,
    hardware_concurrency: u32,
    referrer: String,
    secure_context: bool,
    time_origin: Instant,
    time_origin_epoch_ms: f64,
    proxy: DedicatedWorkerObjectProxy,
    transport: RefCell<Option<Box<dyn XMLHttpRequestTransport>>>,
    closing: Cell<bool>,
    timers: RefCell<WorkerTimers>,
    fetches: RefCell<Vec<PendingFetch>>,
    callbacks: RefCell<HashMap<String, JavaScriptFunction>>,
}

impl WorkerGlobalScopeState {
    pub fn new(
        params: WorkerGlobalScopeParams,
        proxy: DedicatedWorkerObjectProxy,
        transport: Option<Box<dyn XMLHttpRequestTransport>>,
    ) -> Rc<Self> {
        let time_origin_epoch_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0);
        Rc::new(Self {
            url: RefCell::new(params.url),
            name: params.name,
            user_agent: params.user_agent,
            hardware_concurrency: params.hardware_concurrency,
            referrer: params.referrer,
            secure_context: params.secure_context,
            time_origin: Instant::now(),
            time_origin_epoch_ms,
            proxy,
            transport: RefCell::new(transport),
            closing: Cell::new(false),
            timers: RefCell::new(WorkerTimers::default()),
            fetches: RefCell::new(Vec::new()),
            callbacks: RefCell::new(HashMap::new()),
        })
    }
    /// WorkerGlobalScope::Url.
    pub fn Url(&self) -> Url {
        self.url.borrow().clone()
    }
    /// WorkerGlobalScope::InitializeURL (worker_global_scope.cc:821-836):
    /// the main script's response URL.
    pub fn InitializeURL(&self, url: Url) {
        *self.url.borrow_mut() = url;
    }
    pub fn Referrer(&self) -> &str {
        &self.referrer
    }
    pub fn Proxy(&self) -> &DedicatedWorkerObjectProxy {
        &self.proxy
    }
    /// The worker's transport, lent for one synchronous load.
    pub fn WithTransport<R>(
        &self,
        run: impl FnOnce(Option<&mut Box<dyn XMLHttpRequestTransport>>) -> R,
    ) -> R {
        let mut transport = self.transport.borrow_mut();
        run(transport.as_mut())
    }
    /// WorkerGlobalScope::close was called (`closing_`).
    pub fn IsClosing(&self) -> bool {
        self.closing.get()
    }
    /// The bootstrap's entry point `name` (`__workerRegister`).
    pub fn Callback(&self, name: &str) -> Option<JavaScriptFunction> {
        self.callbacks.borrow().get(name).cloned()
    }
    pub fn Timers(&self) -> &RefCell<WorkerTimers> {
        &self.timers
    }
    pub fn HasPendingFetches(&self) -> bool {
        !self.fetches.borrow().is_empty()
    }
    /// The fetches whose load finished, removed from the in-flight list.
    pub fn TakeCompletedFetches(&self) -> Vec<FetchCompletion> {
        let mut completed = Vec::new();
        let mut fetches = self.fetches.borrow_mut();
        let mut index = 0;
        while index < fetches.len() {
            let response = match fetches[index].operation.Poll() {
                Ok(Some(response)) => Ok(response),
                Ok(None) => {
                    index += 1;
                    continue;
                }
                Err(_) => Err(()),
            };
            let fetch = fetches.remove(index);
            completed.push(FetchCompletion {
                resolve: fetch.resolve,
                reject: fetch.reject,
                url: fetch.url,
                response,
            });
        }
        completed
    }
    /// The global scope's teardown (WorkerGlobalScope::Dispose): its
    /// timers, fetches and the bootstrap's callbacks release their script
    /// values before the realm.
    pub fn Dispose(&self) {
        self.timers.borrow_mut().Clear();
        let fetches = std::mem::take(&mut *self.fetches.borrow_mut());
        drop(fetches);
        let callbacks = std::mem::take(&mut *self.callbacks.borrow_mut());
        drop(callbacks);
        let transport = self.transport.borrow_mut().take();
        drop(transport);
    }
}

impl FetchCompletion {
    /// Settle the promise: a Response record ([status, statusText, url,
    /// header name / value list, body]) or a TypeError ("Failed to fetch").
    pub fn Settle(self, runtime: &mut dyn JavaScriptHostRuntime) {
        match self.response {
            Ok(response) => {
                let mut headers = Vec::with_capacity(response.headers.len() * 2 + 2);
                let mut has_content_type = false;
                for (name, value) in response.headers {
                    has_content_type |= name.eq_ignore_ascii_case("content-type");
                    headers.push(HostValue::String(name));
                    headers.push(HostValue::String(value));
                }
                if !has_content_type && !response.mime_type.is_empty() {
                    headers.push(HostValue::String("content-type".into()));
                    headers.push(HostValue::String(response.mime_type));
                }
                let url = if response.final_url.is_empty() {
                    self.url
                } else {
                    response.final_url
                };
                let record = HostValue::Array(vec![
                    HostValue::Number(response.status as f64),
                    HostValue::String(String::new()),
                    HostValue::String(url),
                    HostValue::Array(headers),
                    HostValue::Bytes(Arc::from(response.body)),
                ]);
                Settle(runtime, &self.resolve, record);
            }
            Err(()) => {
                let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, "Failed to fetch");
                Settle(runtime, &self.reject, error);
            }
        }
    }
}

fn Settle(runtime: &mut dyn JavaScriptHostRuntime, function: &JavaScriptFunction, value: HostValue) {
    let result = runtime.CallValue(
        &HostValue::JavaScriptFunction(function.clone()),
        &HostValue::default(),
        &[value],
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

/// A DOMException the bootstrap throws: `[name, message]`.
fn DOMFailure(name: &str, message: String) -> HostResult {
    Value(HostValue::Array(vec![
        HostValue::String(name.into()),
        HostValue::String(message),
    ]))
}

fn Failed(result: &HostResult) -> bool {
    result.thrown.is_some() || result.exception.is_some()
}

/// IDL DOMString conversion of an argument the bootstrap already converted.
fn Text(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> Result<String, HostResult> {
    match value {
        HostValue::String(text) => return Ok(text.clone()),
        HostValue::String16(units) => return Ok(String::from_utf16_lossy(units)),
        _ => {}
    }
    let converted = runtime.ToString(value);
    if Failed(&converted) {
        return Err(converted);
    }
    Ok(match &converted.value {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        other => runtime
            .PrimitiveString(other)
            .map(|units| String::from_utf16_lossy(&units))
            .unwrap_or_default(),
    })
}

fn Number(runtime: &mut dyn JavaScriptHostRuntime, value: &HostValue) -> f64 {
    match value {
        HostValue::Number(number) => *number,
        HostValue::Boolean(flag) => f64::from(u8::from(*flag)),
        _ => {
            let converted = runtime.ToNumber(value);
            match converted.value {
                HostValue::Number(number) if !Failed(&converted) => number,
                _ => f64::NAN,
            }
        }
    }
}

/// A serialization failure: a DataCloneError for the bootstrap to throw,
/// or the author exception rethrown as is.
fn SerializationFailure(
    error: javascript::JavaScriptSerializationError,
    clone_shape: bool,
) -> HostResult {
    match error {
        javascript::JavaScriptSerializationError::DataCloneError(message) => {
            if clone_shape {
                Value(HostValue::Array(vec![
                    HostValue::default(),
                    HostValue::String("DataCloneError".into()),
                    HostValue::String(message),
                ]))
            } else {
                DOMFailure("DataCloneError", message)
            }
        }
        javascript::JavaScriptSerializationError::Exception { value, exception } => HostResult {
            thrown: Some(value),
            exception: Some(exception),
            ..Default::default()
        },
    }
}

/// The URL record's components in the bootstrap's order (DOMURLUtils
/// getters: href, origin, protocol, username, password, host, hostname,
/// port, pathname, search, hash).
fn URLParts(url: &Url) -> HostValue {
    HostValue::Array(
        [
            quirks::href(url).to_owned(),
            quirks::origin(url),
            quirks::protocol(url).to_owned(),
            quirks::username(url).to_owned(),
            quirks::password(url).to_owned(),
            quirks::host(url).to_owned(),
            quirks::hostname(url).to_owned(),
            quirks::port(url).to_owned(),
            quirks::pathname(url).to_owned(),
            quirks::search(url).to_owned(),
            quirks::hash(url).to_owned(),
        ]
        .into_iter()
        .map(HostValue::String)
        .collect(),
    )
}

/// NavigatorID::platform (navigator_id.cc:61-84).
fn Platform() -> String {
    if cfg!(target_os = "macos") {
        "MacIntel".into()
    } else if cfg!(target_os = "windows") {
        "Win32".into()
    } else {
        format!("Linux {}", std::env::consts::ARCH)
    }
}

/// One native member call, outside the host's borrow.
fn InvokeNative(
    state: &Rc<WorkerGlobalScopeState>,
    member: &str,
    args: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let argument = |index: usize| args.get(index).cloned().unwrap_or_default();
    match member {
        // DedicatedWorkerGlobalScope::postMessage (dedicated_worker_global_
        // scope.cc:413-465): serialize with the transfer list's
        // ArrayBuffers (PostMessageHelper::SerializeMessageByMove), then
        // DedicatedWorkerObjectProxy::PostMessageToWorkerObject.
        "__workerPostMessage" => {
            match runtime.SerializeWithTransfer(&argument(0), args.get(1..).unwrap_or(&[])) {
                Ok(serialized) => {
                    state.proxy.PostMessageToWorkerObject(TransferableMessage {
                        message: serialized.StorageBytes(),
                    });
                    HostResult::default()
                }
                Err(error) => SerializationFailure(error, false),
            }
        }
        // WorkerGlobalScope::close (worker_global_scope.cc:274-278).
        "__workerClose" => {
            state.closing.set(true);
            HostResult::default()
        }
        // WorkerGlobalScope::ImportScriptsInternal (worker_global_scope.cc:
        // 319-428): parse every URL first, then fetch and run each in order;
        // a script's exception is rethrown.
        "__workerImportScripts" => {
            let base = state.Url();
            let mut urls = Vec::with_capacity(args.len());
            for value in args {
                let text = match Text(runtime, value) {
                    Ok(text) => text,
                    Err(error) => return error,
                };
                match base.join(&text) {
                    Ok(url) => urls.push(url),
                    Err(_) => {
                        return DOMFailure("SyntaxError", format!("The URL '{text}' is invalid."))
                    }
                }
            }
            for url in urls {
                let loaded = state.WithTransport(|transport| {
                    worker_script_loader::Load(transport, &url, &state.referrer, false, &state.proxy)
                });
                let script = match loaded {
                    Ok(script) => script,
                    Err(message) => return DOMFailure("NetworkError", message),
                };
                let source: Vec<u16> = script.source.encode_utf16().collect();
                let result = runtime.EvaluateClassicScript(&source, url.as_str());
                if Failed(&result) {
                    return result;
                }
            }
            HostResult::default()
        }
        // WindowOrWorkerGlobalScope setTimeout / setInterval (DOMTimer).
        "__workerSetTimer" => {
            let handler = match args.first() {
                Some(HostValue::JavaScriptFunction(function)) => {
                    TimerHandler::Function(function.clone())
                }
                Some(value) => match runtime.CallableFunction(value) {
                    Some(function) => TimerHandler::Function(function),
                    None => match Text(runtime, value) {
                        Ok(source) => TimerHandler::Source(source),
                        Err(error) => return error,
                    },
                },
                None => TimerHandler::Source(String::new()),
            };
            let timeout = args.get(1).map_or(0.0, |value| Number(runtime, value));
            let repeating = matches!(args.get(2), Some(HostValue::Boolean(true)));
            let arguments = args.get(3..).map(<[HostValue]>::to_vec).unwrap_or_default();
            let id = state
                .timers
                .borrow_mut()
                .Install(handler, arguments, timeout, repeating);
            Value(HostValue::Number(f64::from(id)))
        }
        // clearTimeout / clearInterval (DOMTimer::RemoveByID).
        "__workerClearTimer" => {
            let id = Number(runtime, &argument(0));
            if id.is_finite() {
                state.timers.borrow_mut().Remove(id as i32);
            }
            HostResult::default()
        }
        // UniversalGlobalScope::structuredClone (universal_global_scope.cc:
        // 70-110): serialize with the transfer list, then deserialize.
        "__workerStructuredClone" => {
            let serialized =
                match runtime.SerializeWithTransfer(&argument(0), args.get(1..).unwrap_or(&[])) {
                    Ok(serialized) => serialized,
                    Err(error) => return SerializationFailure(error, true),
                };
            match runtime.Deserialize(&serialized) {
                Ok(value) => Value(HostValue::Array(vec![value])),
                Err(error) => SerializationFailure(error, true),
            }
        }
        // GlobalFetch::ScopedFetcher::Fetch (global_fetch.cc:65-170) over
        // the worker's transport: the promise of the response record.
        "__workerFetch" => {
            let capability = match runtime.NewPromiseCapability() {
                Ok(capability) => capability,
                Err(exception) => {
                    return HostResult {
                        exception: Some(exception),
                        ..Default::default()
                    }
                }
            };
            let promise = capability.promise.clone();
            let reject = |runtime: &mut dyn JavaScriptHostRuntime| {
                let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, "Failed to fetch");
                Settle(runtime, &capability.reject, error);
            };
            let url = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let method = match Text(runtime, &argument(1)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let body = match args.get(2) {
                Some(HostValue::Bytes(bytes)) => bytes.to_vec(),
                Some(HostValue::String(text)) => text.clone().into_bytes(),
                _ => Vec::new(),
            };
            let mut headers = Vec::new();
            for pair in args.get(3..).unwrap_or(&[]).chunks(2) {
                if let [name, value] = pair {
                    let name = match Text(runtime, name) {
                        Ok(text) => text,
                        Err(error) => return error,
                    };
                    let value = match Text(runtime, value) {
                        Ok(text) => text,
                        Err(error) => return error,
                    };
                    headers.push((name, value));
                }
            }
            let Ok(url) = state.Url().join(&url) else {
                reject(&mut *runtime);
                return Value(promise);
            };
            match url.scheme() {
                "data" if method == "GET" => {
                    match loader::network::DecodeStaticDataURL(url.as_str(), MAX_DATA_URL_BYTES) {
                        Ok((bytes, mime_type)) => FetchCompletion {
                            resolve: capability.resolve.clone(),
                            reject: capability.reject.clone(),
                            url: url.as_str().to_owned(),
                            response: Ok(XMLHttpResponseData {
                                expected_content_length: Some(bytes.len() as u64),
                                headers: Vec::new(),
                                status: 200,
                                final_url: url.as_str().to_owned(),
                                mime_type,
                                body: bytes,
                            }),
                        }
                        .Settle(runtime),
                        Err(_) => reject(&mut *runtime),
                    }
                }
                "http" | "https" => {
                    let started = state.WithTransport(|transport| {
                        transport.map(|transport| {
                            transport.Start(&XMLHttpRequestData {
                                method,
                                url: url.as_str().to_owned(),
                                referrer: state.referrer.clone(),
                                body,
                                headers,
                            })
                        })
                    });
                    match started {
                        Some(Ok(operation)) => state.fetches.borrow_mut().push(PendingFetch {
                            operation,
                            resolve: capability.resolve.clone(),
                            reject: capability.reject.clone(),
                            url: url.as_str().to_owned(),
                        }),
                        _ => reject(&mut *runtime),
                    }
                }
                _ => reject(&mut *runtime),
            }
            Value(promise)
        }
        // The message and location of a thrown value (v8::Message), for the
        // ErrorEvent the bootstrap dispatches: [message, url, line, column].
        "__workerExceptionInfo" => {
            let message = runtime.ExceptionMessage(&argument(0));
            let (url, line, column) = message.location.map_or((String::new(), 0, 0), |location| {
                (location.source_name, location.line, location.column + 1)
            });
            Value(HostValue::Array(vec![
                HostValue::String16(message.message.into()),
                HostValue::String(url),
                HostValue::Number(line as f64),
                HostValue::Number(column as f64),
            ]))
        }
        // WorkerGlobalScope::ExceptionThrown -> DedicatedWorkerObjectProxy::
        // ReportException (worker_global_scope.cc:807-812) for an error the
        // global scope's ErrorEvent did not cancel.
        "__workerForwardError" => {
            let message = Text(runtime, &argument(0)).unwrap_or_default();
            let url = Text(runtime, &argument(1)).unwrap_or_default();
            let line = Number(runtime, &argument(2));
            let column = Number(runtime, &argument(3));
            state.proxy.ReportException(
                message,
                CrossThreadSourceLocation {
                    url,
                    line: if line.is_finite() { line.max(0.0) as u32 } else { 0 },
                    column: if column.is_finite() { column.max(0.0) as u32 } else { 0 },
                },
            );
            HostResult::default()
        }
        // The bootstrap's entry points the worker loop calls.
        "__workerRegister" => {
            let name = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let function = match args.get(1) {
                Some(HostValue::JavaScriptFunction(function)) => Some(function.clone()),
                Some(value) => runtime.CallableFunction(value),
                None => None,
            };
            if let Some(function) = function {
                state.callbacks.borrow_mut().insert(name, function);
            }
            HostResult::default()
        }
        // The global scope's fixed facts (name, origin, WorkerNavigator,
        // the time origin, isSecureContext).
        "__workerScopeInfo" => Value(HostValue::Record(vec![
            ("name".into(), HostValue::String(state.name.clone())),
            (
                "origin".into(),
                HostValue::String(state.Url().origin().ascii_serialization()),
            ),
            ("userAgent".into(), HostValue::String(state.user_agent.clone())),
            ("platform".into(), HostValue::String(Platform())),
            (
                "hardwareConcurrency".into(),
                HostValue::Number(f64::from(state.hardware_concurrency)),
            ),
            ("timeOrigin".into(), HostValue::Number(state.time_origin_epoch_ms)),
            ("secure".into(), HostValue::Boolean(state.secure_context)),
        ])),
        // WorkerLocation's URL (WorkerGlobalScope::Url).
        "__workerLocationHref" => Value(HostValue::String(state.Url().as_str().to_owned())),
        // WorkerPerformance::now: milliseconds since the time origin.
        "__workerNow" => Value(HostValue::Number(
            state.time_origin.elapsed().as_secs_f64() * 1000.0,
        )),
        // KURL(base, input) for URL / WorkerLocation: the record's
        // components, or null when parsing fails.
        "__workerParseURL" => {
            let input = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            let base = match args.get(1) {
                None | Some(HostValue::Undefined(_)) => None,
                Some(value) => match Text(runtime, value) {
                    Ok(text) => Some(text),
                    Err(error) => return error,
                },
            };
            let parsed = match base {
                Some(base) => Url::parse(&base)
                    .ok()
                    .and_then(|base| Url::options().base_url(Some(&base)).parse(&input).ok()),
                None => Url::parse(&input).ok(),
            };
            Value(parsed.map_or(HostValue::Null(JavaScriptNull), |url| URLParts(&url)))
        }
        // A DOMURLUtils setter on the record `href`: the new href.
        "__workerSetURL" => {
            let (href, component, value) = match (
                Text(runtime, &argument(0)),
                Text(runtime, &argument(1)),
                Text(runtime, &argument(2)),
            ) {
                (Ok(href), Ok(component), Ok(value)) => (href, component, value),
                _ => return Value(HostValue::Null(JavaScriptNull)),
            };
            let Ok(mut url) = Url::parse(&href) else {
                return Value(HostValue::Null(JavaScriptNull));
            };
            match component.as_str() {
                "protocol" => {
                    let _ = quirks::set_protocol(&mut url, &value);
                }
                "username" => {
                    let _ = quirks::set_username(&mut url, &value);
                }
                "password" => {
                    let _ = quirks::set_password(&mut url, &value);
                }
                "host" => {
                    let _ = quirks::set_host(&mut url, &value);
                }
                "hostname" => {
                    let _ = quirks::set_hostname(&mut url, &value);
                }
                "port" => {
                    let _ = quirks::set_port(&mut url, &value);
                }
                "pathname" => quirks::set_pathname(&mut url, &value),
                "search" => quirks::set_search(&mut url, &value),
                "hash" => quirks::set_hash(&mut url, &value),
                _ => {}
            }
            Value(HostValue::String(url.as_str().to_owned()))
        }
        // TextEncoder::encode (modules/encoding/text_encoder.cc): UTF-8.
        "__workerEncodeUTF8" => {
            let text = match Text(runtime, &argument(0)) {
                Ok(text) => text,
                Err(error) => return error,
            };
            Value(HostValue::Bytes(Arc::from(text.into_bytes())))
        }
        // TextDecoder::decode (text_decoder.cc) for UTF-8: the BOM removed
        // unless ignoreBOM, U+FFFD replacement unless fatal (null).
        "__workerDecodeUTF8" => {
            let bytes: &[u8] = match args.first() {
                Some(HostValue::Bytes(bytes)) => bytes,
                _ => &[],
            };
            let ignore_bom = matches!(args.get(1), Some(HostValue::Boolean(true)));
            let fatal = matches!(args.get(2), Some(HostValue::Boolean(true)));
            let bytes = if ignore_bom {
                bytes
            } else {
                bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
            };
            if fatal {
                return Value(match std::str::from_utf8(bytes) {
                    Ok(text) => HostValue::String(text.to_owned()),
                    Err(_) => HostValue::Null(JavaScriptNull),
                });
            }
            Value(HostValue::String(String::from_utf8_lossy(bytes).into_owned()))
        }
        // Crypto::getRandomValues' entropy (base::RandBytes).
        "__workerRandomBytes" => {
            let count = Number(runtime, &argument(0));
            let count = if count.is_finite() {
                count.clamp(0.0, 65536.0) as usize
            } else {
                0
            };
            let mut bytes = vec![0u8; count];
            crate::window_fetch::RandomBytes(&mut bytes);
            Value(HostValue::Bytes(Arc::from(bytes)))
        }
        _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation"),
    }
}

/// The realm global host of a dedicated worker (V8's
/// DedicatedWorkerGlobalScope global object).
pub struct DedicatedWorkerGlobalScope {
    state: Rc<WorkerGlobalScopeState>,
}

impl DedicatedWorkerGlobalScope {
    pub fn new(state: Rc<WorkerGlobalScopeState>) -> Self {
        Self { state }
    }
}

impl JavaScriptHostBindings for DedicatedWorkerGlobalScope {
    fn GlobalNames(&self) -> Vec<String> {
        NATIVES.iter().map(|&name| name.to_owned()).collect()
    }
    fn IsGlobalOperation(&self, name: &str) -> bool {
        NATIVES.contains(&name)
    }
    /// postMessage / structuredClone keep the transfer list's ArrayBuffers
    /// (and the message) as themselves; the byte-consuming members read
    /// ArrayBuffers as bytes.
    fn ArgumentPolicy(&self, _receiver: HostObjectId, member: &str) -> HostArgumentPolicy {
        match member {
            "__workerFetch" | "__workerDecodeUTF8" | "__workerEncodeUTF8" => {
                HostArgumentPolicy::Values
            }
            _ => HostArgumentPolicy::ValuesKeepingBuffers,
        }
    }
    fn PrepareInvocation(&mut self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.binding.is_some()
            || !NATIVES.contains(&call.member)
        {
            return None;
        }
        let state = self.state.clone();
        let member = call.member.to_owned();
        let arguments = call.arguments.to_vec();
        Some(Box::new(move |runtime| {
            InvokeNative(&state, &member, &arguments, runtime)
        }))
    }
    fn Invoke(&mut self, call: &HostCall<'_>) -> HostResult {
        if call.receiver == 0
            && call.operation == HostOperation::kGet
            && NATIVES.contains(&call.member)
        {
            return Value(HostValue::Method(HostMethodRef {
                receiver: 0,
                name: call.member.to_owned(),
            }));
        }
        HostResult {
            handled: false,
            ..Default::default()
        }
    }
}
