//! Native request loading behind XMLHttpRequest and fetch().
//! Source: core/xmlhttprequest/xml_http_request.cc send() and
//! CreateRequest(); core/loader/threadable_loader.cc; core/fetch/
//! fetch_manager.cc (FetchManager::Loader). The Window keeps the task source
//! that delivers a completed request to its client; this loader owns the
//! transport, the request ids and the in-flight operations.
//!
//! The native XMLHttpRequest (`binding`: the generated `XMLHttpRequestImpl`
//! over xml_http_request.cc's state machine) starts its requests here
//! (`StartNative`) and fetch() starts its own (`StartFetch`, the facade's
//! FetchManager loader keyed by the request id); the Window's networking
//! task takes their completions with `TakeCompletedNative`.
//!
//! Nothing here polls. Each operation's transport wake posts the request id
//! onto the Window's networking incoming queue (`PostedNetworkTasks`) from
//! the network thread and wakes the document thread, as MojoURLLoaderClient
//! posts each URLLoaderClient message to the frame's kNetworking task runner
//! (resource_request_sender.cc:294-307, ThreadableLoader::GetTaskRunner,
//! threadable_loader.cc:438). The Window's turn then runs one networking task
//! per posted completion; only ThreadableLoader's timeout timer
//! (threadable_loader.cc:147, 185-189) is a deadline.

use loader::network::URLWakeCallback;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};

/// The document thread's wake, shared by every Window of the Page (the
/// embedding's `URLWakeCallback`, which runs a Page task turn). The Page
/// binds it once the host supplies it; a Window created earlier reads it at
/// each request start. `None`: a host that drives task turns itself.
pub type DocumentThreadWake = Rc<RefCell<Option<URLWakeCallback>>>;

/// The incoming queue of a Window's networking task source: the request ids
/// whose transports posted a URLLoaderClient message (PostCrossThreadTask
/// onto the kNetworking task runner; the base SequencedTaskRunner's incoming
/// queue). Written on the network thread, read on the document thread.
#[derive(Default)]
pub struct PostedNetworkTasks {
    ids: Mutex<VecDeque<u64>>,
    posted: Condvar,
}

impl PostedNetworkTasks {
    fn Post(&self, id: u64) {
        self.ids.lock().expect("posted network tasks").push_back(id);
        self.posted.notify_all();
    }
    fn Pop(&self) -> Option<u64> {
        self.ids.lock().expect("posted network tasks").pop_front()
    }
    /// Whether a transport posted a networking task not yet taken.
    pub fn HasPosted(&self) -> bool {
        !self.ids.lock().expect("posted network tasks").is_empty()
    }
    /// The number of posted networking tasks not yet taken (trace only).
    fn Depth(&self) -> usize {
        self.ids.lock().expect("posted network tasks").len()
    }
    /// Block the calling thread until a task is posted or `deadline`
    /// passes (the bounded `RunFor` helper's idle wait; the sequence
    /// manager's ThreadController waits on its work-available event).
    pub fn WaitUntil(&self, deadline: Instant) {
        let mut ids = self.ids.lock().expect("posted network tasks");
        while ids.is_empty() {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            ids = self
                .posted
                .wait_timeout(ids, deadline - now)
                .expect("posted network tasks")
                .0;
        }
    }
    /// Block until a task is posted, then take every posted id
    /// (SyncLoadContext's redirect_or_response_event, sync_load_context.cc:
    /// 42-60, signalled by the loader's client).
    fn WaitAndDrain(&self) {
        let mut ids = self.ids.lock().expect("posted network tasks");
        while ids.is_empty() {
            ids = self.posted.wait(ids).expect("posted network tasks");
        }
        ids.clear();
    }
}

mod binding;
pub use binding::{
    XMLHttpRequest, XMLHttpRequestBinding, XMLHttpRequestUpload, XMLHttpResponseValue,
};

/// The next Window loader's trace identity (`XMLHttpRequestLoader::TraceId`).
static NEXT_LOADER_TRACE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The client a loader completion is delivered to.
#[derive(Clone)]
pub enum LoaderClient {
    /// A native XMLHttpRequest (its ThreadableLoaderClient).
    XMLHttpRequest(Weak<XMLHttpRequest>),
    /// A fetch() in flight (FetchManager::Loader), which the facade keeps
    /// by the request id.
    Fetch,
    /// A Navigator.sendBeacon keepalive POST (`beacon`, PingLoader::
    /// SendBeacon): nobody waits for its completion.
    Beacon,
    /// A long-lived network client (WebSocket, EventSource) whose network
    /// messages and timer run as networking tasks
    /// (`network_channels::NetworkChannelClient::RunTask`).
    Channel(Weak<dyn crate::network_channels::NetworkChannelClient>),
}

impl LoaderClient {
    /// The client kind as a trace field: 0 XMLHttpRequest, 1 fetch(), 2
    /// beacon, 3 a network channel.
    pub fn TraceKind(&self) -> f64 {
        match self {
            Self::XMLHttpRequest(_) => 0.0,
            Self::Fetch => 1.0,
            Self::Beacon => 2.0,
            Self::Channel(_) => 3.0,
        }
    }
}

/// One network channel of the Window (`LoaderClient::Channel`): its client
/// and its one-shot timer.
struct NetworkChannel {
    id: u64,
    client: Weak<dyn crate::network_channels::NetworkChannelClient>,
    deadline: Option<Instant>,
}

/// One asynchronous request of a native client: XMLHttpRequest's
/// ThreadableLoader or fetch()'s FetchManager loader.
struct NativeJob {
    client: LoaderClient,
    id: u64,
    operation: Option<Box<dyn XMLHttpRequestOperation>>,
    started: Instant,
    /// ThreadableLoader::SetTimeout, measured from `started`.
    timeout: Option<Duration>,
    response: Option<XMLHttpResponseData>,
    error: String,
    /// The body size of a keepalive request, counted against
    /// ResourceFetcher's keepalive inflight quota while it is in flight.
    keepalive_bytes: usize,
}

/// A native request's completion, taken by the Window's networking task
/// (`XMLHttpRequestLoader::TakeCompletedNative`) and handed to the client:
/// `XMLHttpRequest::DidFinishLoading`, `DidFail` or `DidTimeout`, or the
/// fetch() promise's settlement.
pub struct NativeCompletion {
    /// The trace identity of the Window loader that delivered it
    /// (`XMLHttpRequestLoader::TraceId`).
    pub window: u64,
    pub client: LoaderClient,
    pub id: u64,
    pub started: Instant,
    pub result: NativeResult,
}
pub enum NativeResult {
    Finished(XMLHttpResponseData),
    Failed(String),
    TimedOut,
    /// A networking task of a `LoaderClient::Channel` (a posted network
    /// message or its timer).
    ChannelTask,
}

/// The Window's request loader over the embedding's transport door.
pub struct XMLHttpRequestLoader {
    transport: Box<dyn XMLHttpRequestTransport>,
    context: loader::fetch::FetchContext,
    policy: Option<weborigin::referrer_policy::ReferrerPolicyReadHandle>,
    next_request: u64,
    native_jobs: Vec<NativeJob>,
    /// The Window's network channels (WebSocket, EventSource).
    channels: Vec<NetworkChannel>,
    /// The networking task source's incoming queue.
    posted: Arc<PostedNetworkTasks>,
    /// The document thread's wake each transport wake also calls.
    document_wake: DocumentThreadWake,
    /// This Window loader's identity in the "fetch" trace instants.
    trace_id: u64,
}
impl XMLHttpRequestLoader {
    pub fn new(transport: Box<dyn XMLHttpRequestTransport>) -> Self {
        Self {
            transport,
            context: Default::default(),
            policy: None,
            next_request: 1,
            native_jobs: Vec::new(),
            channels: Vec::new(),
            posted: Arc::default(),
            document_wake: Rc::default(),
            trace_id: NEXT_LOADER_TRACE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }
    pub fn BindFetchContext(
        &mut self,
        context: loader::fetch::FetchContext,
        policy: weborigin::referrer_policy::ReferrerPolicyReadHandle,
    ) {
        self.context = context;
        self.policy = Some(policy);
    }

    pub(crate) fn Settings(&self, document: &dom::Document) -> loader::fetch::FetchClientSettings {
        loader::fetch::FetchClientSettings::FromDocument(
            document,
            self.context.clone(),
            self.policy.as_ref().map(|p| p.Get()).unwrap_or_default(),
        )
    }

    /// This Window loader's identity in the "fetch" trace instants (the
    /// `window` field; one loader per Window).
    pub fn TraceId(&self) -> u64 {
        self.trace_id
    }
    /// The Page's document thread wake (shared by its Windows).
    pub fn BindDocumentThreadWake(&mut self, wake: DocumentThreadWake) {
        self.document_wake = wake;
    }
    /// The Page's document thread wake, once the host bound it (the wake
    /// other threads call after posting to this Window, as the broadcast
    /// channel provider does).
    pub fn DocumentWake(&self) -> Option<URLWakeCallback> {
        self.document_wake.borrow().clone()
    }
    /// The networking task source's incoming queue, held by the Window's
    /// task turn so it can wait on it without borrowing this loader.
    pub fn PostedTasks(&self) -> Arc<PostedNetworkTasks> {
        self.posted.clone()
    }
    /// Whether a networking task (a posted completion) is waiting.
    pub fn HasPostedTask(&self) -> bool {
        self.posted.HasPosted()
    }
    /// The transport wake of request `id`: post its networking task and
    /// wake the document thread (called on the network thread).
    fn PostTaskCallback(&self, id: u64) -> URLWakeCallback {
        let posted = self.posted.clone();
        let wake = self.document_wake.borrow().clone();
        let window = self.trace_id;
        Arc::new(move || {
            posted.Post(id);
            // The transport's URLLoaderClient message reached the Window's
            // kNetworking queue (network thread).
            if browser_tracing::enabled() {
                browser_tracing::instant(
                    "fetch",
                    "NativeRequestPosted",
                    &[
                        ("window", window as f64),
                        ("request", id as f64),
                        ("posted_depth", posted.Depth() as f64),
                        ("document_wake", wake.is_some() as u8 as f64),
                    ],
                );
            }
            if let Some(wake) = &wake {
                wake();
            }
        })
    }
    /// The next request id.
    pub fn AllocateRequestId(&mut self) -> u64 {
        let id = self.next_request;
        self.next_request += 1;
        id
    }
    /// Execution context teardown.
    pub fn Clear(&mut self) {
        browser_tracing::instant(
            "fetch",
            "NativeLoaderCleared",
            &[
                ("window", self.trace_id as f64),
                ("in_flight", self.native_jobs.len() as f64),
                ("posted_depth", self.posted.Depth() as f64),
            ],
        );
        self.native_jobs.clear();
        self.channels.clear();
        // The stopped requests' posted tasks are dropped with them.
        while self.posted.Pop().is_some() {}
    }
    pub fn HasPending(&self) -> bool {
        !self.native_jobs.is_empty()
    }
    /// The frame's URLLoaderFactory bundle for `request`: a data: URL goes
    /// to the bundle's data: URL loader (DataURLLoaderFactory, content/
    /// browser/data_url_loader_factory.cc:55-112, which completes the load
    /// from net::DataURL::BuildResponse), every other URL to the network
    /// transport.
    fn StartTransport(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn XMLHttpRequestOperation>> {
        if loader::fetch::xhr_transport::IsDataURL(&request.url) {
            return loader::fetch::xhr_transport::StartDataURLXMLHttpRequest(request);
        }
        self.transport.Start(request)
    }

    /// kRequestSynchronously for a native XMLHttpRequest: the response, or
    /// the transport's error (xml_http_request.cc:1097-1159). Blink selects
    /// kRequestSynchronously and returns from send() only after
    /// ThreadableLoader has completed; no Window task or XHR progress event
    /// is dispatched while this operation is pending.
    ///
    /// The document thread blocks on the operation's own wake, as
    /// SyncLoadContext::StartAsyncWithWaitableEvent (sync_load_context.cc:
    /// 102-121) blocks the renderer thread on a WaitableEvent the loader's
    /// client signals; the Window's networking queue is not involved.
    pub fn LoadSynchronously(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> Result<XMLHttpResponseData, String> {
        let mut operation = self.StartTransport(request).map_err(|e| e.to_string())?;
        let event = Arc::new(PostedNetworkTasks::default());
        let signal = event.clone();
        operation.SetWakeCallback(Arc::new(move || signal.Post(0)));
        loop {
            match operation.Poll() {
                Ok(Some(response)) => return Ok(response),
                // Headers alone (or a wake before Poll saw the result):
                // wait for the transport's next signal.
                Ok(None) => event.WaitAndDrain(),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    /// A whole-response load through this Window's transport whose
    /// operation the caller polls itself (the media element's
    /// ResourceMultiBufferDataProvider for a scheme without streamed
    /// loads).
    pub fn StartOperation(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        self.StartTransport(request)
    }
    /// Start the operation of `client`, poll it once and keep the job until
    /// the Window's networking task takes its completion. The operation's
    /// wake posts that task; a result already there at start is posted now.
    fn Start(&mut self, client: LoaderClient, request: &XMLHttpRequestData, timeout_ms: u32) -> u64 {
        let id = self.AllocateRequestId();
        let mut job = NativeJob {
            client,
            id,
            operation: None,
            started: Instant::now(),
            timeout: (timeout_ms != 0).then(|| Duration::from_millis(timeout_ms.into())),
            response: None,
            error: String::new(),
            keepalive_bytes: if request.fetch.as_ref().is_some_and(|fetch| fetch.keepalive) {
                request.body.len()
            } else {
                0
            },
        };
        match self.StartTransport(request) {
            Ok(mut operation) => {
                match operation.Poll() {
                    Ok(response) => job.response = response,
                    Err(e) => job.error = e.to_string(),
                };
                if job.response.is_none() && job.error.is_empty() {
                    operation.SetWakeCallback(self.PostTaskCallback(id));
                }
                job.operation = Some(operation);
            }
            Err(e) => job.error = e.to_string(),
        }
        // A result the start already has (or a failed start) is delivered
        // by a networking task too, never synchronously from send().
        let ready_at_start = job.response.is_some() || !job.error.is_empty();
        if ready_at_start {
            self.posted.Post(id);
        }
        if browser_tracing::enabled() {
            // The request was handed to the transport (its HTTP admission and
            // transfer are the "network" category's HTTPRequest* events).
            browser_tracing::instant_with_text(
                "fetch",
                "NativeRequestSentToTransport",
                &request.url,
                &[
                    ("window", self.trace_id as f64),
                    ("request", id as f64),
                    ("client", job.client.TraceKind()),
                    ("start_failed", (job.operation.is_none()) as u8 as f64),
                    ("ready_at_start", ready_at_start as u8 as f64),
                    ("in_flight", (self.native_jobs.len() + 1) as f64),
                    ("posted_depth", self.posted.Depth() as f64),
                ],
            );
        }
        self.native_jobs.push(job);
        id
    }
    /// ThreadableLoader::Start for a native XMLHttpRequest (the
    /// `doors::XMLHttpRequestLoaderHost::Start` the facade implements).
    pub fn StartNative(
        &mut self,
        client: Weak<XMLHttpRequest>,
        request: &XMLHttpRequestData,
        timeout_ms: u32,
    ) -> u64 {
        self.Start(LoaderClient::XMLHttpRequest(client), request, timeout_ms)
    }
    /// ResourceFetcher::kKeepaliveInflightBytesQuota. Window fetch() and
    /// sendBeacon share one budget, released when a job finishes or aborts.
    fn StartScriptLoad(&mut self, client: LoaderClient, request: &XMLHttpRequestData) -> Option<u64> {
        if request.fetch.as_ref().is_some_and(|fetch| fetch.keepalive) {
            let inflight: usize = self.native_jobs.iter()
                .filter(|job| job.response.is_none() && job.error.is_empty())
                .map(|job| job.keepalive_bytes)
                .sum();
            if inflight + request.body.len() > 64 * 1024 {
                return None;
            }
        }
        Some(self.Start(client, request, 0))
    }
    pub fn StartFetch(&mut self, request: &XMLHttpRequestData) -> Option<u64> {
        self.StartScriptLoad(LoaderClient::Fetch, request)
    }
    pub fn StartBeacon(&mut self, request: &XMLHttpRequestData) -> bool {
        self.StartScriptLoad(LoaderClient::Beacon, request).is_some()
    }
    /// ThreadableLoader::SetTimeout of native loader `id`.
    pub fn SetNativeTimeout(&mut self, id: u64, timeout_ms: u32) {
        if let Some(job) = self.native_jobs.iter_mut().find(|job| job.id == id) {
            job.timeout = (timeout_ms != 0).then(|| Duration::from_millis(timeout_ms.into()));
        }
    }
    /// Disconnect the receiver at teardown. The HTTP job owns the lifetime
    /// of a keepalive transfer, including after the Window goes away.
    pub(crate) fn DetachNative(&mut self, id: u64) {
        self.native_jobs.retain(|job| job.id != id);
    }

    /// ThreadableLoader::Cancel / FetchManager::Loader::Abort of native
    /// loader `id`.
    pub fn CancelNative(&mut self, id: u64) {
        let before = self.native_jobs.len();
        if let Some(index) = self.native_jobs.iter().position(|job| job.id == id) {
            let mut job = self.native_jobs.remove(index);
            if let Some(operation) = &mut job.operation {
                operation.Cancel();
            }
        }
        browser_tracing::instant(
            "fetch",
            "NativeRequestCancelled",
            &[
                ("window", self.trace_id as f64),
                ("request", id as f64),
                ("released", (before != self.native_jobs.len()) as u8 as f64),
                ("in_flight", self.native_jobs.len() as f64),
            ],
        );
    }
    /// The earliest timeout of an in-flight native request, for the Window's
    /// wake-up (the ThreadableLoader timeout timer).
    pub fn NextNativeDeadline(&self) -> Option<Instant> {
        self.native_jobs
            .iter()
            .filter(|job| job.response.is_none() && job.error.is_empty())
            .filter_map(|job| job.timeout.map(|timeout| job.started + timeout))
            .chain(self.channels.iter().filter_map(|channel| channel.deadline))
            .min()
    }

    // ---- network channels (WebSocket, EventSource) ----

    /// A new network channel of `client`: its id and the wake that posts
    /// its networking task (called on the network thread).
    pub fn RegisterChannel(
        &mut self,
        client: Weak<dyn crate::network_channels::NetworkChannelClient>,
    ) -> (u64, URLWakeCallback) {
        let id = self.AllocateRequestId();
        self.channels.push(NetworkChannel {
            id,
            client,
            deadline: None,
        });
        (id, self.PostTaskCallback(id))
    }
    /// The channel ends; its later posts are ignored.
    pub fn UnregisterChannel(&mut self, id: u64) {
        self.channels.retain(|channel| channel.id != id);
    }
    /// Post one networking task of channel `id` (from the document thread).
    pub fn PostChannelTask(&self, id: u64) {
        if self.channels.iter().any(|channel| channel.id == id) {
            self.posted.Post(id);
        }
    }
    /// The channel's one-shot timer (EventSource's connect timer).
    pub fn SetChannelDeadline(&mut self, id: u64, deadline: Option<Instant>) {
        if let Some(channel) = self.channels.iter_mut().find(|channel| channel.id == id) {
            channel.deadline = deadline;
        }
    }
    /// NetworkContext::CreateWebSocket through this Window's transport.
    pub fn StartWebSocket(
        &mut self,
        request: loader::network::websocket::WebSocketRequest,
    ) -> std::io::Result<loader::network::websocket::WebSocketChannel> {
        self.transport.StartWebSocket(request)
    }
    /// A streamed load through this Window's transport.
    pub fn StartStream(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpStreamOperation>> {
        self.transport.StartStream(request)
    }
    /// The live clients of the Window's channels (context teardown).
    pub fn ChannelClients(&self) -> Vec<Rc<dyn crate::network_channels::NetworkChannelClient>> {
        self.channels
            .iter()
            .filter_map(|channel| channel.client.upgrade())
            .collect()
    }
    fn ChannelCompletion(&self, index: usize) -> NativeCompletion {
        NativeCompletion {
            window: self.trace_id,
            client: LoaderClient::Channel(self.channels[index].client.clone()),
            id: self.channels[index].id,
            started: Instant::now(),
            result: NativeResult::ChannelTask,
        }
    }
    /// The Window's networking task: take the next completion its transports
    /// posted, in posting order (ResourceLoader::DidFinishLoading / DidFail
    /// reaching ThreadableLoader, threadable_loader.cc:391-400), or else a
    /// request whose ThreadableLoader timeout timer fired (DidTimeout,
    /// threadable_loader.cc:403-416). Only a posted request's operation is
    /// read; a post that carried only response headers leaves the request
    /// in flight until its transport posts again.
    pub fn TakeCompletedNative(&mut self) -> Option<NativeCompletion> {
        while let Some(id) = self.posted.Pop() {
            // A network channel's task (its network message or a posted
            // step).
            if let Some(index) = self.channels.iter().position(|channel| channel.id == id) {
                return Some(self.ChannelCompletion(index));
            }
            // A cancelled or already delivered request ignores its post.
            let Some(index) = self.native_jobs.iter().position(|job| job.id == id) else {
                browser_tracing::instant(
                    "fetch",
                    "NativeRequestPostIgnored",
                    &[("window", self.trace_id as f64), ("request", id as f64)],
                );
                continue;
            };
            let job = &mut self.native_jobs[index];
            if job.response.is_none() && job.error.is_empty() {
                match job
                    .operation
                    .as_mut()
                    .expect("pending request has operation")
                    .Poll()
                {
                    Ok(response) => job.response = response,
                    Err(e) => job.error = e.to_string(),
                }
            }
            let result = if let Some(response) = job.response.take() {
                NativeResult::Finished(response)
            } else if !job.error.is_empty() {
                NativeResult::Failed(std::mem::take(&mut job.error))
            } else {
                // Response headers alone: the request stays in flight.
                browser_tracing::instant(
                    "fetch",
                    "NativeResponseHeadersReceived",
                    &[("window", self.trace_id as f64), ("request", id as f64)],
                );
                continue;
            };
            return Some(self.TakeJob(index, result));
        }
        let now = Instant::now();
        // A network channel's timer fired.
        if let Some(index) = self
            .channels
            .iter()
            .position(|channel| channel.deadline.is_some_and(|deadline| now >= deadline))
        {
            self.channels[index].deadline = None;
            return Some(self.ChannelCompletion(index));
        }
        let index = self.native_jobs.iter().position(|job| {
            job.response.is_none()
                && job.error.is_empty()
                && job.timeout.is_some_and(|timeout| now >= job.started + timeout)
        })?;
        Some(self.TakeJob(index, NativeResult::TimedOut))
    }
    fn TakeJob(&mut self, index: usize, result: NativeResult) -> NativeCompletion {
        let job = self.native_jobs.remove(index);
        if browser_tracing::enabled() {
            // The networking task took the completion; the request's slot in
            // this loader (and its transport operation) is released here.
            let (outcome, status) = match &result {
                NativeResult::Finished(response) => (0.0, response.status as f64),
                NativeResult::Failed(_) => (1.0, 0.0),
                NativeResult::TimedOut => (2.0, 0.0),
                NativeResult::ChannelTask => (3.0, 0.0),
            };
            browser_tracing::instant(
                "fetch",
                "NativeRequestDelivered",
                &[
                    ("window", self.trace_id as f64),
                    ("request", job.id as f64),
                    ("client", job.client.TraceKind()),
                    ("outcome", outcome),
                    ("status", status),
                    ("age_ms", job.started.elapsed().as_secs_f64() * 1000.0),
                    ("in_flight", self.native_jobs.len() as f64),
                    ("posted_depth", self.posted.Depth() as f64),
                ],
            );
        }
        NativeCompletion {
            window: self.trace_id,
            client: job.client,
            id: job.id,
            started: job.started,
            result,
        }
    }
}

/// The Window's loader as a native XMLHttpRequest's ThreadableLoader door:
/// the facade lends the Window's `RefCell` (WindowJavaScriptBindings' `xhr`,
/// shared with the Window's wrapper store); each call borrows it only for
/// the loader operation, which never runs script.
impl crate::doors::XMLHttpRequestLoaderHost for std::cell::RefCell<XMLHttpRequestLoader> {
    fn Start(
        &self,
        client: Weak<XMLHttpRequest>,
        request: XMLHttpRequestData,
        timeout_ms: u32,
    ) -> u64 {
        self.borrow_mut().StartNative(client, &request, timeout_ms)
    }
    fn SetTimeout(&self, id: u64, timeout_ms: u32) {
        self.borrow_mut().SetNativeTimeout(id, timeout_ms);
    }
    fn Cancel(&self, id: u64) {
        self.borrow_mut().CancelNative(id);
    }
    fn LoadSynchronously(&self, request: XMLHttpRequestData) -> Result<XMLHttpResponseData, String> {
        self.borrow_mut().LoadSynchronously(&request)
    }
}

/// The Window's loader as its network channels' networking task source and
/// network context; each call borrows it only for the loader operation.
impl crate::network_channels::NetworkChannelHost for std::cell::RefCell<XMLHttpRequestLoader> {
    fn RegisterChannel(
        &self,
        client: Weak<dyn crate::network_channels::NetworkChannelClient>,
    ) -> (u64, URLWakeCallback) {
        self.borrow_mut().RegisterChannel(client)
    }
    fn UnregisterChannel(&self, id: u64) {
        self.borrow_mut().UnregisterChannel(id);
    }
    fn PostChannelTask(&self, id: u64) {
        self.borrow().PostChannelTask(id);
    }
    fn SetChannelDeadline(&self, id: u64, deadline: Option<Instant>) {
        self.borrow_mut().SetChannelDeadline(id, deadline);
    }
    fn StartWebSocket(
        &self,
        request: loader::network::websocket::WebSocketRequest,
    ) -> std::io::Result<loader::network::websocket::WebSocketChannel> {
        self.borrow_mut().StartWebSocket(request)
    }
    fn StartStream(
        &self,
        request: &XMLHttpRequestData,
    ) -> std::io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpStreamOperation>> {
        self.borrow_mut().StartStream(request)
    }
}
