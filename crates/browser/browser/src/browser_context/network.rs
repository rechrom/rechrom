//! Observe one transfer per URLLoader operation. Native timeline probes are
//! independent of the optional inspector. Borrow body chunks only for active observers.
use browser_tracing::timeline as tl;
use loader::network::*;
use serde_json::{json, Value};
use std::{
    io,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

pub struct ResourceRequest<'a> {
    pub url: &'a str,
    pub method: &'a str,
    pub referrer: &'a str,
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
    pub encoded: bool,
}
pub struct ResourceHead<'a> {
    pub url: &'a str,
    pub status: i64,
    pub mime: &'a str,
    pub headers: &'a [(String, String)],
    pub redirects: &'a [RedirectInfo],
    pub send_start: Option<Instant>,
    pub headers_end: Option<Instant>,
    pub protocol: &'static str,
}

// Kept: embedder resource observer, impl in browser_app.
pub trait ResourceObserver {
    fn enabled(&self) -> bool;
    fn sent(&self, id: &str, kind: &str, frame: u64, request: ResourceRequest<'_>);
    fn response(&self, id: &str, kind: &str, head: &ResourceHead<'_>);
    fn received(&self, id: &str, kind: &str, chunk: &[u8], at: Option<Instant>);
    fn finished(&self, id: &str, kind: &str, encoded: Option<u64>, at: Option<Instant>);
    fn failed(&self, id: &str, kind: &str, error: &str, cancelled: bool);
}

pub(super) struct InstrumentedLoader {
    pub inner: DefaultURLLoader,
    pub observer: Option<Rc<dyn ResourceObserver>>,
}
struct Request {
    observer: Option<Rc<dyn ResourceObserver>>,
    id: String,
    frame: u64,
    recording: u64,
    started: Option<Instant>,
    kind: &'static str,
    bytes: usize,
    done: bool,
}
struct Observed<T> {
    operation: T,
    request: Request,
}

impl InstrumentedLoader {
    fn begin(&self, request: &URLRequest) -> Option<Request> {
        use RequestDestination::*;
        let kind = match request.destination {
            kDocument => "Document",
            kScript => "Script",
            kStyleSheet => "Stylesheet",
            kImage => "Image",
            kVideo => "Media",
            kFont => "Font",
            kFetch => "Fetch",
            kTrack => "TextTrack",
            kReport => "Other",
        };
        Request::begin(
            self.observer.as_ref(),
            kind,
            ResourceRequest {
                url: &request.url,
                method: &request.method,
                referrer: &request.referrer,
                headers: &request.headers,
                body: &request.body,
                encoded: request.encoded_body.is_some(),
            },
        )
    }
}

impl Request {
    fn begin(
        observer: Option<&Rc<dyn ResourceObserver>>,
        kind: &'static str,
        request: ResourceRequest<'_>,
    ) -> Option<Self> {
        let recording = browser_tracing::active_recording_id();
        let observer = observer.filter(|o| o.enabled());
        if observer.is_none() && recording == 0 {
            return None;
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let frame = tl::frame().id;
        let navigation = (kind == "Document").then(tl::navigation_start).flatten();
        let probe = Request {
            observer: observer.cloned(),
            id: navigation
                .map(|at| tl::navigation_id(frame, at))
                .unwrap_or_else(|| NEXT.fetch_add(1, Ordering::Relaxed).to_string()),
            frame,
            recording,
            started: (recording != 0).then(Instant::now),
            kind,
            bytes: 0,
            done: false,
        };
        probe.trace_send(probe.started, request.url, request.method);

        if let Some(observer) = observer {
            observer.sent(&probe.id, kind, frame, request);
        }
        Some(probe)
    }
}

impl Request {
    fn trace(&self, name: &'static str, at: Option<Instant>, data: &dyn Fn() -> Value) {
        if self.recording != 0 && self.recording == browser_tracing::active_recording_id() {
            tl::instant_at(tl::TIMELINE, name, at, &|| {
                let mut args = json!({});
                args["data"] = data();
                args
            });
        }
    }
    fn observer(&self) -> Option<&dyn ResourceObserver> {
        self.observer.as_deref().filter(|o| o.enabled())
    }
    fn trace_send(&self, at: Option<Instant>, url: &str, method: &str) {
        self.trace("ResourceSendRequest", at, &|| json!({
            "requestId":self.id, "frame":self.frame.to_string(), "url":url,
            "requestMethod":method, "resourceType":self.kind
        }));
    }
    fn response(&self, head: ResourceHead<'_>) {
        let (status, mime) = (head.status, head.mime);
        if let Some(o) = self.observer() {
            o.response(&self.id, self.kind, &head);
        }
        let Some(mut start) = self.started else { return };
        for hop in head.redirects {
            if let Some(at) = hop.headers_end {
                self.trace_send(Some(at), &hop.new_url, &hop.new_method);
                start = at;
            }
        }
        // InspectorTraceEvents::DidReceiveResourceResponse / DidFinishLoading
        // sample delivery on the consumer thread. Keep the earlier transport
        // instants in the payload (inspector_trace_events.cc:183-221,958-972).
        self.trace("ResourceReceiveResponse", None, &|| {
            let mut data = json!({
                "frame":self.frame.to_string(), "requestId":self.id,
                "statusCode":status, "mimeType":mime, "protocol":head.protocol
            });
            if let Some(end) = head.headers_end.filter(|end| start <= *end) {
                if let Some(base) = tl::timestamp_seconds(start) {
                    let offset = |at: Instant| (at - start).as_secs_f64() * 1000.;
                    let sent = head.send_start.filter(|at| start <= *at && *at <= end);
                    data["timing"] = json!({
                        "requestTime":base, "sendStart":sent.map(offset).unwrap_or(-1.),
                        "receiveHeadersEnd":offset(end)
                    });
                }
            }
            data
        });
    }
    fn received(&mut self, chunk: &[u8], at: Option<Instant>) {
        let length = chunk.len();
        if let Some(o) = self.observer() {
            o.received(&self.id, self.kind, chunk, at);
        }
        self.bytes += length;
        if length > 0 {
            self.trace("ResourceReceivedData", None, &|| {
                json!({
                    "frame":self.frame.to_string(), "requestId":self.id,"decodedBodyLength":length
                })
            });
        }
    }
    fn end(&mut self, failed: bool, encoded: Option<u64>, at: Option<Instant>) {
        self.done = true;
        self.trace("ResourceFinish", None, &|| {
            let mut data = json!({
                "requestId":self.id, "didFail":failed, "decodedBodyLength":self.bytes
            });
            if let Some(finish) = at.and_then(tl::timestamp_seconds) {
                data["finishTime"] = finish.into();
            }
            if let Some(length) = encoded {
                data["encodedDataLength"] = length.into();
            }
            data
        });
    }
    fn finish(&mut self, encoded: Option<u64>, at: Option<Instant>) {
        self.end(false, encoded, at);
        if let Some(o) = self.observer() {
            o.finished(&self.id, self.kind, encoded, at);
        }
    }
    fn failed(&mut self, error: &str, cancelled: bool) {
        self.end(true, None, None);
        if let Some(o) = self.observer() {
            o.failed(&self.id, self.kind, error, cancelled);
        }
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        if !self.done {
            self.failed("Canceled", true);
        }
    }
}

fn observed<T>(operation: io::Result<T>, mut probe: Request) -> io::Result<Observed<T>> {
    let operation = operation.inspect_err(|e| probe.failed(&e.to_string(), false))?;
    Ok(Observed {
        operation,
        request: probe,
    })
}

impl URLLoader for InstrumentedLoader {
    fn Load(&mut self, req: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        let probe = self.begin(req);
        let operation = self.inner.Load(req);
        let Some(probe) = probe else { return operation };
        Ok(Box::new(observed(operation, probe)?))
    }
    fn LoadKeepalive(&mut self, req: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        let probe = self.begin(req);
        let operation = self.inner.LoadKeepalive(req);
        let Some(probe) = probe else { return operation };
        Ok(Box::new(observed(operation, probe)?))
    }
    fn LoadStream(&mut self, req: &URLRequest) -> io::Result<Box<dyn URLStreamOperation>> {
        let probe = self.begin(req);
        let operation = self.inner.LoadStream(req);
        let Some(probe) = probe else { return operation };
        Ok(Box::new(observed(operation, probe)?))
    }
}

impl URLStreamOperation for Observed<Box<dyn URLStreamOperation>> {
    fn BodyProgress(&self) -> (Option<Instant>, Option<u64>) {
        self.operation.BodyProgress()
    }
    fn Poll(&mut self, max_bytes: usize) -> io::Result<Option<URLLoadEvent>> {
        let result = self.operation.Poll(max_bytes);
        let probe = &mut self.request;
        if !probe.done {
            match &result {
                Ok(Some(URLLoadEvent::Response(head))) => {
                    probe.response(ResourceHead {
                        url: &head.final_url,
                        status: head.status_code,
                        mime: &head.mime_type,
                        headers: &head.headers,
                        redirects: &head.redirects,
                        send_start: head.send_start,
                        headers_end: head.headers_end,
                        protocol: head.protocol,
                    });
                }
                Ok(Some(URLLoadEvent::Data(chunk))) => {
                    probe.received(chunk, self.operation.BodyProgress().0)
                }
                Ok(Some(URLLoadEvent::Finished)) => {
                    let (at, length) = self.operation.BodyProgress();
                    probe.finish(length, at)
                }
                Err(e) => probe.failed(&e.to_string(), false),
                Ok(None) => {}
            }
        }
        result
    }
    fn SetWakeCallback(&mut self, wake: URLWakeCallback) {
        self.operation.SetWakeCallback(wake)
    }
}
impl URLLoadOperation for Observed<Box<dyn URLLoadOperation>> {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        let result = self.operation.Poll();
        let probe = &mut self.request;
        if !probe.done {
            match &result {
                Ok(Some(response)) => {
                    probe.response(ResourceHead {
                        url: &response.final_url,
                        status: response.status_code,
                        mime: &response.mime_type,
                        headers: &response.headers,
                        redirects: &response.redirects,
                        send_start: response.send_start,
                        headers_end: response.headers_end,
                        protocol: response.protocol,
                    });
                    probe.received(&response.body, response.response_end);
                    probe.finish(response.encoded_body_length, response.response_end);
                }
                Err(e) => probe.failed(&e.to_string(), false),
                Ok(None) => {}
            }
        }
        result
    }
    fn HasResponseStarted(&self) -> Option<bool> {
        self.operation.HasResponseStarted()
    }
    fn CancelKeepalive(&mut self) -> io::Result<()> {
        self.operation.CancelKeepalive()
    }
    fn DetachForKeepalive(&mut self) -> io::Result<()> {
        self.operation.DetachForKeepalive()
    }
    fn SetWakeCallback(&mut self, wake: URLWakeCallback) {
        self.operation.SetWakeCallback(wake)
    }
    fn SetDefer(&mut self, defer: RequestDefer) {
        self.operation.SetDefer(defer)
    }
    fn SetScheduling(&mut self, d: RequestDestination, defer: RequestDefer, script: ScriptType) {
        self.operation.SetScheduling(d, defer, script)
    }
    fn SetPriority(&mut self, priority: ResourceLoadPriority) {
        self.operation.SetPriority(priority)
    }
}

/// Fetch and XMLHttpRequest bypass URLLoader. Feed their raw transport
/// notifications into the same transfer, never a second request.
pub(super) fn script_observer(
    observer: Option<Rc<dyn ResourceObserver>>,
) -> loader::fetch::xhr_transport::TransferObserver {
    use loader::fetch::xhr_transport::{HTTPStreamEvent as Stream, TransferEvent as Event};
    use weborigin::content_security_policy::CSPRequestContext as Context;
    Box::new(move |r| {
        let kind = match r.fetch.as_ref().map(|f| f.context) {
            Some(Context::XMLHttpRequest) => "XHR",
            Some(Context::Fetch) => "Fetch",
            Some(Context::EventSource) => "EventSource",
            Some(Context::WorkerScript | Context::WorkerMainScript) => "Script",
            Some(Context::Beacon | Context::Ping) => "Ping",
            _ => "Other",
        };
        let mut probe = Request::begin(
            observer.as_ref(),
            kind,
            ResourceRequest {
                url: &r.url,
                method: &r.method,
                referrer: &r.referrer,
                headers: &r.headers,
                body: &r.body,
                encoded: false,
            },
        )?;
        Some(Box::new(move |event| {
            if probe.done {
                return;
            }
            match event {
                Event::Response(r) => {
                    probe.response(ResourceHead {
                        url: &r.final_url,
                        status: r.status,
                        mime: &r.mime_type,
                        headers: &r.headers,
                        redirects: &r.redirects,
                        send_start: r.send_start,
                        headers_end: r.headers_end,
                        protocol: r.protocol,
                    });
                    probe.received(&r.body, r.response_end);
                    probe.finish(r.encoded_body_length, r.response_end);
                }
                Event::Stream(Stream::Response {
                    final_url,
                    status,
                    content_type,
                    headers,
                    redirects,
                    send_start,
                    headers_end,
                    protocol,
                    ..
                }) => {
                    probe.response(ResourceHead {
                        url: final_url,
                        status: *status,
                        mime: content_type,
                        headers,
                        redirects,
                        send_start: *send_start,
                        headers_end: *headers_end,
                        protocol,
                    });
                }
                Event::Stream(Stream::Data(bytes, at)) => probe.received(bytes, Some(*at)),
                Event::Stream(Stream::Finished(length, at)) => probe.finish(*length, Some(*at)),
                Event::Failed(e) => probe.failed(&e.to_string(), false),
                Event::Canceled => probe.failed("Canceled", true),
            }
        }))
    })
}
