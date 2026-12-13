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

use std::rc::Weak;
use std::time::{Duration, Instant};
use loader::fetch::xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};

mod binding;
pub use binding::{
    XMLHttpRequest, XMLHttpRequestBinding, XMLHttpRequestUpload, XMLHttpResponseValue,
};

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
    /// The body size of a keepalive request (a beacon), counted against
    /// ResourceFetcher's keepalive inflight quota while it is in flight.
    keepalive_bytes: usize,
}

/// A native request's completion, taken by the Window's networking task
/// (`XMLHttpRequestLoader::TakeCompletedNative`) and handed to the client:
/// `XMLHttpRequest::DidFinishLoading`, `DidFail` or `DidTimeout`, or the
/// fetch() promise's settlement.
pub struct NativeCompletion {
    pub client: LoaderClient,
    pub id: u64,
    pub started: Instant,
    pub result: NativeResult,
}
pub enum NativeResult {
    Finished(XMLHttpResponseData),
    Failed(String),
    TimedOut,
}

/// The Window's request loader over the embedding's transport door.
pub struct XMLHttpRequestLoader {
    transport: Box<dyn XMLHttpRequestTransport>,
    next_request: u64,
    native_jobs: Vec<NativeJob>,
}
impl XMLHttpRequestLoader {
    pub fn new(transport: Box<dyn XMLHttpRequestTransport>) -> Self {
        Self {
            transport,
            next_request: 1,
            native_jobs: Vec::new(),
        }
    }
    /// The next request id.
    pub fn AllocateRequestId(&mut self) -> u64 {
        let id = self.next_request;
        self.next_request += 1;
        id
    }
    /// Execution context teardown.
    pub fn Clear(&mut self) {
        self.native_jobs.clear();
    }
    pub fn HasPending(&self) -> bool {
        !self.native_jobs.is_empty()
    }

    /// kRequestSynchronously for a native XMLHttpRequest: the response, or
    /// the transport's error (xml_http_request.cc:1097-1159). Blink selects
    /// kRequestSynchronously and returns from send() only after
    /// ThreadableLoader has completed; no Window task or XHR progress event
    /// is dispatched while this operation is pending.
    pub fn LoadSynchronously(
        &mut self,
        request: &XMLHttpRequestData,
    ) -> Result<XMLHttpResponseData, String> {
        let mut operation = self.transport.Start(request).map_err(|e| e.to_string())?;
        loop {
            match operation.Poll() {
                Ok(Some(response)) => return Ok(response),
                Ok(None) => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => return Err(e.to_string()),
            }
        }
    }
    /// Start the operation of `client`, poll it once and keep the job until
    /// the Window's networking task takes its completion.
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
            keepalive_bytes: 0,
        };
        match self.transport.Start(request) {
            Ok(mut operation) => {
                match operation.Poll() {
                    Ok(response) => job.response = response,
                    Err(e) => job.error = e.to_string(),
                };
                job.operation = Some(operation);
            }
            Err(e) => job.error = e.to_string(),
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
    /// FetchManager::Loader::Start for fetch(): the request id its
    /// completion carries.
    pub fn StartFetch(&mut self, request: &XMLHttpRequestData) -> u64 {
        self.Start(LoaderClient::Fetch, request, 0)
    }
    /// PingLoader::SendBeacon's keepalive load (`beacon`): the request id
    /// its completion carries.
    pub fn StartBeacon(&mut self, request: &XMLHttpRequestData) -> u64 {
        let id = self.Start(LoaderClient::Beacon, request, 0);
        if let Some(job) = self.native_jobs.iter_mut().find(|job| job.id == id) {
            job.keepalive_bytes = request.body.len();
        }
        id
    }
    /// The body bytes of the keepalive requests still in flight
    /// (ResourceFetcher's inflight keepalive bytes).
    pub fn KeepaliveInflightBytes(&self) -> usize {
        self.native_jobs
            .iter()
            .filter(|job| job.response.is_none() && job.error.is_empty())
            .map(|job| job.keepalive_bytes)
            .sum()
    }
    /// ThreadableLoader::SetTimeout of native loader `id`.
    pub fn SetNativeTimeout(&mut self, id: u64, timeout_ms: u32) {
        if let Some(job) = self.native_jobs.iter_mut().find(|job| job.id == id) {
            job.timeout = (timeout_ms != 0).then(|| Duration::from_millis(timeout_ms.into()));
        }
    }
    /// ThreadableLoader::Cancel / FetchManager::Loader::Abort of native
    /// loader `id`.
    pub fn CancelNative(&mut self, id: u64) {
        self.native_jobs.retain(|job| job.id != id);
    }
    /// The earliest timeout of an in-flight native request, for the Window's
    /// wake-up (the ThreadableLoader timeout timer).
    pub fn NextNativeDeadline(&self) -> Option<Instant> {
        self.native_jobs
            .iter()
            .filter(|job| job.response.is_none() && job.error.is_empty())
            .filter_map(|job| job.timeout.map(|timeout| job.started + timeout))
            .min()
    }
    /// Poll in-flight native operations in start order and take the first
    /// completion: a response, a transport error, or an expired timeout
    /// (ThreadableLoader's timeout timer, DidFail with IsTimeout()).
    pub fn TakeCompletedNative(&mut self) -> Option<NativeCompletion> {
        let now = Instant::now();
        for index in 0..self.native_jobs.len() {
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
            } else if job.timeout.is_some_and(|timeout| now >= job.started + timeout) {
                NativeResult::TimedOut
            } else {
                continue;
            };
            let job = self.native_jobs.remove(index);
            return Some(NativeCompletion {
                client: job.client,
                id: job.id,
                started: job.started,
                result,
            });
        }
        None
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
