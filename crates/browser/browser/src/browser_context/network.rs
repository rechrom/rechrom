//! Observe one transfer per URLLoader operation. Native timeline probes are
//! independent of the optional inspector. Borrow body chunks only for active observers.
use browser_tracing::timeline as tl;
use loader::network::*;
use serde_json::{json, Value};
use std::{
    io,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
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
    pub send_start: Option<std::time::Instant>,
    pub headers_end: Option<std::time::Instant>,
    pub length: Option<u64>,
}

// Kept: embedder resource observer, impl in browser_app.
pub trait ResourceObserver {
    fn enabled(&self) -> bool;
    fn sent(&self, id: &str, kind: &str, frame: u64, request: ResourceRequest<'_>);
    fn response(&self, id: &str, kind: &str, head: &ResourceHead<'_>);
    fn received(&self, id: &str, kind: &str, chunk: &[u8]);
    fn finished(&self, id: &str, kind: &str, bytes: usize);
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
            kind,
            bytes: 0,
            done: false,
        };
        probe.trace("ResourceSendRequest", &|| {
            json!({
                "requestId":probe.id,"frame":frame.to_string(),"url":request.url,
                "requestMethod":request.method,"resourceType":kind
            })
        });

        if let Some(observer) = observer {
            observer.sent(&probe.id, kind, frame, request);
        }
        Some(probe)
    }
}

impl Request {
    fn trace(&self, name: &'static str, data: &dyn Fn() -> Value) {
        if self.recording != 0 && self.recording == browser_tracing::active_recording_id() {
            tl::instant(tl::TIMELINE, name, &|| {
                let mut args = json!({});
                args["data"] = data();
                args
            });
        }
    }
    fn observer(&self) -> Option<&dyn ResourceObserver> {
        self.observer.as_deref().filter(|o| o.enabled())
    }
    fn response(&self, head: ResourceHead<'_>) {
        let (status, mime) = (head.status, head.mime);
        if let Some(o) = self.observer() {
            o.response(&self.id, self.kind, &head);
        }
        self.trace("ResourceReceiveResponse", &|| json!({
            "frame":self.frame.to_string(),"requestId":self.id,"statusCode":status,"mimeType":mime
        }));
    }
    fn received(&mut self, chunk: &[u8]) {
        let length = chunk.len();
        if let Some(o) = self.observer() {
            o.received(&self.id, self.kind, chunk);
        }
        self.bytes += length;
        if length > 0 {
            self.trace("ResourceReceivedData", &|| {
                json!({
                    "frame":self.frame.to_string(), "requestId":self.id,"decodedBodyLength":length
                })
            });
        }
    }
    fn end(&mut self, failed: bool) {
        self.done = true;
        self.trace("ResourceFinish", &|| {
            json!({
                "requestId":self.id, "didFail":failed, "decodedBodyLength":self.bytes
            })
        });
    }
    fn finish(&mut self) {
        self.end(false);
        if let Some(o) = self.observer() {
            o.finished(&self.id, self.kind, self.bytes);
        }
    }
    fn failed(&mut self, error: &str, cancelled: bool) {
        self.end(true);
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
                        length: head.expected_content_length,
                    });
                }
                Ok(Some(URLLoadEvent::Data(chunk))) => probe.received(chunk),
                Ok(Some(URLLoadEvent::Finished)) => probe.finish(),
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
                        length: response.expected_content_length,
                    });
                    probe.received(&response.body);
                    probe.finish();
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
                        length: r.expected_content_length,
                    });
                    probe.received(&r.body);
                    probe.finish();
                }
                Event::Stream(Stream::Response {
                    final_url,
                    status,
                    content_type,
                    headers,
                    redirects,
                    send_start,
                    headers_end,
                    expected_content_length,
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
                        length: *expected_content_length,
                    });
                }
                Event::Stream(Stream::Data(bytes)) => probe.received(bytes),
                Event::Stream(Stream::Finished) => probe.finish(),
                Event::Failed(e) => probe.failed(&e.to_string(), false),
                Event::Canceled => probe.failed("Canceled", true),
            }
        }))
    })
}
