//! Native request loading behind XMLHttpRequest and fetch() (the bootstrap
//! `__request` / `__requestSync` / `__cancelRequest` host calls).
//! Source: core/xmlhttprequest/xml_http_request.cc send() and
//! CreateRequest(); core/loader/threadable_loader.cc. The Window keeps the
//! task source that runs a completed request's callbacks; this loader owns
//! the transport, the request ids and the in-flight operations.

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptFunction};
use std::time::Duration;
use webapi_bindings::host_result::{type_error as error, value};
use xhr_transport::{
    XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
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

/// The Window's request loader over the embedding's transport door.
pub struct XMLHttpRequestLoader {
    transport: Box<dyn XMLHttpRequestTransport>,
    next_request: u64,
    jobs: Vec<NetworkJob>,
}
impl XMLHttpRequestLoader {
    pub fn new(transport: Box<dyn XMLHttpRequestTransport>) -> Self {
        Self {
            transport,
            next_request: 1,
            jobs: Vec::new(),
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
    }
    pub fn HasPending(&self) -> bool {
        !self.jobs.is_empty()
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
