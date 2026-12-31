//! Drive HTTP loads on the network executor. A lane owns an independent
//! transport pool, never a socket, TLS configuration or protocol client.
#![allow(non_snake_case)]
use crate::http_transport::{
    request_trace::RequestTrace, HTTPPoolProvider, HTTPTransfer, HTTPTransport,
    HTTPTransportOptions, HTTPWakeCallback,
};
use crate::NetworkFetchOptions;
use bytes::Bytes;
use http::Request;
use std::sync::OnceLock;
use std::{
    future::{poll_fn, Future},
    io::{self, Read},
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::Notify;
use url::Url;
// A shared executor drives connections as well as requests. A runtime per
// request would prevent idle connections from surviving for pool reuse.
pub(crate) fn runtime() -> io::Result<&'static Runtime> {
    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    match RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("layoutng-http")
            .enable_all()
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(runtime) => Ok(runtime),
        Err(error) => Err(io::Error::other(error.clone())),
    }
}

pub use super::transport::{
    HTTPRequestData, HTTPRequestOperation, HTTPRequestPriority, HTTPRequestTransport,
    HTTPResponseData, RedirectInfo, StartHTTPRequest,
};

pub(crate) struct Scheduler {
    pub(crate) options: HTTPTransportOptions,
    admission: Admission,
    client: Arc<dyn HTTPTransport>,
    /// Keep
    /// visible/deferred and parser/render-blocking traffic on distinct
    /// connection pools so a large ordinary script/image multiplex cannot
    /// consume all body bandwidth after a higher-priority stream's response
    /// headers arrive.
    priority_clients: Vec<Arc<dyn HTTPTransport>>,
    critical_clients: Vec<Arc<dyn HTTPTransport>>,
}

pub(super) use super::admission::{Admission, ScheduledClient, ScheduledSlot};

impl Scheduler {
    fn new(options: HTTPTransportOptions, provider: &dyn HTTPPoolProvider) -> io::Result<Self> {
        if options.max_parallel_requests == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "HTTP parallel request limit must be positive",
            ));
        }
        let milliseconds = u64::try_from(options.connect_timeout_ms).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "negative HTTP connect timeout")
        })?;
        let timeout = (milliseconds > 0).then(|| Duration::from_millis(milliseconds));
        // Source: third_party/blink/renderer/platform/loader/fetch/
        // resource_load_scheduler.cc; services/network/public/cpp/
        // resource_request.cc.  Parser/render-blocking CSS is VeryHigh while
        // module scripts remain High.  Keep a distinct admission class for
        // each so a large module graph cannot occupy every slot required to
        // reach first paint.  The partitions still sum to the embedder's
        // configured maximum; this does not manufacture extra concurrency.
        let admission = Admission::new(options.max_parallel_requests);
        let reserved = Admission::reserved(options.max_parallel_requests);
        let _enter = runtime()?.enter();
        let mut pools = provider.pools(timeout, 1 + 2 * reserved)?;
        if pools.len() != 1 + 2 * reserved {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected connection pool count",
            ));
        }
        let critical_clients = pools.split_off(1 + reserved);
        let priority_clients = pools.split_off(1);
        let client = pools.pop().unwrap();
        Ok(Self {
            admission,
            options,
            client,
            priority_clients,
            critical_clients,
        })
    }

    pub(super) async fn acquire_slot(
        &self,
        priority: HTTPRequestPriority,
    ) -> Result<ScheduledSlot, tokio::sync::AcquireError> {
        self.admission.acquire_slot(priority).await
    }

    fn client_for_slot(&self, slot: &ScheduledSlot) -> &Arc<dyn HTTPTransport> {
        match &slot.client {
            ScheduledClient::Ordinary => &self.client,
            ScheduledClient::Priority(lane) => &self.priority_clients[lane.index],
            ScheduledClient::Critical(lane) => &self.critical_clients[lane.index],
        }
    }
}

pub(super) use super::policy::ResponseStart;
pub(crate) use super::policy::{protocol_error, TransferError};
fn network_error(error: io::Error) -> TransferError {
    TransferError::new(error.to_string(), network_transport::is_transient(&error))
}
pub(super) async fn read_body(
    incoming: &mut dyn HTTPTransfer,
    max: usize,
    options: &HTTPTransportOptions,
) -> Result<Option<Bytes>, TransferError> {
    with_stall_timeout(
        async {
            let data = poll_fn(|cx| incoming.poll_read(cx, max))
                .await
                .map_err(network_error)?;
            if data
                .as_ref()
                .is_some_and(|chunk| chunk.is_empty() || chunk.len() > max)
            {
                return Err(protocol_error("invalid HTTP body chunk"));
            }
            Ok(data)
        },
        options,
    )
    .await
}
pub(crate) async fn with_stall_timeout<F, T>(
    future: F,
    options: &HTTPTransportOptions,
) -> Result<T, TransferError>
where
    F: Future<Output = Result<T, TransferError>>,
{
    if options.stall_timeout_ms > 0 {
        tokio::time::timeout(
            Duration::from_millis(options.stall_timeout_ms as u64),
            future,
        )
        .await
        .map_err(|_| TransferError::new("transfer made no byte progress", true))?
    } else {
        future.await
    }
}

fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>, TransferError> {
    let mut body = Vec::new();
    reader
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut body)
        .map_err(protocol_error)?;
    if body.len() > limit {
        return Err(protocol_error("resource exceeds configured size limit"));
    }
    Ok(body)
}

fn decode_body(mut body: Vec<u8>, encodings: &str, limit: usize) -> Result<Vec<u8>, TransferError> {
    for encoding in encodings
        .split(',')
        .rev()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        body = match encoding.to_ascii_lowercase().as_str() {
            "identity" => body,
            "gzip" | "x-gzip" => {
                read_limited(flate2::read::MultiGzDecoder::new(body.as_slice()), limit)?
            }
            "deflate" => {
                // Some HTTP servers send raw DEFLATE despite the zlib framing
                // required for Content-Encoding: deflate.
                let zlib = body.len() >= 2
                    && body[0] & 15 == 8
                    && u16::from_be_bytes([body[0], body[1]]) % 31 == 0;
                if zlib {
                    read_limited(flate2::read::ZlibDecoder::new(body.as_slice()), limit)?
                } else {
                    read_limited(flate2::read::DeflateDecoder::new(body.as_slice()), limit)?
                }
            }
            "br" => read_limited(brotli::Decompressor::new(body.as_slice(), 4096), limit)?,
            other => {
                return Err(protocol_error(format!(
                    "unsupported HTTP content encoding: {other}"
                )));
            }
        };
    }
    Ok(body)
}

struct PooledExchange<'a> {
    client: &'a dyn HTTPTransport,
    options: &'a HTTPTransportOptions,
    fetch: Option<&'a NetworkFetchOptions>,
    trace: RequestTrace,
    checker: Arc<Mutex<crate::fetch_policy::RawLocalNetworkAccessChecker>>,
    pending: Arc<super::local_network_access::LocalNetworkPermissionPending>,
}
impl super::policy::Exchange for PooledExchange<'_> {
    fn prepare(&self, request: &mut Request<Bytes>, url: &Url, redirect: bool) {
        if let Some(fetch) = self.fetch {
            if redirect || fetch.IsScriptRequest() {
                self.checker
                    .lock()
                    .expect("LNA checker poisoned")
                    .ResetForRedirect();
            }
            request
                .extensions_mut()
                .insert(network_transport::CheckPeer(Arc::new(
                    super::local_network_access::LocalNetworkAccessGate {
                        fetch: fetch.clone(),
                        url: url.to_string(),
                        checker: self.checker.clone(),
                        pending: self.pending.clone(),
                        trace: self.trace,
                    },
                )));
        }
    }

    async fn send(
        &self,
        request: Request<Bytes>,
    ) -> Result<super::policy::WireStart, TransferError> {
        self.pending
            .WithStallTimeout(
                async {
                    super::policy::send_wire(self.client, request)
                        .await
                        .map_err(network_error)
                },
                self.options,
            )
            .await
    }
}

pub(super) async fn fetch_response(
    request: &HTTPRequestData,
    scheduler: &Scheduler,
    slot: &ScheduledSlot,
    trace: RequestTrace,
    attempt: usize,
) -> Result<ResponseStart, TransferError> {
    let exchange = PooledExchange {
        client: scheduler.client_for_slot(slot).as_ref(),
        options: &scheduler.options,
        fetch: request.fetch.as_ref(),
        trace,
        checker: Arc::new(Mutex::new(
            crate::fetch_policy::RawLocalNetworkAccessChecker::new(),
        )),
        pending: Arc::default(),
    };
    super::policy::fetch_response(request, &scheduler.options, &exchange, trace, attempt).await
}

async fn transfer_traced(
    request: &HTTPRequestData,
    scheduler: &Scheduler,
    slot: &ScheduledSlot,
    trace: RequestTrace,
    attempt: usize,
    response_state: Option<&State>,
) -> Result<HTTPResponseData, TransferError> {
    let ResponseStart {
        response,
        mut incoming,
        encodings,
        head_only,
    } = fetch_response(request, scheduler, slot, trace, attempt).await?;
    if let Some(state) = response_state {
        state.response_started.store(true, Ordering::Release);
        let wake = state
            .wake
            .lock()
            .expect("HTTP header wake poisoned")
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }
    let options = &scheduler.options;
    let mut received = Vec::new();
    while let Some(chunk) = read_body(incoming.as_mut(), 64 * 1024, options).await? {
        if chunk.len() > options.max_response_bytes.saturating_sub(received.len()) {
            return Err(protocol_error("resource exceeds configured size limit"));
        }
        received.extend_from_slice(&chunk);
    }
    // ResourceLoadTiming::ResponseEnd records network EOF, before content
    // decoding or document-thread polling (image_resource.cc:177-183).
    let response_end = Some(Instant::now());
    let encoded_bytes = received.len();
    trace.event(
        "HTTPNetworkBodyComplete",
        &[
            ("attempt", attempt as f64),
            ("encoded_bytes", encoded_bytes as f64),
        ],
    );
    let body = if head_only || received.is_empty() {
        received
    } else {
        decode_body(received, &encodings, options.max_response_bytes)?
    };
    trace.event(
        "HTTPBodyComplete",
        &[
            ("attempt", attempt as f64),
            ("encoded_bytes", encoded_bytes as f64),
            ("decoded_bytes", body.len() as f64),
            ("network_eof", 1.0),
        ],
    );
    Ok(HTTPResponseData {
        encoded_body_length: Some(encoded_bytes as u64),
        response_end,
        body,
        ..response
    })
}

#[cfg(test)]
async fn transfer(
    request: &HTTPRequestData,
    scheduler: &Scheduler,
) -> Result<HTTPResponseData, TransferError> {
    let slot = scheduler
        .acquire_slot(request.priority)
        .await
        .map_err(|_| protocol_error("HTTP admission closed"))?;
    transfer_traced(request, scheduler, &slot, RequestTrace::default(), 0, None).await
}

async fn execute(mut request: HTTPRequestData, state: Arc<State>) {
    'schedule: loop {
        // The admission window this request waits on (the scheduler's
        // ordinary class, which Normal-priority XHR and fetch() share).
        state.trace.event(
            "HTTPRequestAwaitingSlot",
            &[(
                "ordinary_available",
                state.scheduler.admission.slots.available_permits() as f64,
            )],
        );
        let slot = loop {
            let priority = match state.priority.load(Ordering::Acquire) {
                2 => HTTPRequestPriority::VeryHigh,
                1 => HTTPRequestPriority::High,
                _ => HTTPRequestPriority::Normal,
            };
            let admission = state.scheduler.acquire_slot(priority);
            tokio::select! {
                biased;
                _ = state.priority_changed.notified() => continue,
                permit = admission => break permit,
            }
        };
        let Ok(slot) = slot else {
            state
                .trace
                .failed(0, &protocol_error("HTTP admission closed"), false);
            return;
        };
        state.trace.admitted();
        let options = &state.scheduler.options;
        for attempt in 0.. {
            request.priority = match state.priority.load(Ordering::Acquire) {
                2 => HTTPRequestPriority::VeryHigh,
                1 => HTTPRequestPriority::High,
                _ => HTTPRequestPriority::Normal,
            };
            let priority_changed = state.priority_changed.notified();
            let future = transfer_traced(
                &request,
                &state.scheduler,
                &slot,
                state.trace,
                attempt,
                Some(state.as_ref()),
            );
            let transfer = async {
                if options.timeout_ms > 0 {
                    tokio::time::timeout(Duration::from_millis(options.timeout_ms as u64), future)
                        .await
                        .unwrap_or_else(|_| Err(TransferError::new("HTTP request timeout", true)))
                } else {
                    future.await
                }
            };
            tokio::pin!(priority_changed);
            tokio::pin!(transfer);
            let result = tokio::select! {
                biased;
                _ = &mut priority_changed => {
                    let raised = match state.priority.load(Ordering::Acquire) {
                        2 => HTTPRequestPriority::VeryHigh,
                        1 => HTTPRequestPriority::High,
                        _ => HTTPRequestPriority::Normal,
                    };
                    if raised != request.priority {
                        // The transport contract cannot reprioritize an open stream.
                        // Restart an idempotent transfer through the newly chosen
                        // admission class/client. Raising prevents a now-visible
                        // resource from remaining starved on a saturated
                        // connection; lowering releases reserved capacity once
                        // its consumer leaves the viewport.
                        // Dropping the request future cancels the old stream; the
                        // outer loop releases its old-class permit before it
                        // acquires the raised-class one.
                        if request.method == "GET" || request.method == "HEAD" {
                            state.trace.event(
                                "HTTPRequestRestartedForPriority",
                                &[("priority", raised as u8 as f64)],
                            );
                            continue 'schedule;
                        }
                    }
                    // Priority is monotonic and notifications are emitted only
                    // for a successful raise, so this branch is reachable solely
                    // for a coalesced notification consumed after the request had
                    // already observed that value. Continue the same transfer.
                    transfer.await
                }
                result = &mut transfer => result,
            };
            match result {
                Ok(response) => {
                    let mut result = state.result.lock().expect("HTTP state poisoned");
                    result.response = Some(response);
                    state
                        .trace
                        .event("HTTPResponseReady", &[("attempt", attempt as f64)]);
                    return;
                }
                Err(error) => {
                    if state.cancelled.load(Ordering::Relaxed) {
                        state.trace.event("HTTPRequestCancelled", &[]);
                        return;
                    }
                    let idempotent = request.method == "GET" || request.method == "HEAD";
                    let retry = idempotent && error.retryable && attempt < options.max_retries;
                    state.trace.failed(attempt, &error, retry);
                    if retry {
                        if options.trace_requests {
                            eprintln!("HTTP retry {}", request.url);
                        }
                        continue;
                    }
                    state.result.lock().expect("HTTP state poisoned").error =
                        Some(format!("{}: {}", request.url, error.message));
                    return;
                }
            }
        }
    }
}

struct State {
    priority: AtomicU8,
    priority_changed: Notify,
    cancelled: AtomicBool,
    response_started: AtomicBool,
    keepalive: bool,
    detached: Arc<AtomicBool>,
    detached_notify: Notify,
    disconnected_at: Mutex<Option<Instant>>,
    cancel: Notify,
    result: Mutex<WorkerResult>,
    wake: Mutex<Option<HTTPWakeCallback>>,
    scheduler: Arc<Scheduler>,
    trace: RequestTrace,
}

#[derive(Default)]
struct WorkerResult {
    response: Option<HTTPResponseData>,
    error: Option<String>,
}

struct HTTPRequest {
    state: Arc<State>,
    delivered_response_started: bool,
}

impl HTTPRequest {
    fn new(mut request: HTTPRequestData, scheduler: Arc<Scheduler>) -> io::Result<Self> {
        let executor = runtime()?;
        let trace = RequestTrace::queued(&request, false);
        // The URLLoader receiver can disconnect while its Document fetch
        // context is still alive. Keep this connection flag separate from
        // NetworkFetchOptions::context_detached (the shared context property).
        let receiver_detached = Arc::new(AtomicBool::new(false));
        if let Some(fetch) = request.fetch.as_mut() {
            if let Some(wake) = fetch.policy_effect_wake.take() {
                let detached = receiver_detached.clone();
                fetch.policy_effect_wake = Some(Arc::new(move || {
                    if !detached.load(Ordering::Acquire) {
                        wake();
                    }
                }));
            }
        }
        let state = Arc::new(State {
            priority: AtomicU8::new(request.priority as u8),
            priority_changed: Notify::new(),
            cancelled: AtomicBool::new(false),
            response_started: AtomicBool::new(false),
            keepalive: request.fetch.as_ref().is_some_and(|fetch| fetch.keepalive),
            detached: receiver_detached,
            detached_notify: Notify::new(),
            disconnected_at: Mutex::new(None),
            cancel: Notify::new(),
            result: Mutex::new(WorkerResult::default()),
            wake: Mutex::new(None),
            scheduler,
            trace,
        });
        let worker_state = state.clone();
        let fetch = request.fetch.clone();
        executor.spawn(async move {
            let mut trace_guard = trace.guard();
            tokio::select! {
                biased;
                _ = worker_state.cancel.notified() => {},
                _ = async {
                    worker_state.detached_notify.notified().await;
                    let disconnected=*worker_state.disconnected_at.lock().expect("HTTP detach state poisoned");
                    let deadline=disconnected.expect("keepalive detach timestamp")+Duration::from_secs(30);
                    tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                }, if worker_state.keepalive => {
                    worker_state.cancelled.store(true,Ordering::Relaxed);
                    worker_state.trace.event("KeepAliveDisconnectedTimeout",&[]);
                    worker_state.result.lock().expect("HTTP state poisoned").error=Some("keepalive disconnected loader timeout".into());
                    if let Some(fetch)=&fetch {if fetch.keepalive && !fetch.failed.swap(true,Ordering::AcqRel){fetch.metrics.Record(fetch.context,crate::http_transport::FetchKeepaliveRequestState::Failed,true);}}
                },
                _ = execute(request, worker_state.clone()) => {
                    trace_guard.finish();
                    if worker_state.result.lock().expect("HTTP state poisoned").error.is_some() {
                        if let Some(fetch)=&fetch {if fetch.keepalive && !fetch.failed.swap(true,Ordering::AcqRel) {fetch.metrics.Record(fetch.context,crate::http_transport::FetchKeepaliveRequestState::Failed,worker_state.detached.load(Ordering::Acquire));}}
                    }
                    let callback = worker_state
                        .wake
                        .lock()
                        .expect("HTTP wake poisoned")
                        .clone();
                    if let Some(callback) = callback {
                        callback();
                    }
                },
            }
        });
        Ok(Self {
            state,
            delivered_response_started: false,
        })
    }
}

impl Drop for HTTPRequest {
    fn drop(&mut self) {
        if self.state.keepalive {
            let _ = self.DetachForKeepalive();
        } else {
            self.state.cancelled.store(true, Ordering::Relaxed);
            self.state.cancel.notify_one();
        }
    }
}

impl HTTPRequestOperation for HTTPRequest {
    fn HasResponseStarted(&self) -> Option<bool> {
        Some(self.delivered_response_started)
    }
    fn CancelKeepalive(&mut self) -> io::Result<()> {
        self.state.cancelled.store(true, Ordering::Release);
        self.state.cancel.notify_one();
        Ok(())
    }

    fn DetachForKeepalive(&mut self) -> io::Result<()> {
        if !self.state.keepalive {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ordinary HTTP request cannot detach as keepalive",
            ));
        }
        self.state.detached.store(true, Ordering::Release);
        self.state
            .disconnected_at
            .lock()
            .expect("HTTP detach state poisoned")
            .get_or_insert(Instant::now());
        *self.state.wake.lock().expect("HTTP wake poisoned") = None;
        self.state.detached_notify.notify_one();
        Ok(())
    }

    fn SetPriority(&mut self, priority: HTTPRequestPriority) {
        let requested = priority as u8;
        let previous = self.state.priority.swap(requested, Ordering::AcqRel);
        if requested != previous {
            self.state.trace.event(
                if requested > previous {
                    "HTTPRequestPriorityRaised"
                } else {
                    "HTTPRequestPriorityLowered"
                },
                &[("priority", requested as f64)],
            );
            self.state.priority_changed.notify_one();
        }
    }
    fn Poll(&mut self) -> io::Result<Option<HTTPResponseData>> {
        self.delivered_response_started |= self.state.response_started.load(Ordering::Acquire);
        let mut result = self.state.result.lock().expect("HTTP state poisoned");
        if let Some(error) = &result.error {
            return Err(io::Error::other(error.clone()));
        }
        let response = result.response.take();
        if response.is_some() {
            self.state.trace.event("HTTPResponseDelivered", &[]);
        }
        Ok(response)
    }

    fn SetWakeCallback(&mut self, callback: HTTPWakeCallback) {
        *self.state.wake.lock().expect("HTTP wake poisoned") = Some(callback.clone());
        let ready = {
            let result = self.state.result.lock().expect("HTTP state poisoned");
            (!self.delivered_response_started
                && self.state.response_started.load(Ordering::Acquire))
                || result.response.is_some()
                || result.error.is_some()
        };
        if ready {
            callback();
        }
    }
}

#[derive(Debug)]
struct Pooled(Arc<dyn HTTPPoolProvider>);
impl super::NetworkTransport {
    pub fn pooled(provider: Arc<dyn HTTPPoolProvider>) -> Self {
        Self::new(Arc::new(Pooled(provider)))
    }
}
impl super::transport::Factory for Pooled {
    fn credentials(&self) -> bool {
        true
    }
    fn client(
        &self,
        options: HTTPTransportOptions,
    ) -> io::Result<Arc<dyn super::transport::Client>> {
        Ok(Arc::new(PooledClient::new(options, self.0.as_ref())?))
    }
    fn websocket(
        &self,
        r: crate::websocket::WebSocketRequest,
        options: &HTTPTransportOptions,
    ) -> io::Result<crate::websocket::WebSocketChannel> {
        crate::websocket::native::StartWebSocket(r, options, self.0.clone())
    }
}

// cpp: http_transport/http_request.h:36-48
#[derive(Clone)]
pub(super) struct PooledClient {
    pub(crate) scheduler: Arc<Scheduler>,
}

impl PooledClient {
    pub fn new(options: HTTPTransportOptions, provider: &dyn HTTPPoolProvider) -> io::Result<Self> {
        Ok(Self {
            scheduler: Arc::new(Scheduler::new(options, provider)?),
        })
    }
}
impl super::transport::Client for PooledClient {
    fn stream(&self, request: &HTTPRequestData) -> io::Result<Box<dyn super::HTTPStreamOperation>> {
        self.StartStream(request)
    }
    fn start(&self, request: &HTTPRequestData) -> io::Result<Box<dyn HTTPRequestOperation>> {
        Ok(Box::new(HTTPRequest::new(
            request.clone(),
            self.scheduler.clone(),
        )?))
    }
}

#[cfg(test)]
mod tls_tests;
