//! The fetch area's Window members over the Window's wrapper store: fetch()
//! (GlobalFetch::ScopedFetcher::Fetch, core/fetch/global_fetch.cc:65-170,
//! and FetchManager::Loader, fetch_manager.cc), the routing of the Blob,
//! File, FormData, URL, URLSearchParams, Request and Response members
//! (`body_bindings::DispatchBody`), XMLHttpRequest over the Window's
//! ThreadableLoader (core/xmlhttprequest) and the MessageChannels,
//! MessagePorts and MessageEvents (core/messaging).
//!
//! The facade owns the store (wrapper identities, trace graph, script
//! invocations) and lends it as [`WindowFetchStore`]; the per-API state
//! lives in [`WindowFetchState`], held by the store, and the per-API logic
//! is [`WindowFetch`], implemented for every store.
//!
//! fetch(): the Request is the result of invoking the initial value of
//! Request as constructor (`__fetchRequest`, captured by the DOM
//! bootstrap); the area prepares the load (`global_fetch`), the Window's
//! loader runs it and its networking task settles the promise with a
//! native Response. An abort of the request's signal cancels the load and
//! rejects with the signal's reason (FetchManager::Loader::Abort), once the
//! abort steps that ran the algorithm return.
//!
//! XMLHttpRequest: the request state machine is
//! `xml_http_request::XMLHttpRequest`; its loads go through the Window's
//! `XMLHttpRequestLoader` (the `doors::XMLHttpRequestLoaderHost` door) and
//! its events through the Window's listener invocation
//! (`doors::XMLHttpRequestEventDispatcher`); a request in flight is an
//! [ActiveScriptWrappable] root.
//!
//! Messaging: a generated member runs in the Window's script invocation
//! (postMessage serializes, a MessageEvent's data deserializes); the accept
//! and connection-error tasks it asks for are posted on the Window's
//! posted-message task source (TaskType::kPostedMessage, MessagePort's
//! `accept_message_task_runner_`), one task per message, as the port's
//! connector does.

use crate::doors::{XMLHttpRequestEventDispatcher, XMLHttpRequestProgress};
use crate::global_fetch::{self, FetchStart};
use crate::messaging::{
    DispatchMessaging, MessagePort, MessagePortChannel, MessagingBinding, MessagingTasks,
    PortTask, PortTaskRunner,
};
use crate::network_channels::{
    ChannelContext, ChannelEvent, ChannelMessageData, NetworkChannelClient,
};
use crate::promise::ScriptJSON;
use crate::request::Request;
use crate::script_value::{host, value};
use interaction::events::EventInit as NativeEventInit;
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use crate::xml_http_request::{
    LoaderClient, NativeCompletion, NativeResult, XMLHttpRequest, XMLHttpRequestLoader,
    XMLHttpResponseValue,
};
use interaction::abort::{
    AbortAlgorithm, AbortSignal, AbortSignalInvocation, AlgorithmHandle,
};
use interaction::script::{ScriptInvocation, ScriptNativeObject, SerializedScriptValue};
use interaction::events::{Event, EventClock, EventRef, EventTargetRef, MessageEvent};
use interaction::events::EventTarget;
use javascript::javascript_runtime::{
    HostExceptionContext, HostExceptionContextType, HostObjectRef, HostObjectTraceChange as C,
    HostResult, HostValue, JavaScriptExceptionKind,
    JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNull,
};
use std::any::Any;
use url::{Origin, Url};
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use webapi_bindings::idl::{IDLOperation, IntoIDLValue};

/// [ActiveScriptWrappable] root reason of a request in flight and of a port
/// with pending activity.
const PENDING_ACTIVITY_ROOT: u64 = 13;

/// Hands a native XMLHttpRequest's loader completion to its request in the
/// Window's wrapper store, with the request's start and end as
/// DOMHighResTimeStamps (its resource timing entry) and the turn's host
/// runtime.
pub type XMLHttpRequestCompletion =
    Rc<dyn Fn(NativeCompletion, f64, f64, &mut dyn JavaScriptHostRuntime)>;

/// Posts one task on the Window's posted-message task source.
pub type PostedMessageTaskRunner = Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>)>;

/// Cross-thread task sources of the Window. Storage, locks, channels and
/// optional modules share this runner even without a worker thread service.
#[derive(Clone)]
pub struct WindowTaskRunner {
    /// Post one task on the Window's task runner (kPostedMessage).
    pub post: Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>)>,
    /// Register a cross-thread task source: `has_posted` reads whether the
    /// source queued tasks, `take` moves them onto the Window's
    /// queue at the start of its next turn. Returns the source's id.
    pub register: Rc<dyn Fn(Rc<dyn Fn() -> bool>, Rc<dyn Fn()>) -> u64>,
    /// Unregister a cross-thread task source.
    pub unregister: Rc<dyn Fn(u64)>,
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

/// A fetch() in flight: its promise's resolving functions and the abort
/// algorithm registered on its request's signal.
struct PendingFetch {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    _abort: Option<Rc<AlgorithmHandle>>,
}

/// The fetch area's per-Window state in the Window's wrapper store.
#[derive(Default)]
pub struct WindowFetchState {
    /// The bootstrap's initial Request constructor (`__fetchRequest`).
    fetch_request: RefCell<Option<JavaScriptFunction>>,
    /// The fetch() loads in flight by loader id.
    fetches: RefCell<foundation::IdMap<u64, PendingFetch>>,
    /// The aborts the current invocation settles (loader id, reason).
    fetch_aborts: Rc<RefCell<Vec<(u64, HostValue)>>>,
    /// The Window's request loader and the requests in flight.
    xhr_loader: OnceCell<Rc<RefCell<XMLHttpRequestLoader>>>,
    xhr_pending: RefCell<HashSet<u64>>,
    /// The Window's posted-message task source and the started ports.
    posted_message: OnceCell<PostedMessageTaskRunner>,
    message_ports_pending: RefCell<HashSet<u64>>,
    /// The realm's intrinsic JSON.parse / JSON.stringify, captured by the
    /// bootstrap before author script runs (v8::JSON::Parse / Stringify).
    script_json: RefCell<(Option<JavaScriptFunction>, Option<JavaScriptFunction>)>,
    /// The Window's Navigation owner and Event::timeStamp context.
    pub navigation: crate::navigation::NavigationState,
    /// The Window's TrustedTypePolicyFactory per world.
    pub trusted_types: crate::trusted_types::TrustedTypesState,
    /// The Window's AbortSignal context.
    pub abort: crate::abort_context::AbortContextState,
    /// The realm's queuing strategy size functions (core/streams).
    pub queuing_strategies: crate::streams::queuing_strategy::QueuingStrategyState,
    /// The bootstrap's ArrayBuffer steps of the byte streams
    /// (`__streamsArrayBuffer`, `streams::array_buffer`).
    pub streams_array_buffers: RefCell<Option<JavaScriptFunction>>,
    /// The realm's intrinsic RegExp as URLPattern compiles and matches its
    /// component expressions (`__urlPatternRegExp`,
    /// `url_pattern::script_regexp`).
    pub url_pattern_regexp: RefCell<Option<JavaScriptFunction>>,
    task_runner: OnceCell<WindowTaskRunner>,
    /// The FileReader wrappers rooted by pending activity (core/fileapi).
    file_readers_pending: RefCell<HashSet<u64>>,
    /// The BroadcastChannel wrappers rooted by their connection
    /// (modules/broadcastchannel).
    broadcast_channels_pending: RefCell<HashSet<u64>>,
    /// The wrappers of the network channels (WebSocket, EventSource) with
    /// pending activity.
    network_channels_pending: RefCell<HashSet<u64>>,
    /// The Window's DOMScheduler and its posted tasks (core/scheduler).
    pub scheduler: crate::scheduler::SchedulerState,
    /// The Window's LockManager and its requests (modules/locks).
    pub locks: crate::locks::LockManagerState,
    /// The Window's Permissions (modules/permissions).
    pub permissions: crate::permissions::PermissionsState,
    /// The Window's StorageManager (modules/quota).
    pub storage: crate::storage_manager::StorageManagerState,
    /// The promise settlements abort algorithms queued for the end of the
    /// aborting invocation (an AbortAlgorithm has no script runtime):
    /// DOMTask::OnAbort and LockRequestImpl::Abort rejections.
    deferred_settlements: RefCell<Vec<Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>>>,
}

impl WindowFetchState {
    pub(crate) fn TaskRunner(&self) -> Option<WindowTaskRunner> {
        self.task_runner.get().cloned()
    }

    pub fn Settings(&self, document: &dom::Document) -> Option<loader::fetch::FetchClientSettings> {
        Some(self.xhr_loader.get()?.borrow().Settings(document))
    }

    /// Whether a fetch() abort (or another abort algorithm's settlement)
    /// waits for the end of the invocation.
    pub fn HasFetchAborts(&self) -> bool {
        !self.fetch_aborts.borrow().is_empty() || !self.deferred_settlements.borrow().is_empty()
    }
    /// Queue a settlement an abort algorithm caused for the end of the
    /// current invocation (`WindowFetch::RunFetchAborts`).
    pub(crate) fn DeferSettlement(&self, settlement: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) {
        self.deferred_settlements.borrow_mut().push(settlement);
    }
}

/// One event invocation of the Window (its AbortSignal invocation and
/// listener invoker over the current host runtime).
pub trait WindowEventInvocation {
    /// The invocation as AbortSignal algorithms and listeners see it.
    fn Signal(&self) -> &dyn AbortSignalInvocation;
    /// Run `callback` with the invocation's host runtime.
    fn WithRuntime(&self, callback: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime));
}

/// The Window's wrapper store as the fetch area's Window members borrow it.
pub trait WindowFetchStore: FetchBindingsHost + 'static {
    /// Fallback for embeddings without a network loader wake.
    fn CrossThreadWake(&self) -> Option<crate::broadcast_channel::BroadcastWake> {
        None
    }
    /// The fetch area's state of this Window.
    fn FetchState(&self) -> &WindowFetchState;
    /// This store, weakly (tasks and completions outlive the call).
    fn WeakSelf(&self) -> Weak<Self>
    where
        Self: Sized;
    /// The DOMException factory (name, message).
    fn Exception(&self, name: &str, message: &str) -> HostValue;
    /// Run `callback` with the Window's event invocation over `runtime`.
    fn WithEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn WindowEventInvocation),
    );
    /// Run `callback` with the Window's script invocation over `runtime`.
    fn WithScriptInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScriptInvocation),
    );
    /// ProgressEvent::Create, trusted (the events area's ProgressEvent).
    fn CreateProgressEvent(
        &self,
        clock: &dyn EventClock,
        event_type: &str,
        progress: XMLHttpRequestProgress,
    ) -> EventRef;
    /// Performance::AddResourceTiming of a finished load (the Window's
    /// Performance): its URL, initiator type, start and end, and the
    /// ResourceTimingInfo members its response carries (status, MIME type,
    /// body size).
    #[allow(clippy::too_many_arguments)]
    fn AddResourceTiming(
        &self,
        name: String,
        initiator_type: &str,
        start: f64,
        end: f64,
        response_status: u16,
        content_type: &str,
        body_size: u64,
    );
    /// FormData(form, submitter) over the Page's form construction door.
    fn ConstructFormData(
        &self,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult;
    /// The EventTarget of the AbortSignal bound at `id` (the events area's
    /// listener target).
    fn CreateAbortTarget(&self, id: u64, signal: Weak<AbortSignal>) -> Rc<EventTarget>;
    /// The store's host object namespace, while it lives.
    fn WindowNamespace(&self) -> Option<javascript::javascript_runtime::JavaScriptHostObjectNamespace>;
    /// LocalDOMWindow::history() (the Window area's History).
    fn CurrentHistory(&self) -> Option<Rc<interaction::navigation::History>>;
}

/// v8::JSON::Parse / Stringify over the realm's intrinsic JSON functions,
/// captured by the bootstrap before author script runs.
pub struct RealmJSON {
    pub parse: Option<JavaScriptFunction>,
    pub stringify: Option<JavaScriptFunction>,
}

impl RealmJSON {
    fn Call(
        function: &Option<JavaScriptFunction>,
        runtime: &mut dyn JavaScriptHostRuntime,
        argument: HostValue,
    ) -> HostResult {
        match function {
            Some(function) => runtime.CallValue(
                &HostValue::JavaScriptFunction(function.clone()),
                &HostValue::default(),
                &[argument],
            ),
            None => HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the realm's JSON functions are unavailable",
            ),
        }
    }
}

impl ScriptJSON for RealmJSON {
    fn ParseJSON(&self, runtime: &mut dyn JavaScriptHostRuntime, text: &str) -> HostResult {
        Self::Call(&self.parse, runtime, HostValue::String(text.to_owned()))
    }
    fn StringifyJSON(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        value: &HostValue,
    ) -> HostResult {
        let mut result = Self::Call(&self.stringify, runtime, value.clone());
        // The serialized string crosses as a string value, not as a script
        // value handle.
        if let HostValue::JavaScriptValue(_) = &result.value {
            if let Some(units) = runtime.PrimitiveString(&result.value) {
                result.value = HostValue::String16(units);
            }
        }
        result
    }
}

/// base::RandBytes.
pub fn RandomBytes(bytes: &mut [u8]) {
    getrandom::fill(bytes).expect("the platform random source");
}

/// The abort algorithm of a fetch() in flight (fetch_manager.cc's
/// Loader::Abort): the reason is recorded for the aborting invocation,
/// which cancels the load and rejects the promise when it returns.
struct FetchAbortAlgorithm {
    aborts: Weak<RefCell<Vec<(u64, HostValue)>>>,
    id: u64,
    signal: Weak<AbortSignal>,
}

impl AbortAlgorithm for FetchAbortAlgorithm {
    fn Run(&self, invocation: &dyn AbortSignalInvocation) {
        let (Some(aborts), Some(signal)) = (self.aborts.upgrade(), self.signal.upgrade()) else {
            return;
        };
        let reason = host(&signal.Reason(invocation));
        aborts.borrow_mut().push((self.id, reason));
    }
}

/// XMLHttpRequest's events in one Window event invocation.
struct XMLHttpRequestEvents<'a, S: WindowFetchStore> {
    store: &'a S,
    invocation: &'a dyn WindowEventInvocation,
}

impl<S: WindowFetchStore> XMLHttpRequestEventDispatcher for XMLHttpRequestEvents<'_, S> {
    /// EventTarget::DispatchEvent of a trusted XMLHttpRequest event at
    /// `target`, with this invocation's listener invoker.
    fn DispatchEvent(
        &self,
        target: &Rc<EventTarget>,
        event_type: &'static str,
        progress: Option<XMLHttpRequestProgress>,
    ) {
        let Some(clock) = self.store.Clock() else {
            return;
        };
        if target.GetExecutionContext().is_none() {
            return;
        }
        // XMLHttpRequest's progress events are trusted ProgressEvents
        // (xml_http_request.cc DispatchProgressEvent); readystatechange is a
        // plain Event.
        let event = match progress {
            Some(progress) => self.store.CreateProgressEvent(clock.as_ref(), event_type, progress),
            None => {
                let event = EventRef::new(Event::CreateWithType(event_type, clock.as_ref()));
                event.borrow_mut().BaseEventMut().SetTrusted(true);
                event
            }
        };
        let current: EventTargetRef = target.clone();
        target.DispatchEventInternalWithTarget(
            &event,
            current,
            Some(self.invocation.Signal().EventListenerInvoker()),
        );
    }
}

fn Native<T: Any>(store: &impl FetchBindingsHost, id: u64) -> Option<Rc<T>> {
    NativeFromValue::<T>(store, &HostValue::Object(HostObjectRef { id }))
}

/// Call a promise's resolving function; whether the call returned without
/// throwing (the "fetch" trace's `settled` field).
fn Settle(
    runtime: &mut dyn JavaScriptHostRuntime,
    function: &JavaScriptFunction,
    value: HostValue,
) -> bool {
    let result = runtime.CallValue(
        &HostValue::JavaScriptFunction(function.clone()),
        &HostValue::default(),
        &[value],
    );
    let settled = result.thrown.is_none() && result.exception.is_none();
    if let Some(thrown) = result.thrown {
        runtime.ReportException(&thrown);
    }
    settled
}

/// The ExceptionContext of the Window's fetch() (V8Window's generated
/// fetch callback, kOperationInvoke). GlobalFetch::fetch runs
/// Request::Create on fetch's own ExceptionState (global_fetch.cc:79-85),
/// so a Request construction failure is "Failed to execute 'fetch' on
/// 'Window': ...", rejected by the callback's ExceptionToRejectPromiseScope.
const FETCH_EXCEPTION_CONTEXT: HostExceptionContext = HostExceptionContext {
    kind: HostExceptionContextType::kOperationInvoke,
    class_name: "Window",
    property_name: "fetch",
};

/// The context the generated Request constructor gives its exceptions
/// (`binding_member::ExceptionContextOf`, kConstructorOperationInvoke).
const REQUEST_CONSTRUCTOR_CONTEXT: &str = "Failed to construct 'Request': ";

/// `message` of a Request construction failure under fetch()'s
/// ExceptionContext instead of the Request constructor's.
fn FetchExceptionMessage(message: &str) -> String {
    FETCH_EXCEPTION_CONTEXT
        .AddExceptionContext(message.strip_prefix(REQUEST_CONSTRUCTOR_CONTEXT).unwrap_or(message))
}

/// The rejection reason of a fetch() whose Request construction threw
/// (`result` of invoking `__fetchRequest`). A host exception (an
/// ExceptionState throw of Request::Create) carries fetch()'s context; a
/// thrown error the generated Request constructor gave its own context is
/// re-attributed to fetch(); any other thrown value (an author exception
/// from a RequestInit getter, rethrown as Blink's RethrowV8Exception does)
/// rejects unchanged.
fn FetchRejectionReason(runtime: &mut dyn JavaScriptHostRuntime, result: HostResult) -> HostValue {
    match (result.thrown, result.exception) {
        (Some(thrown), _) => {
            if runtime.IsObject(&thrown) {
                let message = runtime.GetProperty(&thrown, "message");
                if message.thrown.is_none() && message.exception.is_none() {
                    if let Some(text) = runtime.PrimitiveString(&message.value) {
                        let text = String::from_utf16_lossy(&text);
                        if text.starts_with(REQUEST_CONSTRUCTOR_CONTEXT) {
                            let _ = runtime.SetProperty(
                                &thrown,
                                "message",
                                &HostValue::String(FetchExceptionMessage(&text)),
                            );
                        }
                    }
                }
            }
            thrown
        }
        (None, Some(exception)) if exception.kind != JavaScriptExceptionKind::kRuntimeError => {
            runtime.NewError(exception.kind, &FetchExceptionMessage(&exception.message))
        }
        (None, Some(exception)) => runtime.NewError(exception.kind, &exception.message),
        (None, None) => HostValue::default(),
    }
}

/// The fetch area's Window members, for every Window store.
pub trait WindowFetch: WindowFetchStore + Sized {
    // ---- routing (moved from the facade's `window_store.rs`) ----

    /// The fetch area's Window host members: `__fetchStart`, the
    /// `__navigation*` operations (LocalDOMWindow::history() answers
    /// `__navigationHistoryWindow`), the `__trustedTypes*` operations, and
    /// the `__abort*` names, which no generated member uses.
    fn InvokeHostMember(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if member == "__fetchStart" && receiver == 0 {
            return self.FetchStart(args, runtime);
        }
        let state = self.FetchState();
        if member.starts_with("__trustedTypes") {
            return state
                .trusted_types
                .Invoke(self, receiver, member, args, runtime);
        }
        if member.starts_with("__navigation") {
            let mut result = HostResult::default();
            self.WithScriptInvocation(runtime, &mut |i| {
                result = if member == "__navigationHistoryWindow" && receiver == 0 {
                    HostResult {
                        value: self
                            .CurrentHistory()
                            .map(|history| host(&i.NativeObjectValue(history)))
                            .unwrap_or_default(),
                        ..Default::default()
                    }
                } else {
                    state.navigation.Invoke(self, i, receiver, member, args)
                };
            });
            return result;
        }
        HostResult::Failure(
            JavaScriptExceptionKind::kTypeError,
            "Illegal AbortSignal invocation",
        )
    }

    /// One generated member of the fetch area's interfaces
    /// (`bindings`) on wrapper `receiver`, with the current script
    /// invocation.
    fn DispatchGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let state = self.FetchState();
        let result = if interface == "Headers" {
            crate::bindings::DispatchHeaders(self, receiver, operation, member, args)
        } else if matches!(interface, "TextEncoder" | "TextDecoder") {
            // modules/encoding: encodeInto writes into the caller's view
            // through the realm runtime.
            crate::encoding::DispatchEncoding(
                self,
                interface,
                receiver,
                operation,
                member,
                args,
                Some(&mut *runtime),
            )
        } else if crate::url_pattern::AVAILABLE && crate::url_pattern::binding::IsURLPattern(interface) {
            // core/url_pattern: the component expressions compile and match
            // with the realm's intrinsic RegExp.
            let regexp = state.url_pattern_regexp.borrow().clone();
            crate::url_pattern::binding::DispatchURLPattern(
                self,
                receiver,
                operation,
                member,
                args,
                regexp,
                &mut *runtime,
            )
        } else if interface == "FormDataEvent" {
            crate::form_data_event::DispatchFormDataEvent(self, receiver, operation, member, args)
        } else if crate::messaging::IsMessaging(interface) {
            // core/messaging: postMessage serializes and a MessageEvent's
            // data deserializes in the Window's script invocation.
            self.DispatchMessagingGenerated(interface, receiver, operation, member, args, runtime)
        } else if crate::body_bindings::IsBody(interface) {
            self.DispatchBodyGenerated(interface, receiver, operation, member, args, runtime)
        } else if crate::streams::IsStreams(interface)
            || crate::streams::queuing_strategy::IsQueuingStrategy(interface)
        {
            self.DispatchStreamsGenerated(interface, receiver, operation, member, args, runtime)
        } else if crate::bindings::IsXMLHttpRequest(interface) {
            self.DispatchXMLHttpRequestGenerated(interface, receiver, operation, member, args, runtime)
        } else if interface == "FileReader" {
            self.DispatchFileReaderGenerated(receiver, operation, member, args, runtime)
        } else if interface == "BroadcastChannel" {
            self.DispatchBroadcastChannelGenerated(receiver, operation, member, args, runtime)
        } else if interface == "Scheduler" {
            // core/scheduler: postTask / yield create their promises in
            // the realm runtime and post to the web scheduling queues.
            crate::scheduler::Dispatch(self, None, Some(&mut *runtime), interface, receiver, operation, member, args)
        } else if crate::scheduler::IsScheduler(interface) {
            // TaskController.abort / setPriority and TaskSignal's
            // AbortSignal members dispatch `abort` and `prioritychange` in
            // the Window's event invocation.
            if self.IsContextDestroyed() || self.Clock().is_none() {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "native TaskSignal execution context is unavailable",
                );
            }
            let mut result = None;
            self.WithEventInvocation(runtime, &mut |i| {
                result = crate::scheduler::Dispatch(self, Some(i.Signal()), None, interface, receiver, operation, member, args);
            });
            result
        } else if crate::locks::IsLocks(interface) {
            // modules/locks: request / query create their promises in the
            // realm runtime; grants arrive as Window tasks.
            crate::locks::Dispatch(self, Some(&mut *runtime), interface, receiver, operation, member, args)
        } else if crate::permissions::IsPermissions(interface) {
            crate::permissions::Dispatch(self, Some(&mut *runtime), interface, receiver, operation, member, args)
        } else if interface == "StorageManager" {
            crate::storage_manager::Dispatch(self, Some(&mut *runtime), operation, member, args)
        } else if interface == "ClipboardItem" {
            // modules/clipboard: the constructor converts its values to
            // promises and getType reacts to them in the realm runtime.
            crate::clipboard_item::Dispatch(self, &mut *runtime, receiver, operation, member, args)
        } else if crate::websocket::IsWebSocket(interface) || interface == "EventSource" {
            // modules/websockets and modules/eventsource over the Window's
            // networking task source.
            self.DispatchNetworkChannelGenerated(interface, receiver, operation, member, args)
        } else if crate::bindings::IsNavigation(interface) {
            // The Navigation API runs in the Window's script invocation
            // ([CallWith=ScriptState]: promises, serialization, intercept
            // handlers).
            let mut result = None;
            self.WithScriptInvocation(runtime, &mut |i| {
                result = crate::bindings::DispatchNavigation(
                    &state.navigation,
                    self,
                    i,
                    interface,
                    receiver,
                    operation,
                    member,
                    args,
                );
            });
            result
        } else if crate::bindings::IsNavigationEvent(interface) {
            // PopStateEvent / ErrorEvent / NavigationCurrentEntryChangeEvent
            // retain script values: the Window's script invocation, with
            // the Window's History for PopStateEvent.state.
            let mut result = None;
            self.WithScriptInvocation(runtime, &mut |i| {
                let history = self.CurrentHistory();
                result = crate::bindings::DispatchNavigationEvent(
                    &state.navigation,
                    self,
                    i,
                    history.as_ref(),
                    interface,
                    receiver,
                    operation,
                    member,
                    args,
                );
            });
            result
        } else if crate::bindings::IsTrustedTypes(interface) {
            crate::bindings::DispatchTrustedTypes(
                &state.trusted_types,
                self,
                runtime,
                interface,
                receiver,
                operation,
                member,
                args,
            )
        } else {
            if self.IsContextDestroyed() || self.Clock().is_none() {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kRuntimeError,
                    "native AbortSignal execution context is unavailable",
                );
            }
            let mut result = None;
            self.WithEventInvocation(runtime, &mut |i| {
                result = crate::bindings::DispatchAbort(
                    self,
                    i.Signal(),
                    interface,
                    receiver,
                    operation,
                    member,
                    args,
                );
            });
            result
        };
        result.filter(|result| result.handled).unwrap_or_else(|| {
            HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
        })
    }

    /// ExecutionContext teardown of the Trusted Types factories, the
    /// Navigation root, the requests and the fetches in flight (the facade
    /// orders it with the other areas' teardown).
    fn TrustedTypesContextDestroyed(&self) {
        self.FetchState().trusted_types.ContextDestroyed(self);
    }
    fn NavigationContextDestroyed(&self) {
        self.FetchState().navigation.ContextDestroyed(self);
    }

    // ---- realm services ----

    /// The bootstrap's capture of the realm's intrinsic JSON functions
    /// (`__jsonParse`, `__jsonStringify`).
    fn BindScriptJSON(&self, name: &str, callback: &JavaScriptFunction) {
        let mut json = self.FetchState().script_json.borrow_mut();
        match name {
            "__jsonParse" => json.0 = Some(callback.clone()),
            "__jsonStringify" => json.1 = Some(callback.clone()),
            // core/streams' ArrayBuffer steps (`streams::array_buffer`).
            "__streamsArrayBuffer" => {
                *self.FetchState().streams_array_buffers.borrow_mut() = Some(callback.clone())
            }
            // URLPattern's ScriptRegexp (`url_pattern::script_regexp`).
            "__urlPatternRegExp" if crate::url_pattern::AVAILABLE => {
                *self.FetchState().url_pattern_regexp.borrow_mut() = Some(callback.clone())
            }
            _ => {}
        }
    }

    /// v8::JSON::Parse / Stringify of this realm.
    fn ScriptJSON(&self) -> RealmJSON {
        let json = self.FetchState().script_json.borrow();
        RealmJSON {
            parse: json.0.clone(),
            stringify: json.1.clone(),
        }
    }

    /// ExecutionContext::BaseURL: the Window's Document's base URL.
    fn BaseURL(&self) -> String {
        self.Document()
            .map(|document| document.borrow().GetDocument().BaseURL().AsStr().to_owned())
            .unwrap_or_default()
    }

    /// The Window's Document's URL.
    fn DocumentURL(&self) -> String {
        self.Document()
            .map(|document| document.borrow().GetDocument().DocumentURL().to_owned())
            .unwrap_or_default()
    }

    // ---- fetch() ----

    /// The DOM bootstrap's capture of the initial Request constructor.
    fn BindFetchRequestConstructor(&self, callback: &JavaScriptFunction) {
        *self.FetchState().fetch_request.borrow_mut() = Some(callback.clone());
    }

    /// The Window's identity in the "fetch" trace instants (its loader's
    /// `TraceId`; 0 before the loader is bound).
    fn FetchTraceWindow(&self) -> f64 {
        self.FetchState()
            .xhr_loader
            .get()
            .and_then(|loader| loader.try_borrow().ok().map(|loader| loader.TraceId()))
            .unwrap_or(0) as f64
    }

    /// The Response wrapper of `response`.
    fn ResponseValue(&self, response: Rc<crate::response::Response>) -> HostValue {
        let id = self.EnsureObject(response.clone());
        self.Trace(response);
        self.NativeValue(id)
    }

    /// GlobalFetch::fetch(input, init): the promise of a Response. "Let |r|
    /// be the associated request of the result of invoking the initial
    /// value of Request as constructor with |input| and |init| as
    /// arguments. If this throws an exception, reject |p| with it." The
    /// bootstrap's `__fetchRequest` constructs the Request and hands its
    /// wrapper back to [`Self::FetchStart`] (`__fetchStart`), which returns
    /// the promise.
    fn Fetch(&self, args: &[HostValue], runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let constructor = self.FetchState().fetch_request.borrow().clone();
        let (Some(constructor), false) = (constructor, self.IsContextDestroyed()) else {
            return match crate::promise::Rejected(
                runtime,
                JavaScriptExceptionKind::kTypeError,
                "The global scope is shutting down.",
            ) {
                Ok(value) => HostResult {
                    value,
                    ..Default::default()
                },
                Err(_) => HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "The global scope is shutting down.",
                ),
            };
        };
        let input = args.first().cloned().unwrap_or_default();
        let init = args.get(1).cloned().unwrap_or_default();
        let created = runtime.CallValue(
            &HostValue::JavaScriptFunction(constructor),
            &HostValue::default(),
            &[input, init],
        );
        if created.thrown.is_none() && created.exception.is_none() {
            return created;
        }
        let reason = FetchRejectionReason(runtime, created);
        match crate::promise::RejectedWith(runtime, reason) {
            Ok(value) => HostResult {
                value,
                ..Default::default()
            },
            Err(_) => HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "fetch() could not create its promise",
            ),
        }
    }

    /// ScopedFetcher::Fetch after Request::Create: start the load of the
    /// Request wrapper `args[0]` and return its promise.
    fn FetchStart(&self, args: &[HostValue], runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let capability = match runtime.NewPromiseCapability() {
            Ok(capability) => capability,
            Err(exception) => {
                return HostResult {
                    exception: Some(exception),
                    ..Default::default()
                }
            }
        };
        let promise = HostResult {
            value: capability.promise.clone(),
            ..Default::default()
        };
        let window = self.FetchTraceWindow();
        // `reason`: 1 context destroyed, 2 no Request, 3 aborted signal, 4
        // StartFetch failed (blob: or body), 5 no loader.
        let rejected_at_start = |reason: f64| {
            browser_tracing::instant(
                "fetch",
                "FetchRejectedAtStart",
                &[("window", window), ("reason", reason)],
            );
        };
        let type_error = |runtime: &mut dyn JavaScriptHostRuntime, message: &str| {
            let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, message);
            Settle(runtime, &capability.reject, error);
        };
        if self.IsContextDestroyed() {
            rejected_at_start(1.0);
            type_error(runtime, "The global scope is shutting down.");
            return promise;
        }
        let request = args
            .first()
            .and_then(|value| NativeFromValue::<Request>(self, value));
        let Some(request) = request else {
            rejected_at_start(2.0);
            type_error(runtime, "Failed to fetch");
            return promise;
        };
        if browser_tracing::enabled() {
            browser_tracing::instant_with_text(
                "fetch",
                "FetchRequestCreated",
                request.url.as_str(),
                &[
                    ("window", window),
                    ("pending_fetches", self.FetchState().fetches.borrow().len() as f64),
                ],
            );
        }
        // FetchManager::Fetch: an aborted signal rejects with its reason.
        if let Err(reason) = request.signal.ThrowIfAborted() {
            rejected_at_start(3.0);
            Settle(runtime, &capability.reject, host(&reason));
            return promise;
        }
        let referrer = self.DocumentURL();
        match global_fetch::StartFetch(self, &request, &referrer) {
            Err(_) => {
                rejected_at_start(4.0);
                type_error(runtime, "Failed to fetch")
            }
            Ok(FetchStart::Response(response)) => {
                let value = self.ResponseValue(response);
                Settle(runtime, &capability.resolve, value);
                browser_tracing::instant(
                    "fetch",
                    "FetchPromiseResolved",
                    &[("window", window), ("request", 0.0), ("blob", 1.0)],
                );
            }
            Ok(FetchStart::Network(data)) => {
                let state = self.FetchState();
                let Some(loader) = state.xhr_loader.get().cloned() else {
                    rejected_at_start(5.0);
                    type_error(runtime, "Failed to fetch");
                    return promise;
                };
                let id = loader.borrow_mut().StartFetch(&data);
                let Some(id) = id else {
                    rejected_at_start(6.0);
                    type_error(runtime, "Failed to fetch");
                    return promise;
                };
                let abort = request.signal.AddScopedAlgorithm(Rc::new(FetchAbortAlgorithm {
                    aborts: Rc::downgrade(&state.fetch_aborts),
                    id,
                    signal: Rc::downgrade(&request.signal),
                }));
                state.fetches.borrow_mut().insert(
                    id,
                    PendingFetch {
                        resolve: capability.resolve.clone(),
                        reject: capability.reject.clone(),
                        _abort: abort,
                    },
                );
                browser_tracing::instant(
                    "fetch",
                    "FetchQueued",
                    &[
                        ("window", window),
                        ("request", id as f64),
                        ("pending_fetches", state.fetches.borrow().len() as f64),
                    ],
                );
            }
        }
        promise
    }

    /// Navigator.sendBeacon (navigator_beacon.cc:63-164, the generated
    /// Navigator's host member): `arguments` are the converted url and the
    /// optional data. A raised TypeError is thrown; the result is whether
    /// the beacon was queued on the Window's loader (`beacon`).
    fn SendBeacon(&self, arguments: &[HostValue]) -> HostResult {
        if self.IsContextDestroyed() {
            // CanSendBeacon: a detached Window sends nothing.
            return webapi_bindings::host_result::value(HostValue::Boolean(false));
        }
        let Some(loader) = self.FetchState().xhr_loader.get().cloned() else {
            return webapi_bindings::host_result::value(HostValue::Boolean(false));
        };
        let url = arguments.first().cloned().unwrap_or_default();
        match crate::beacon::SendBeacon(
            self,
            &loader,
            &RandomBytes,
            &self.BaseURL(),
            &self.DocumentURL(),
            &url,
            arguments.get(1),
        ) {
            Ok(queued) => webapi_bindings::host_result::value(HostValue::Boolean(queued)),
            Err(error) => error.IntoHostResult(),
        }
    }

    /// The Window's networking task delivers fetch() load `id`: resolve
    /// with the network Response, or reject with "Failed to fetch".
    fn CompleteFetch(&self, id: u64, result: NativeResult, runtime: &mut dyn JavaScriptHostRuntime) {
        let window = self.FetchTraceWindow();
        let Some(pending) = self.FetchState().fetches.borrow_mut().remove(&id) else {
            // No promise waits for this load (aborted, torn down, or a
            // completion handed to another Window's store).
            browser_tracing::instant(
                "fetch",
                "FetchCompletionUnmatched",
                &[("window", window), ("request", id as f64)],
            );
            return;
        };
        let pending_fetches = self.FetchState().fetches.borrow().len() as f64;
        match result {
            NativeResult::Finished(response) => {
                let value = self.ResponseValue(global_fetch::NetworkResponse(response));
                let settled = Settle(runtime, &pending.resolve, value);
                browser_tracing::instant(
                    "fetch",
                    "FetchPromiseResolved",
                    &[
                        ("window", window),
                        ("request", id as f64),
                        ("settled", settled as u8 as f64),
                        ("pending_fetches", pending_fetches),
                    ],
                );
            }
            NativeResult::Failed(_) | NativeResult::TimedOut | NativeResult::ChannelTask => {
                let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, "Failed to fetch");
                let settled = Settle(runtime, &pending.reject, error);
                browser_tracing::instant(
                    "fetch",
                    "FetchPromiseRejected",
                    &[
                        ("window", window),
                        ("request", id as f64),
                        ("settled", settled as u8 as f64),
                        ("pending_fetches", pending_fetches),
                    ],
                );
            }
        }
    }

    /// Loader::Abort for every fetch() whose signal aborted during the
    /// invocation that ends: cancel the load and reject with the reason.
    fn RunFetchAborts(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let state = self.FetchState();
        let aborted = std::mem::take(&mut *state.fetch_aborts.borrow_mut());
        for (id, reason) in aborted {
            let Some(pending) = state.fetches.borrow_mut().remove(&id) else {
                continue;
            };
            if let Some(loader) = state.xhr_loader.get() {
                loader.borrow_mut().CancelNative(id);
            }
            let settled = Settle(runtime, &pending.reject, reason);
            browser_tracing::instant(
                "fetch",
                "FetchAborted",
                &[
                    ("window", self.FetchTraceWindow()),
                    ("request", id as f64),
                    ("settled", settled as u8 as f64),
                ],
            );
        }
        // The scheduler tasks and lock requests their signals aborted
        // (DOMTask::OnAbort, LockRequestImpl::Abort), in abort order; a
        // settlement may abort again and queue more.
        loop {
            let settlements = std::mem::take(&mut *state.deferred_settlements.borrow_mut());
            if settlements.is_empty() {
                break;
            }
            for settlement in settlements {
                settlement(runtime);
            }
        }
    }

    // ---- scheduler, locks, permissions, storage (core/scheduler,
    // modules/locks, modules/permissions, modules/quota) ----

    /// The Window's web scheduling task queues (DOMScheduler's
    /// WebSchedulingTaskQueues).
    fn BindWebSchedulingTaskRunner(&self, runner: crate::doors::WebSchedulingTaskRunner) {
        self.FetchState().scheduler.BindTaskRunner(runner);
    }

    /// ExecutionContext teardown of the scheduler's posted tasks, the
    /// Window's locks and requests, and the supplements' roots.
    fn SchedulingContextDestroyed(&self) {
        crate::scheduler::ContextDestroyed(self);
        crate::locks::ContextDestroyed(self);
        crate::window_supplements::ContextDestroyed(self);
        self.FetchState().deferred_settlements.borrow_mut().clear();
    }

    fn BindWindowTaskRunner(&self, runner: WindowTaskRunner) {
        let _ = self.FetchState().task_runner.set(runner);
    }

    /// ExecutionContext teardown: fetches in flight are dropped.
    fn FetchContextDestroyed(&self) {
        let state = self.FetchState();
        let ids = {
            let mut fetches = state.fetches.borrow_mut();
            let ids: Vec<_> = fetches.keys().copied().collect();
            fetches.clear();
            ids
        };
        browser_tracing::instant(
            "fetch",
            "FetchContextDestroyed",
            &[("window", self.FetchTraceWindow()), ("dropped", ids.len() as f64)],
        );
        if let Some(loader) = state.xhr_loader.get() {
            for id in ids {
                loader.borrow_mut().DetachNative(id);
            }
        }
        state.fetch_aborts.borrow_mut().clear();
        self.FileReaderContextDestroyed();
        self.BroadcastChannelContextDestroyed();
        self.SchedulingContextDestroyed();
    }

    // ---- Blob, File, FormData, URL, URLSearchParams, Request, Response ----

    /// One generated member of Blob, File, FormData, URL, URLSearchParams,
    /// Request or Response on wrapper `receiver` (0 for a constructor or
    /// static operation), in the current script invocation.
    fn DispatchBodyGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        if self.IsContextDestroyed() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            ));
        }
        if interface == "FormData" && operation == IDLOperation::Construct {
            return Some(self.ConstructFormData(args, runtime));
        }
        if interface == "Response" && operation == IDLOperation::Get && member == "body" {
            browser_tracing::instant(
                "fetch",
                "FetchBodyStreamRead",
                &[("window", self.FetchTraceWindow()), ("response", receiver as f64)],
            );
            return Some(self.ResponseBody(receiver, runtime));
        }
        if interface == "Request" && operation == IDLOperation::Get && member == "body" {
            return Some(self.RequestBody(receiver, runtime));
        }
        if matches!(interface, "Blob" | "File") && operation == IDLOperation::Call && member == "stream" {
            return Some(self.BlobStream(receiver, runtime));
        }
        if interface == "Response"
            && matches!(member, "text" | "json" | "arrayBuffer" | "blob" | "formData" | "bytes")
        {
            // Body::text() and friends consume the body (the response holds
            // no loader slot: the load ended before the promise resolved).
            browser_tracing::instant(
                "fetch",
                "FetchBodyConsumed",
                &[("window", self.FetchTraceWindow()), ("response", receiver as f64)],
            );
        }
        let json = self.ScriptJSON();
        let base_url = self.BaseURL();
        crate::body_bindings::DispatchBody(
            crate::body_bindings::BodyBindingContext {
                stream_context: &|| crate::response::StreamContext {
                    buffers: self.FetchState().streams_array_buffers.borrow().clone().map(|f| {
                        crate::streams::array_buffer::ArrayBuffers::new(
                            value(HostValue::JavaScriptFunction(f))
                        )
                    }),
                    parse: json.parse.clone().map(|f| value(HostValue::JavaScriptFunction(f))),
                },
                store: self,
                runtime,
                json: &json,
                exception: &|name, message| self.Exception(name, message),
                random_bytes: &RandomBytes,
                base_url: &base_url,
                script: &|runtime, callback| self.WithScriptInvocation(runtime, callback),
            },
            interface,
            receiver,
            operation,
            member,
            args,
        )
    }

    /// Response::body, Body::body (body.cc:377-392): null for a null body,
    /// otherwise the BodyStreamBuffer's ReadableStream, created on the first
    /// read over the body's bytes as one Uint8Array chunk
    /// (`streams::CreateBodyStream`) and the same object afterwards.
    fn ResponseBody(&self, receiver: u64, runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let Some(response) = Native::<crate::response::Response>(self, receiver) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        let stream = match self.BodyStream(&response.body, runtime) {
            Ok(Some(stream)) => stream,
            Ok(None) => {
                return HostResult {
                    value: HostValue::Null(JavaScriptNull),
                    ..Default::default()
                }
            }
            Err(error) => return error,
        };
        // Response::Trace reaches the body's stream.
        self.Trace(response);
        let id = self.EnsureObject(stream);
        HostResult {
            value: self.NativeValue(id),
            ..Default::default()
        }
    }

    /// Request::body, Body::body (body.cc:377-392), as Response::body.
    fn RequestBody(&self, receiver: u64, runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let Some(request) = Native::<crate::request::Request>(self, receiver) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        let stream = match self.BodyStream(&request.body, runtime) {
            Ok(Some(stream)) => stream,
            Ok(None) => {
                return HostResult {
                    value: HostValue::Null(JavaScriptNull),
                    ..Default::default()
                }
            }
            Err(error) => return error,
        };
        // Request::Trace reaches the body's stream.
        self.Trace(request);
        let id = self.EnsureObject(stream);
        HostResult {
            value: self.NativeValue(id),
            ..Default::default()
        }
    }

    /// Body::body's stream (body.cc:377-392): `None` for a null body, the
    /// body's existing stream, or a new one over the body's bytes
    /// (BodyStreamBuffer over its BytesConsumer) kept on the body.
    fn BodyStream(
        &self,
        body: &crate::body::Body,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Option<Rc<crate::streams::ReadableStream>>, HostResult> {
        if let Some(stream) = body.Stream() {
            return Ok(Some(stream));
        }
        let Some(buffer) = body.Buffer() else {
            return Ok(None);
        };
        // BodyStreamBuffer::CloseAndLockAndDisturb (body_stream_buffer.cc:
        // 428-439). If a consumer took the bytes before the first getter,
        // materialize the already consumed stream without reading them again.
        let stream = if body.IsBodyUsed() {
            let stream = self.StreamOverBytes(&[], runtime)?;
            self.WithScriptInvocation(runtime, &mut |i| {
                crate::streams::LockAndDisturb(i, &stream);
                i.TraceNativeObject(stream.clone());
            });
            stream
        } else {
            let bytes = buffer.ReadSync().map_err(|error| error.IntoHostResult())?;
            self.StreamOverBytes(&bytes, runtime)?
        };
        body.SetStream(stream.clone());
        Ok(Some(stream))
    }

    /// A ReadableStream whose underlying source delivers `bytes` and closes
    /// (BodyStreamBuffer over a BytesConsumer whose bytes are all
    /// available): the bytes reach the stream as one Uint8Array chunk (an
    /// empty body enqueues nothing).
    fn StreamOverBytes(
        &self,
        bytes: &[u8],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Result<Rc<crate::streams::ReadableStream>, HostResult> {
        let chunk = if bytes.is_empty() {
            None
        } else {
            let created = runtime.CreateTypedArray("Uint8Array", bytes);
            if created.thrown.is_some() || created.exception.is_some() {
                return Err(created);
            }
            Some(crate::script_value::value(created.value))
        };
        let operations = self.FetchState().streams_array_buffers.borrow().clone()
            .ok_or_else(|| HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "The realm's ArrayBuffer operations are unavailable",
            ))?;
        let buffers = crate::streams::array_buffer::ArrayBuffers::new(
            value(HostValue::JavaScriptFunction(operations)),
        );
        let mut created = None;
        self.WithScriptInvocation(runtime, &mut |i| {
            let result = crate::streams::CreateBodyStream(i, buffers.clone(), chunk.clone());
            if let Ok(stream) = &result {
                i.TraceNativeObject(stream.clone());
            }
            created = Some(result);
        });
        created.ok_or_else(|| {
            HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window's script state is unavailable",
            )
        })?.map_err(|error| HostResult {
            thrown: Some(host(&error)),
            ..Default::default()
        })
    }

    /// Blob::stream (blob.cc:290-299): a new ReadableStream over a
    /// BlobBytesConsumer of the Blob's data (BodyStreamBuffer::Create),
    /// here its bytes as one Uint8Array chunk. A File receiver takes
    /// Blob's member.
    fn BlobStream(&self, receiver: u64, runtime: &mut dyn JavaScriptHostRuntime) -> HostResult {
        let Some(blob) = Native::<crate::blob::Blob>(self, receiver) else {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        };
        let bytes = match blob.Bytes() {
            Ok(bytes) => bytes,
            Err(error) => return error.IntoHostResult(),
        };
        let stream = match self.StreamOverBytes(&bytes, runtime) {
            Ok(stream) => stream,
            Err(error) => return error,
        };
        let id = self.EnsureObject(stream);
        HostResult {
            value: self.NativeValue(id),
            ..Default::default()
        }
    }
    // ---- ReadableStream (core/streams) ----

    /// One generated ReadableStream, ReadableStreamDefaultController,
    /// ReadableStreamDefaultReader, CountQueuingStrategy or
    /// ByteLengthQueuingStrategy member on wrapper `receiver` (0 for a
    /// constructor): the stream algorithms run author callbacks and settle
    /// promises in the Window's ScriptState invocation; a queuing
    /// strategy creates its size function with the call's runtime.
    fn DispatchStreamsGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        if self.IsContextDestroyed() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the Window execution context is destroyed",
            ));
        }
        if crate::streams::queuing_strategy::IsQueuingStrategy(interface) {
            let mut binding = crate::streams::queuing_strategy::QueuingStrategyBinding {
                state: &self.FetchState().queuing_strategies,
                store: self,
                runtime,
                receiver,
            };
            return crate::streams::queuing_strategy::DispatchQueuingStrategy(
                &mut binding,
                interface,
                operation,
                member,
                args,
            );
        }
        let mut result = None;
        self.WithScriptInvocation(runtime, &mut |invocation| {
            let array_buffers = self
                .FetchState()
                .streams_array_buffers
                .borrow()
                .clone()
                .map(|function| HostValue::JavaScriptFunction(function));
            result = crate::streams::DispatchStreams(
                self,
                invocation,
                array_buffers,
                interface,
                receiver,
                operation,
                member,
                args,
            );
        });
        result
    }

    // ---- XMLHttpRequest ----

    /// The Window's request loader (WindowJavaScriptBindings' `xhr`), bound
    /// once by the engine.
    fn BindXMLHttpRequestLoader(&self, loader: Rc<RefCell<XMLHttpRequestLoader>>) {
        assert!(
            self.FetchState().xhr_loader.set(loader).is_ok(),
            "one XMLHttpRequest loader per Window"
        );
    }

    /// The networking task's completion handler over this Window store.
    fn XMLHttpRequestCompletion(&self) -> XMLHttpRequestCompletion {
        let owner = self.WeakSelf();
        Rc::new(move |completion, start, end, runtime| {
            if let Some(owner) = owner.upgrade() {
                owner.CompleteXMLHttpRequest(completion, start, end, runtime);
            }
        })
    }

    /// One generated XMLHttpRequest / XMLHttpRequestUpload member on
    /// wrapper `receiver` (0 for the constructor); listeners run inside
    /// open(), send() and abort().
    fn DispatchXMLHttpRequestGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        let loader = self.FetchState().xhr_loader.get()?.clone();
        if self.IsContextDestroyed() || self.Clock().is_none() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "native XMLHttpRequest execution context is unavailable",
            ));
        }
        let document_url = self.DocumentURL();
        let mut result = None;
        self.WithEventInvocation(runtime, &mut |invocation| {
            result = if interface == "XMLHttpRequest"
                && operation == IDLOperation::Get
                && member == "response"
            {
                self.XMLHttpRequestResponse(receiver, invocation)
            } else {
                crate::bindings::DispatchXMLHttpRequest(
                    self,
                    &*loader,
                    &XMLHttpRequestEvents {
                        store: self,
                        invocation,
                    },
                    &document_url,
                    &RandomBytes,
                    interface,
                    receiver,
                    operation,
                    member,
                    args,
                )
            };
        });
        if let Some(request) = Native::<XMLHttpRequest>(self, receiver) {
            self.UpdateXMLHttpRequestActivity(&request);
        }
        result
    }

    /// XMLHttpRequest::response (xml_http_request.cc:447-475): text and
    /// null cross as values, the ArrayBuffer as bytes; ResponseJSON parses
    /// with the realm's intrinsic JSON and ResponseBlob is a native Blob.
    fn XMLHttpRequestResponse(
        &self,
        receiver: u64,
        invocation: &dyn WindowEventInvocation,
    ) -> Option<HostResult> {
        let request = Native::<XMLHttpRequest>(self, receiver)?;
        Some(match request.ResponseValue() {
            XMLHttpResponseValue::Text(text) => HostResult {
                value: text.IntoIDLValue(),
                ..Default::default()
            },
            XMLHttpResponseValue::Null => HostResult {
                value: HostValue::Null(JavaScriptNull),
                ..Default::default()
            },
            XMLHttpResponseValue::ArrayBuffer(bytes) => HostResult {
                value: HostValue::Bytes(bytes.into()),
                ..Default::default()
            },
            // ResponseJSON (xml_http_request.cc:405-424): v8::JSON::Parse of
            // the text; null when it does not parse.
            XMLHttpResponseValue::Json(text) => {
                let json = self.ScriptJSON();
                let mut parsed = HostResult::default();
                invocation.WithRuntime(&mut |runtime| parsed = json.ParseJSON(runtime, &text));
                if parsed.thrown.is_some() || parsed.exception.is_some() {
                    HostResult {
                        value: HostValue::Null(JavaScriptNull),
                        ..Default::default()
                    }
                } else {
                    parsed
                }
            }
            // ResponseBlob (xml_http_request.cc:477-505): a Blob of the
            // response bytes with the final MIME type.
            XMLHttpResponseValue::Blob { bytes, mime_type } => {
                let blob = crate::blob::Blob::FromBytes(bytes.into(), mime_type);
                let id = self.EnsureObject(blob);
                HostResult {
                    value: self.NativeValue(id),
                    ..Default::default()
                }
            }
        })
    }

    /// The Window networking task delivers one loader completion to its
    /// request (ThreadableLoaderClient::DidFinishLoading / DidFail, the
    /// timeout timer's HandleDidTimeout), after the resource timing entry.
    fn CompleteXMLHttpRequest(
        &self,
        completion: NativeCompletion,
        start: f64,
        end: f64,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        let request = match &completion.client {
            LoaderClient::XMLHttpRequest(client) => client.upgrade(),
            LoaderClient::Fetch => {
                // fetch()'s PerformanceResourceTiming entry (initiatorType
                // "fetch").
                if let NativeResult::Finished(response) = &completion.result {
                    self.AddResourceTiming(
                        response.final_url.clone(),
                        "fetch",
                        start,
                        end,
                        u16::try_from(response.status).unwrap_or(0),
                        &response.mime_type,
                        response.body.len() as u64,
                    );
                }
                return self.CompleteFetch(completion.id, completion.result, runtime);
            }
            LoaderClient::Beacon => {
                // The beacon's PerformanceResourceTiming entry
                // (fetch_initiator_type_names::kBeacon); no client waits.
                if let NativeResult::Finished(response) = &completion.result {
                    self.AddResourceTiming(
                        response.final_url.clone(),
                        "beacon",
                        start,
                        end,
                        u16::try_from(response.status).unwrap_or(0),
                        &response.mime_type,
                        response.body.len() as u64,
                    );
                }
                return;
            }
            // A WebSocket's or EventSource's networking task.
            LoaderClient::Channel(client) => {
                return self.RunNetworkChannelTask(client.clone(), runtime);
            }
        };
        let Some(request) = request else {
            return;
        };
        let Some(loader) = self.FetchState().xhr_loader.get().cloned() else {
            return;
        };
        if self.IsContextDestroyed() || self.Clock().is_none() {
            return;
        }
        let mut result = Some(completion.result);
        self.WithEventInvocation(runtime, &mut |invocation| {
            let events = XMLHttpRequestEvents {
                store: self,
                invocation,
            };
            match result.take().expect("one completion") {
                NativeResult::Finished(response) => {
                    // The load's PerformanceResourceTiming entry
                    // (initiatorType "xmlhttprequest").
                    self.AddResourceTiming(
                        response.final_url.clone(),
                        "xmlhttprequest",
                        start,
                        end,
                        u16::try_from(response.status).unwrap_or(0),
                        &response.mime_type,
                        response.body.len() as u64,
                    );
                    request.DidFinishLoading(&events, response);
                }
                NativeResult::Failed(_) => request.DidFail(&events, &*loader),
                NativeResult::TimedOut => request.DidTimeout(&events, &*loader),
                NativeResult::ChannelTask => {}
            }
        });
        self.UpdateXMLHttpRequestActivity(&request);
    }

    // ---- WebSocket, CloseEvent, EventSource ----

    /// The Window's facts its network channels read: the document's origin
    /// and security, and the base URL CompleteURL resolves against.
    fn NetworkChannelContext(&self) -> ChannelContext {
        let document = url::Url::parse(&self.DocumentURL())
            .or_else(|_| url::Url::parse("about:blank"))
            .expect("about:blank parses");
        let mut context = ChannelContext::ForURL(document);
        if let Ok(base) = url::Url::parse(&self.BaseURL()) {
            context.url = base;
        }
        context
    }

    /// One generated WebSocket, CloseEvent or EventSource member on wrapper
    /// `receiver` (0 for a constructor). Their events are dispatched only by
    /// networking tasks, so no listener runs inside a member.
    fn DispatchNetworkChannelGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
    ) -> Option<HostResult> {
        let loader = self.FetchState().xhr_loader.get()?.clone();
        if self.IsContextDestroyed() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "the execution context is destroyed",
            ));
        }
        let mut context = self.NetworkChannelContext();
        let result = if interface == "EventSource" {
            if receiver == 0 {
                context.settings = self.FetchSettings();
            }
            let mut binding = crate::event_source::EventSourceBinding {
                store: self,
                host: &*loader,
                context: &context,
                receiver,
            };
            crate::event_source::DispatchEventSource(&mut binding, operation, member, args)
        } else {
            let mut binding = crate::websocket::WebSocketBinding {
                store: self,
                host: &*loader,
                context: &context,
                receiver,
            };
            crate::websocket::DispatchWebSocket(&mut binding, interface, operation, member, args)
        };
        // The receiver, or the object a constructor created.
        let id = match (&result, receiver) {
            (_, receiver) if receiver != 0 => receiver,
            (Some(HostResult { value: HostValue::Object(object), .. }), _) => object.id,
            _ => 0,
        };
        if let Some(client) = self.NetworkChannelClientOf(id) {
            self.UpdateNetworkChannelActivity(&client);
        }
        result
    }

    /// The WebSocket or EventSource bound to wrapper `id`.
    fn NetworkChannelClientOf(&self, id: u64) -> Option<Rc<dyn NetworkChannelClient>> {
        if id == 0 {
            return None;
        }
        if let Some(socket) = Native::<crate::websocket::DOMWebSocket>(self, id) {
            return Some(socket as Rc<dyn NetworkChannelClient>);
        }
        Native::<crate::event_source::EventSource>(self, id)
            .map(|source| source as Rc<dyn NetworkChannelClient>)
    }

    /// One networking task of a WebSocket or EventSource: its network steps,
    /// then the events they dispatch, in order, at its EventTarget.
    fn RunNetworkChannelTask(
        &self,
        client: std::rc::Weak<dyn NetworkChannelClient>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        let Some(client) = client.upgrade() else {
            return;
        };
        let Some(loader) = self.FetchState().xhr_loader.get().cloned() else {
            return;
        };
        if self.IsContextDestroyed() {
            return;
        }
        let events = client.RunTask(&*loader);
        self.DispatchNetworkChannelEvents(&client, events, runtime);
        self.UpdateNetworkChannelActivity(&client);
    }

    /// EventTarget::DispatchEvent of each trusted event a networking task
    /// produced, while the client still dispatches it.
    fn DispatchNetworkChannelEvents(
        &self,
        client: &Rc<dyn NetworkChannelClient>,
        events: Vec<ChannelEvent>,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        let Some(target) = client.Target() else {
            return;
        };
        for event in events {
            let Some(clock) = self.Clock() else {
                return;
            };
            if self.IsContextDestroyed() || target.GetExecutionContext().is_none() {
                return;
            }
            if !client.ShouldDispatch(&event) {
                continue;
            }
            let native = match event {
                ChannelEvent::Simple(event_type) => {
                    EventRef::new(Event::CreateWithType(event_type, clock.as_ref()))
                }
                ChannelEvent::Message {
                    event_type,
                    data,
                    origin,
                    last_event_id,
                } => {
                    let data = match data {
                        ChannelMessageData::Text(text) => HostValue::String(text),
                        // MessageEvent::Create(blob, origin): a Blob of the
                        // message's bytes.
                        ChannelMessageData::Blob(bytes) => {
                            let blob = crate::blob::Blob::FromBytes(bytes.into(), String::new());
                            let id = self.EnsureObject(blob);
                            self.NativeValue(id)
                        }
                        // DOMArrayBuffer::Create: one ArrayBuffer, whose
                        // identity `data` keeps.
                        ChannelMessageData::ArrayBuffer(bytes) => {
                            let bytes = HostValue::Bytes(bytes.into());
                            let created = runtime.GetPropertyWithKey(
                                &HostValue::Array(vec![bytes.clone()]),
                                &HostValue::Number(0.0),
                            );
                            if created.thrown.is_none() && created.exception.is_none() {
                                created.value
                            } else {
                                bytes
                            }
                        }
                    };
                    let message = MessageEvent::WithInitializer(
                        event_type,
                        &NativeEventInit {
                            bubbles: false,
                            cancelable: false,
                            composed: false,
                        },
                        Some(value(data)),
                        origin,
                        last_event_id,
                        None,
                        Vec::new(),
                        None,
                        clock.as_ref(),
                    );
                    EventRef::FromShared(Rc::new(RefCell::new(message)))
                }
                ChannelEvent::Close {
                    was_clean,
                    code,
                    reason,
                } => EventRef::FromShared(Rc::new(RefCell::new(
                    interaction::events::CloseEvent::Create(was_clean, code, reason, clock.as_ref()),
                ))),
            };
            // EventTarget::DispatchEvent from the engine: trusted.
            native.borrow_mut().BaseEventMut().SetTrusted(true);
            self.WithEventInvocation(runtime, &mut |invocation| {
                let current: EventTargetRef = target.clone();
                target.DispatchEventInternalWithTarget(
                    &native,
                    current,
                    Some(invocation.Signal().EventListenerInvoker()),
                );
            });
        }
    }

    /// [ActiveScriptWrappable] DOMWebSocket / EventSource::
    /// HasPendingActivity: the wrapper of a live channel is a root.
    fn UpdateNetworkChannelActivity(&self, client: &Rc<dyn NetworkChannelClient>) {
        let Some(id) = self.WrapperId(client.ScriptIdentity()) else {
            return;
        };
        let pending = NetworkChannelClient::HasPendingActivity(client.as_ref())
            && !self.IsContextDestroyed();
        let changed = if pending {
            self.FetchState().network_channels_pending.borrow_mut().insert(id)
        } else {
            self.FetchState().network_channels_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.PublishChange(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            });
        }
    }

    /// ExecutionContext teardown of the Window's WebSockets and
    /// EventSources (ContextDestroyed: channels released, roots dropped).
    fn NetworkChannelsContextDestroyed(&self) {
        let Some(loader) = self.FetchState().xhr_loader.get().cloned() else {
            return;
        };
        let clients = loader.borrow().ChannelClients();
        for client in clients {
            client.ContextDestroyed(&*loader);
            self.UpdateNetworkChannelActivity(&client);
        }
    }

    /// [ActiveScriptWrappable] XMLHttpRequest::HasPendingActivity: the
    /// wrapper of a request in flight is a root.
    fn UpdateXMLHttpRequestActivity(&self, request: &Rc<XMLHttpRequest>) {
        let Some(id) = self.WrapperId(request.ScriptIdentity()) else {
            return;
        };
        let pending = request.HasPendingActivity() && !self.IsContextDestroyed();
        let changed = if pending {
            self.FetchState().xhr_pending.borrow_mut().insert(id)
        } else {
            self.FetchState().xhr_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.PublishChange(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            });
        }
    }

    /// ExecutionContext teardown (XMLHttpRequest::ContextDestroyed):
    /// requests in flight are disposed and their roots released.
    fn XMLHttpRequestContextDestroyed(&self) {
        // The Window's WebSockets and EventSources observe the same
        // ExecutionContext teardown.
        self.NetworkChannelsContextDestroyed();
        let Some(loader) = self.FetchState().xhr_loader.get().cloned() else {
            return;
        };
        let requests: Vec<Rc<XMLHttpRequest>> = self
            .FetchState()
            .xhr_pending
            .borrow()
            .iter()
            .filter_map(|&id| Native::<XMLHttpRequest>(self, id))
            .collect();
        for request in requests {
            request.ContextDestroyed(&*loader);
            self.UpdateXMLHttpRequestActivity(&request);
        }
    }

    // ---- MessageChannel, MessagePort, MessageEvent ----

    fn BindPostedMessageTaskRunner(&self, runner: PostedMessageTaskRunner) {
        let _ = self.FetchState().posted_message.set(runner);
    }

    /// The MessagePort bound to wrapper `id`.
    fn MessagePortOf(&self, id: u64) -> Option<Rc<MessagePort>> {
        Native::<MessagePort>(self, id)
    }

    /// One generated MessageChannel / MessagePort / MessageEvent member.
    fn DispatchMessagingGenerated(
        &self,
        interface: &str,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        // MessageEvent::source (message_event.h source()): the
        // EventTarget the event was created with. A Window's posted message
        // carries its source Window, which may be another realm's global or
        // a cross-origin WindowProxy (ToV8 of the source DOMWindow), not a
        // wrapper of this Window's store, so the value crosses as itself.
        let typed_source = (interface == "MessageEvent"
            && matches!(operation, IDLOperation::Get)
            && member == "source")
            .then(|| self.BoundEvent(receiver).and_then(|event| event.Typed::<MessageEvent>()))
            .flatten();
        if let Some(event) = typed_source {
            let source = event.borrow().source();
            return Some(HostResult {
                value: source.as_ref().map_or(HostValue::Null(JavaScriptNull), host),
                ..Default::default()
            });
        }
        let mut dispatched = None;
        self.WithScriptInvocation(runtime, &mut |invocation| {
            let mut binding = MessagingBinding {
                store: self,
                invocation,
                receiver,
                tasks: MessagingTasks::default(),
            };
            let result = DispatchMessaging(&mut binding, interface, operation, member, args);
            dispatched = Some((result, binding.tasks));
        });
        let (result, tasks) = dispatched.expect("the Window's script invocation runs");
        self.PostMessagingTasks(tasks);
        if let Some(port) = self.MessagePortOf(receiver) {
            self.UpdateMessagePortActivity(&port);
        }
        result
    }

    /// [ActiveScriptWrappable] MessagePort::HasPendingActivity
    /// (message_port.cc:256-267): a started, entangled port's wrapper is a
    /// root, so its listeners survive while messages can arrive.
    fn UpdateMessagePortActivity(&self, port: &Rc<MessagePort>) {
        let Some(id) = self.WrapperId(port.ScriptIdentity()) else {
            return;
        };
        let pending = port.HasPendingActivity() && !self.IsContextDestroyed();
        let changed = if pending {
            self.FetchState().message_ports_pending.borrow_mut().insert(id)
        } else {
            self.FetchState().message_ports_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.PublishChange(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            });
        }
    }

    /// MessagePort's `onmessage` setter: setting the handler implicitly
    /// starts the port (message_port.h setOnmessage -> start()).
    fn StartMessagePortForHandler(&self, receiver: u64) {
        let Some(port) = self.MessagePortOf(receiver) else {
            return;
        };
        let mut tasks = MessagingTasks::default();
        for _ in 0..port.Start() {
            tasks.accept.push(port.clone());
        }
        self.PostMessagingTasks(tasks);
        self.UpdateMessagePortActivity(&port);
    }

    /// The Window's task runner for its MessagePorts (MessagePort's
    /// `accept_message_task_runner_`, TaskType::kPostedMessage of the
    /// port's own ExecutionContext): a port entangled in this Window runs
    /// its accept and connection-error tasks here, whichever Window posted
    /// to its peer.
    fn MessagePortTaskRunner(&self) -> Option<PortTaskRunner> {
        // A queued accept task owns its port. The port must not keep that
        // same queue alive through its poster after the Window store dies.
        let post = Rc::downgrade(self.FetchState().posted_message.get()?);
        let owner = self.WeakSelf();
        Some(Rc::new(move |task: PortTask| {
            let Some(post) = post.upgrade() else {
                return;
            };
            let owner = owner.clone();
            post(Box::new(move |runtime| {
                let Some(owner) = owner.upgrade() else {
                    return;
                };
                match task {
                    PortTask::Accept(port) => owner.AcceptPortMessage(&port, runtime),
                    // MessagePort::OnConnectionError, after the pipe reports
                    // the closed peer.
                    PortTask::ConnectionError(peer) => {
                        peer.OnConnectionError();
                        owner.UpdateMessagePortActivity(&peer);
                    }
                }
            }));
        }))
    }

    /// One accept task of `port` (a port of this Window): MessagePort::
    /// Accept -> DispatchMessageEvent (message_port.cc:347-472), the
    /// transferred ports entangled with new ports of this Window.
    fn AcceptPortMessage(&self, port: &Rc<MessagePort>, runtime: &mut dyn JavaScriptHostRuntime)
    where
        Self: Sized,
    {
        if self.IsContextDestroyed() {
            return;
        }
        let Some(clock) = self.Clock() else {
            return;
        };
        let Some((event, ports)) = port.TakeMessageEvent(self, clock.as_ref()) else {
            return;
        };
        if let Some(runner) = self.MessagePortTaskRunner() {
            for entangled in &ports {
                entangled.BindTaskRunner(runner.clone());
            }
        }
        // EventTarget::DispatchEvent from the engine: trusted.
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        let target = port.Target().clone();
        if target.GetExecutionContext().is_none() {
            return;
        }
        self.WithEventInvocation(runtime, &mut |invocation| {
            let current: EventTargetRef = target.clone();
            target.DispatchEventInternalWithTarget(
                &event,
                current,
                Some(invocation.Signal().EventListenerInvoker()),
            );
        });
    }

    fn PostMessagingTasks(&self, tasks: MessagingTasks)
    where
        Self: Sized,
    {
        if let Some(runner) = self.MessagePortTaskRunner() {
            for port in &tasks.created {
                port.BindTaskRunner(runner.clone());
            }
        }
        // Each task runs on the receiving port's own Window.
        for port in tasks.accept {
            if let Some(runner) = port.TaskRunner() {
                runner(PortTask::Accept(port));
            }
        }
        for peer in tasks.disconnected {
            if let Some(runner) = peer.TaskRunner() {
                runner(PortTask::ConnectionError(peer));
            }
        }
        // A transferred port is neutered: its wrapper is no longer rooted
        // by pending activity.
        for port in &tasks.neutered {
            self.UpdateMessagePortActivity(port);
        }
    }

    // ---- FileReader (core/fileapi) ----

    /// One generated FileReader member on wrapper `receiver` (0 for the
    /// constructor): abort() fires its events synchronously in the Window's
    /// event invocation; a started read posts its loader tasks. `result`
    /// and `error` are host members over the reader's retained values.
    fn DispatchFileReaderGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        if operation == IDLOperation::Get && matches!(member, "result" | "error") {
            let reader = Native::<crate::file_reader::FileReader>(self, receiver)?;
            let value = if member == "result" {
                reader.Result()
            } else {
                reader.Error()
            };
            return Some(HostResult {
                value,
                ..Default::default()
            });
        }
        if self.Clock().is_none() {
            return Some(HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "native FileReader execution context is unavailable",
            ));
        }
        let mut dispatched = None;
        self.WithEventInvocation(runtime, &mut |invocation| {
            let exception = |name: &str, message: &str| self.Exception(name, message);
            let events = XMLHttpRequestEvents {
                store: self,
                invocation,
            };
            let mut binding = crate::file_reader::FileReaderBinding {
                store: self,
                events: &events,
                exception: &exception,
                receiver,
                started: Vec::new(),
            };
            let result = crate::idl::DispatchFileReader(&mut binding, operation, member, args);
            dispatched = Some((result, std::mem::take(&mut binding.started)));
        });
        let (result, started) = dispatched?;
        for (reader, generation) in started {
            self.ScheduleFileRead(reader, generation);
        }
        if let Some(reader) = Native::<crate::file_reader::FileReader>(self, receiver) {
            self.UpdateFileReaderActivity(&reader);
        }
        result
    }

    /// The loader tasks of a started read on the Window's task source
    /// (FileReaderLoader's client callbacks on TaskType::kFileReading):
    /// DidStartLoading, then DidFinishLoading or DidFail. A task whose
    /// loader was cancelled meanwhile does nothing.
    fn ScheduleFileRead(&self, reader: Rc<crate::file_reader::FileReader>, generation: u64) {
        let Some(post) = self.FetchState().posted_message.get().cloned() else {
            return;
        };
        let start_owner = self.WeakSelf();
        let start_reader = reader.clone();
        post(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let Some(owner) = start_owner.upgrade() else {
                return;
            };
            if owner.IsContextDestroyed() || owner.Clock().is_none() {
                return;
            }
            owner.WithEventInvocation(runtime, &mut |invocation| {
                let events = XMLHttpRequestEvents {
                    store: &*owner,
                    invocation,
                };
                start_reader.DidStartLoading(&events, generation);
            });
            owner.UpdateFileReaderActivity(&start_reader);
        }));
        let owner = self.WeakSelf();
        post(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.IsContextDestroyed() || owner.Clock().is_none() {
                return;
            }
            owner.FinishFileRead(&reader, generation, runtime);
            owner.UpdateFileReaderActivity(&reader);
        }));
    }

    /// The finishing loader task of `reader`'s read `generation`: the
    /// result (FileReaderData::AsDOMArrayBuffer / AsString, the
    /// ArrayBuffer created in the realm) and DidFinishLoading, or the
    /// failure's DOMException and DidFail.
    fn FinishFileRead(
        &self,
        reader: &Rc<crate::file_reader::FileReader>,
        generation: u64,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        use crate::file_reader::{
            FileErrorCode, FileErrorException, FileReadOutcome, FileReadType, ToBinaryString,
            ToDataURL, ToTextString,
        };
        let Some(outcome) = reader.TakeLoadOutcome(generation) else {
            return;
        };
        let result = match outcome {
            FileReadOutcome::Loaded {
                bytes,
                read_type,
                encoding,
                blob_type,
            } => match read_type {
                FileReadType::ArrayBuffer => {
                    let view = runtime.CreateTypedArray("Uint8Array", &bytes);
                    if view.thrown.is_some() || view.exception.is_some() {
                        Err(FileErrorCode::NotReadable)
                    } else {
                        let buffer = runtime.GetProperty(&view.value, "buffer");
                        if buffer.thrown.is_some() || buffer.exception.is_some() {
                            Err(FileErrorCode::NotReadable)
                        } else {
                            Ok(buffer.value)
                        }
                    }
                }
                FileReadType::BinaryString => {
                    Ok(HostValue::String16(ToBinaryString(&bytes).into()))
                }
                FileReadType::Text => Ok(HostValue::String(ToTextString(&bytes, &encoding))),
                FileReadType::DataURL => Ok(HostValue::String(ToDataURL(&bytes, &blob_type))),
            },
            FileReadOutcome::Failed(code) => Err(code),
        };
        let error = result.as_ref().err().map(|&code| {
            let (name, message) = FileErrorException(code);
            crate::script_value::value(self.Exception(name, message))
        });
        let result = result.ok().map(crate::script_value::value);
        self.WithEventInvocation(runtime, &mut |invocation| {
            let events = XMLHttpRequestEvents {
                store: self,
                invocation,
            };
            match (&result, &error) {
                (Some(result), _) => reader.DidFinishLoading(&events, result.clone()),
                (None, Some(error)) => reader.DidFail(&events, error.clone()),
                (None, None) => {}
            }
        });
        // FileReader::Trace reaches the retained result or error.
        self.Trace(reader.clone());
    }

    /// [ActiveScriptWrappable] FileReader::HasPendingActivity: a reader
    /// that is loading or firing its events roots its wrapper.
    fn UpdateFileReaderActivity(&self, reader: &Rc<crate::file_reader::FileReader>) {
        let Some(id) = self.WrapperId(reader.ScriptIdentity()) else {
            return;
        };
        let pending = reader.HasPendingActivity() && !self.IsContextDestroyed();
        let changed = if pending {
            self.FetchState().file_readers_pending.borrow_mut().insert(id)
        } else {
            self.FetchState().file_readers_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.PublishChange(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            });
        }
    }

    /// ExecutionContext teardown (FileReader::ContextDestroyed): the
    /// loading readers terminate and their roots are released.
    fn FileReaderContextDestroyed(&self) {
        let readers: Vec<Rc<crate::file_reader::FileReader>> = self
            .FetchState()
            .file_readers_pending
            .borrow()
            .iter()
            .filter_map(|&id| Native::<crate::file_reader::FileReader>(self, id))
            .collect();
        for reader in readers {
            reader.ContextDestroyed();
            self.UpdateFileReaderActivity(&reader);
        }
    }

    // ---- BroadcastChannel (modules/broadcastchannel) ----

    /// The document thread's wake other threads call after posting to
    /// this Window (the Page's `URLWakeCallback`).
    fn DocumentThreadWakeForPosts(&self) -> Option<crate::broadcast_channel::BroadcastWake> {
        let state = self.FetchState();
        state
            .xhr_loader
            .get()
            .and_then(|loader| loader.borrow().DocumentWake())
            .or_else(|| self.CrossThreadWake())
    }

    /// One generated BroadcastChannel member on wrapper `receiver` (0 for
    /// the constructor), in the Window's script invocation (postMessage
    /// serializes). A new channel's connection becomes a cross-thread task
    /// source of the Window's task runner; a closed one leaves it.
    fn DispatchBroadcastChannelGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> Option<HostResult> {
        use crate::broadcast_channel::{BroadcastChannel, BroadcastChannelBinding, BroadcastKey};
        // The channel's storage key: the Window's origin (an opaque origin
        // partitions per Window).
        let origin = crate::window_fetch::WindowOrigin(&self.DocumentURL(), &self.BaseURL());
        let key = BroadcastKey(&origin, self.FetchState() as *const WindowFetchState as usize);
        let origin = origin.ascii_serialization();
        let wake = self.DocumentThreadWakeForPosts();
        let mut dispatched = None;
        self.WithScriptInvocation(runtime, &mut |invocation| {
            let mut binding = BroadcastChannelBinding {
                store: self,
                invocation,
                receiver,
                origin: origin.clone(),
                key: key.clone(),
                wake: wake.clone(),
                created: None,
            };
            let result = crate::idl::DispatchBroadcastChannel(&mut binding, operation, member, args);
            dispatched = Some((result, binding.created.take()));
        });
        let (result, created) = dispatched?;
        if let Some(channel) = created {
            self.RegisterBroadcastSource(&channel);
            self.UpdateBroadcastChannelActivity(&channel);
        }
        if let Some(channel) = Native::<BroadcastChannel>(self, receiver) {
            self.UpdateBroadcastChannelActivity(&channel);
        }
        result
    }

    /// The channel's connection as a cross-thread task source of the
    /// Window's task runner: each message the provider delivered becomes
    /// one Window task (BroadcastChannel::OnMessage).
    fn RegisterBroadcastSource(&self, channel: &Rc<crate::broadcast_channel::BroadcastChannel>) {
        let Some(runner) = self.FetchState().TaskRunner() else {
            return;
        };
        let Some(inbox) = channel.Inbox() else {
            return;
        };
        let has_inbox = inbox.clone();
        let has_posted: Rc<dyn Fn() -> bool> = Rc::new(move || has_inbox.HasMessage());
        let owner = self.WeakSelf();
        let weak_channel = Rc::downgrade(channel);
        let take: Rc<dyn Fn()> = Rc::new(move || {
            let (Some(owner), Some(channel)) = (owner.upgrade(), weak_channel.upgrade()) else {
                return;
            };
            while let Some(message) = inbox.TakeMessage() {
                owner.PostBroadcastMessage(&channel, message);
            }
        });
        channel.source.set(Some((runner.register)(has_posted, take)));
    }

    /// BroadcastChannel::OnMessage (broadcast_channel.cc): a task that
    /// dispatches the trusted MessageEvent (the serialized data, this
    /// Window's origin) at the channel.
    fn PostBroadcastMessage(
        &self,
        channel: &Rc<crate::broadcast_channel::BroadcastChannel>,
        message: std::sync::Arc<[u8]>,
    ) {
        let Some(post) = self.FetchState().posted_message.get().cloned() else {
            return;
        };
        let owner = self.WeakSelf();
        let channel = channel.clone();
        post(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.IsContextDestroyed() {
                return;
            }
            let Some(clock) = owner.Clock() else {
                return;
            };
            let target = channel.Target().clone();
            if target.GetExecutionContext().is_none() {
                return;
            }
            let serialized: Rc<dyn SerializedScriptValue> =
                navigation_history::StoredSerializedScriptValue::new(message);
            let event = MessageEvent::CreatePosted(
                serialized,
                channel.Origin().to_owned(),
                None,
                Vec::new(),
                clock.as_ref(),
            );
            let event = EventRef::FromShared(Rc::new(RefCell::new(event)));
            // EventTarget::DispatchEvent from the engine: trusted.
            event.borrow_mut().BaseEventMut().SetTrusted(true);
            owner.WithEventInvocation(runtime, &mut |invocation| {
                let current: EventTargetRef = target.clone();
                target.DispatchEventInternalWithTarget(
                    &event,
                    current,
                    Some(invocation.Signal().EventListenerInvoker()),
                );
            });
        }));
    }

    /// [ActiveScriptWrappable] BroadcastChannel::HasPendingActivity: a
    /// connected channel's wrapper is a root. A disconnected channel also
    /// leaves the Window's task runner.
    fn UpdateBroadcastChannelActivity(&self, channel: &Rc<crate::broadcast_channel::BroadcastChannel>) {
        if !channel.IsConnected() {
            if let Some(source) = channel.source.take() {
                if let Some(runner) = self.FetchState().TaskRunner() {
                    (runner.unregister)(source);
                }
            }
        }
        let Some(id) = self.WrapperId(channel.ScriptIdentity()) else {
            return;
        };
        let pending = channel.HasPendingActivity() && !self.IsContextDestroyed();
        let changed = if pending {
            self.FetchState().broadcast_channels_pending.borrow_mut().insert(id)
        } else {
            self.FetchState().broadcast_channels_pending.borrow_mut().remove(&id)
        };
        if changed {
            self.PublishChange(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: pending,
            });
        }
    }

    /// ExecutionContext teardown (BroadcastChannel::ContextDestroyed):
    /// every connected channel disconnects.
    fn BroadcastChannelContextDestroyed(&self) {
        let channels: Vec<Rc<crate::broadcast_channel::BroadcastChannel>> = self
            .FetchState()
            .broadcast_channels_pending
            .borrow()
            .iter()
            .filter_map(|&id| Native::<crate::broadcast_channel::BroadcastChannel>(self, id))
            .collect();
        for channel in channels {
            channel.CloseInternal();
            self.UpdateBroadcastChannelActivity(&channel);
        }
    }

    // ---- Window.postMessage (core/frame) ----

    /// LocalDOMWindow::SchedulePostMessage (local_dom_window.cc:1292-1343)
    /// on this (the target) Window: the posted message becomes one task on
    /// the Window's TaskType::kPostedMessage queue, never a synchronous
    /// dispatch. The task is LocalDOMWindow::DispatchPostMessage
    /// (local_dom_window.cc:1345-1371): a Window no longer displayed in its
    /// frame drops it, then DispatchMessageEventWithOriginCheck
    /// (local_dom_window.cc:1373-1471) drops a message whose intended target
    /// origin is not the Window's current origin and dispatches the trusted
    /// MessageEvent (message_event.cc:140-162: `message`, the source's origin
    /// serialization, the source Window) at the Window.
    ///
    /// - `target`: the Window's EventTarget.
    /// - `source_origin`: posted_message->source_origin->ToString().
    /// - `intended_target_origin`: posted_message->target_origin (None for
    ///   "*").
    /// - `source`: the source Window as this Window's script sees it, read in
    ///   the dispatch task (None: this Window itself).
    /// - `ports`: the transferred ports' channels (posted_message->ports),
    ///   entangled with new ports of this Window when the event is
    ///   dispatched (MessagePort::EntanglePorts, MessageEvent::ports).
    ///
    /// Returns false when the Window has no posted-message task source.
    #[allow(clippy::too_many_arguments)]
    fn ScheduleWindowPostMessage(
        &self,
        target: Rc<EventTarget>,
        message: Rc<dyn SerializedScriptValue>,
        ports: Vec<MessagePortChannel>,
        source_origin: String,
        intended_target_origin: Option<Rc<dom::persistent_document::SecurityOrigin>>,
        source: Option<Rc<dyn Fn(&mut dyn JavaScriptHostRuntime) -> HostResult>>,
    ) -> bool {
        let Some(post) = self.FetchState().posted_message.get().cloned() else {
            return false;
        };
        let owner = self.WeakSelf();
        post(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            // DOMWindow::IsCurrentlyDisplayedInFrame (dom_window.cc:474).
            if owner.IsContextDestroyed() || target.GetExecutionContext().is_none() {
                return;
            }
            // DispatchMessageEventWithOriginCheck: the intended target origin
            // must be same origin with the recipient Window's (its current
            // Document's) SecurityOrigin. Blink adds a console warning
            // ("The target origin provided (...) does not match the
            // recipient window's origin (...)") and drops the message.
            if let Some(intended) = &intended_target_origin {
                let Some(document) = owner.Document() else {
                    return;
                };
                let same_origin = intended.IsSameOriginWith(
                    document.borrow().GetDocument().SecurityContext().Origin(),
                );
                if !same_origin {
                    return;
                }
            }
            let Some(clock) = owner.Clock() else {
                return;
            };
            // MessageEvent::source: the source DOMWindow's wrapper in this
            // Window's realm.
            let source = match &source {
                Some(read) => {
                    let result = read(&mut *runtime);
                    if result.Succeeded() && result.thrown.is_none() {
                        Some(result.value)
                    } else {
                        None
                    }
                }
                None => Some(runtime.GlobalObject()),
            }
            .filter(|source| !matches!(source, HostValue::Null(_) | HostValue::Undefined(_)))
            .map(crate::script_value::value);
            // MessagePort::EntanglePorts(*this, std::move(posted_message->ports)).
            let (entangled, ports) = MessagePort::EntanglePorts(&*owner, ports);
            if let Some(runner) = owner.MessagePortTaskRunner() {
                for port in &entangled {
                    port.BindTaskRunner(runner.clone());
                }
            }
            let event = MessageEvent::CreatePosted(message, source_origin, source, ports, clock.as_ref());
            let event = EventRef::FromShared(Rc::new(RefCell::new(event)));
            // EventTarget::DispatchEvent from the engine: trusted.
            event.borrow_mut().BaseEventMut().SetTrusted(true);
            owner.WithEventInvocation(runtime, &mut |invocation| {
                let current: EventTargetRef = target.clone();
                target.DispatchEventInternalWithTarget(
                    &event,
                    current,
                    Some(invocation.Signal().EventListenerInvoker()),
                );
            });
        }));
        true
    }
}

impl<S: WindowFetchStore> WindowFetch for S {}
