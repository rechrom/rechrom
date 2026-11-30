//! Native request loading behind XMLHttpRequest and fetch() (the bootstrap
//! `__request` / `__requestSync` / `__cancelRequest` host calls).
//! Source: core/xmlhttprequest/xml_http_request.cc send() and
//! CreateRequest(); core/loader/threadable_loader.cc. The Window keeps the
//! task source that runs a completed request's callbacks; this loader owns
//! the transport, the request ids and the in-flight operations.
//!
//! Wave B (routed): the native XMLHttpRequest itself (`binding`: the
//! generated `XMLHttpRequestImpl` over xml_http_request.cc's state machine)
//! starts its requests here as native jobs (`StartNative`; the Window's
//! networking task takes them with `TakeCompletedNative`), next to the
//! bootstrap's script-callback jobs, which fetch() keeps using.

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptFunction};
use std::rc::Weak;
use std::time::{Duration, Instant};
use webapi_bindings::host_result::{type_error as error, value};
use xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
};

mod binding;
pub use binding::{
    XMLHttpRequest, XMLHttpRequestBinding, XMLHttpRequestUpload, XMLHttpResponseValue,
};

/// One asynchronous request and its script callbacks. Once `response` is
/// set or `error` is non-empty it is ready for the Window's networking task.
pub struct NetworkJob {
    pub success: JavaScriptFunction,
    pub failure: JavaScriptFunction,
    pub id: u64,
    operation: Option<Box<dyn XMLHttpRequestOperation>>,
    pub response: Option<XMLHttpResponseData>,
    pub error: String,
}

/// One asynchronous request of a native [`XMLHttpRequest`] (its
/// ThreadableLoader): the client is told from the Window's networking task.
struct NativeJob {
    client: Weak<XMLHttpRequest>,
    id: u64,
    operation: Option<Box<dyn XMLHttpRequestOperation>>,
    started: Instant,
    /// ThreadableLoader::SetTimeout, measured from `started`.
    timeout: Option<Duration>,
    response: Option<XMLHttpResponseData>,
    error: String,
}

/// A native request's completion, taken by the Window's networking task
/// (`XMLHttpRequestLoader::TakeCompletedNative`) and handed to the client:
/// `XMLHttpRequest::DidFinishLoading`, `DidFail` or `DidTimeout`.
pub struct NativeCompletion {
    pub client: Weak<XMLHttpRequest>,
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
    jobs: Vec<NetworkJob>,
    native_jobs: Vec<NativeJob>,
}
impl XMLHttpRequestLoader {
    pub fn new(transport: Box<dyn XMLHttpRequestTransport>) -> Self {
        Self {
            transport,
            next_request: 1,
            jobs: Vec::new(),
            native_jobs: Vec::new(),
        }
    }
    /// The next request id; every `__request` / `__requestSync` call takes
    /// one before its arguments are checked.
    pub fn AllocateRequestId(&mut self) -> u64 {
        let id = self.next_request;
        self.next_request += 1;
        id
    }
    /// The request XMLHttpRequest::CreateRequest builds from the bootstrap's
    /// already-normalised method, resolved URL, body and header lines.
    pub fn Request(
        method: &str,
        url: String,
        referrer: String,
        body: &str,
        headers: &str,
    ) -> XMLHttpRequestData {
        XMLHttpRequestData {
            method: method.into(),
            url,
            referrer,
            body: body.as_bytes().to_vec(),
            headers: headers
                .split_terminator('\n')
                .filter_map(|line| line.split_once(':').map(|(k, v)| (k.into(), v.into())))
                .collect(),
        }
    }
    /// Synchronous send(): the response record, or a TypeError.
    pub fn SendSynchronous(&mut self, request: &XMLHttpRequestData) -> HostResult {
        // Source: core/xmlhttprequest/xml_http_request.cc:1097-1159.
        // Blink selects kRequestSynchronously and returns from
        // send() only after ThreadableLoader has completed.  Keep
        // that blocking behavior at the existing typed transport
        // boundary; no Window task or XHR progress event is
        // dispatched while this operation is pending.
        let mut operation = match self.transport.Start(request) {
            Ok(operation) => operation,
            Err(e) => return error(&e.to_string()),
        };
        loop {
            match operation.Poll() {
                Ok(Some(response)) => {
                    return value(HostValue::Record(vec![
                        ("status".into(), HostValue::Number(response.status as f64)),
                        ("bytes".into(), HostValue::Bytes(response.body.into())),
                        ("url".into(), HostValue::String(response.final_url)),
                        ("mime".into(), HostValue::String(response.mime_type)),
                    ]));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => return error(&e.to_string()),
            }
        }
    }
    /// Asynchronous send(): start the operation, poll it once, and keep the
    /// job until the Window's networking task takes it.
    pub fn Send(
        &mut self,
        id: u64,
        request: &XMLHttpRequestData,
        success: JavaScriptFunction,
        failure: JavaScriptFunction,
    ) {
        let mut job = NetworkJob {
            success,
            failure,
            id,
            operation: None,
            response: None,
            error: String::new(),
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
        self.jobs.push(job);
    }
    /// XMLHttpRequest::abort(): drop the job without running a callback.
    pub fn Cancel(&mut self, id: f64) {
        self.jobs.retain(|job| job.id as f64 != id);
    }
    /// Execution context teardown.
    pub fn Clear(&mut self) {
        self.jobs.clear();
        self.native_jobs.clear();
    }
    pub fn HasPending(&self) -> bool {
        !self.jobs.is_empty() || !self.native_jobs.is_empty()
    }

    /// kRequestSynchronously for a native XMLHttpRequest: the response, or
    /// the transport's error (xml_http_request.cc:1097-1159; see
    /// `SendSynchronous`).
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
    /// ThreadableLoader::Start for a native XMLHttpRequest (the
    /// `doors::XMLHttpRequestLoaderHost::Start` the facade implements):
    /// start the operation, poll it once and keep the job until the
    /// Window's networking task takes its completion.
    pub fn StartNative(
        &mut self,
        client: Weak<XMLHttpRequest>,
        request: &XMLHttpRequestData,
        timeout_ms: u32,
    ) -> u64 {
        let id = self.AllocateRequestId();
        let mut job = NativeJob {
            client,
            id,
            operation: None,
            started: Instant::now(),
            timeout: (timeout_ms != 0).then(|| Duration::from_millis(timeout_ms.into())),
            response: None,
            error: String::new(),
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
    /// ThreadableLoader::SetTimeout of native loader `id`.
    pub fn SetNativeTimeout(&mut self, id: u64, timeout_ms: u32) {
        if let Some(job) = self.native_jobs.iter_mut().find(|job| job.id == id) {
            job.timeout = (timeout_ms != 0).then(|| Duration::from_millis(timeout_ms.into()));
        }
    }
    /// ThreadableLoader::Cancel of native loader `id`.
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
    /// Poll in-flight operations in start order and take the first job
    /// that completed or failed.
    pub fn TakeCompleted(&mut self) -> Option<NetworkJob> {
        for index in 0..self.jobs.len() {
            let job = &mut self.jobs[index];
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
            if job.response.is_some() || !job.error.is_empty() {
                return Some(self.jobs.remove(index));
            }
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
