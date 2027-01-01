//! Drive the common network pipeline from a pull-based embedder. Each
//! operation owns its admission permit until EOF, failure or cancellation.
use super::{
    admission::{Admission, ScheduledSlot},
    trace::RequestTrace,
    client::*,
    FetchMode, HTTPTransportOptions,
};
use std::{
    cell::Cell,
    future::{poll_fn, Future},
    io,
    pin::Pin,
    rc::Rc,
    sync::{Arc, Mutex},
    task::{Context, Poll, Wake, Waker},
    time::Instant,
};
use http_exchange::{self as policy, protocol_error, Exchange, TransferError};
use url::{Origin, Url};

// services/network/public/cpp/loading_params.h:16-21 and Blink
// response_body_loader.cc:590-664. Budget already available response bytes
// across all successful reads in a buffered loading task.
const MAX_NUM_CONSUMED_BYTES_IN_TASK: usize = 1024 * 1024;

// Streaming callers consume one wire chunk at a time (net_adapters.cc:17-44).
const MAX_STREAM_CHUNK: usize = 64 * 1024;

#[derive(Debug)]
struct Host {
    anonymous_origin: Option<Origin>,
    wire: Arc<dyn HTTPTransport>,
}

impl NetworkTransport {
    /// Inject a trusted single-hop HTTP implementation. The shared policy
    /// prepares cookies, preflights and each redirect before calling it.
    /// The host must deliver the actual status and all response headers.
    pub fn http(wire: Arc<dyn HTTPTransport>) -> Self {
        Self::new(
            Arc::new(Host {
                anonymous_origin: None,
                wire,
            }),
            None,
        )
    }

    /// An embedding may expose only the anonymous resources of its own origin.
    /// The browser service enforces this restriction on every hop.
    pub fn same_origin(origin: &str, wire: Arc<dyn HTTPTransport>) -> io::Result<Self> {
        let url = Url::parse(origin).map_err(io::Error::other)?;
        if !matches!(url.scheme(), "https" | "http") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self::new(
            Arc::new(Host {
                anonymous_origin: Some(url.origin()),
                wire,
            }),
            None,
        ))
    }
    pub fn offline() -> Self {
        Self::new(Arc::new(Offline), None)
    }
}
#[derive(Debug)]
struct Offline;
impl Factory for Offline {
    fn credentials(&self) -> bool {
        false
    }
    fn client(&self, _: HTTPTransportOptions) -> io::Result<Arc<dyn Client>> {
        Ok(Arc::new(Offline))
    }
}
impl Client for Offline {
    fn start(&self, _: &HTTPRequestData) -> io::Result<Box<dyn HTTPRequestOperation>> {
        Err(io::ErrorKind::NotConnected.into())
    }
    fn stream(&self, _: &HTTPRequestData) -> io::Result<Box<dyn HTTPStreamOperation>> {
        Err(io::ErrorKind::NotConnected.into())
    }
}
impl Factory for Host {
    fn credentials(&self) -> bool {
        self.anonymous_origin.is_none()
    }
    fn client(&self, options: HTTPTransportOptions) -> io::Result<Arc<dyn Client>> {
        Ok(Arc::new(Session(Arc::new(Connection {
            anonymous_origin: self.anonymous_origin.clone(),
            wire: self.wire.clone(),
            admission: Admission::new(options.max_parallel_requests),
            options,
        }))))
    }
}

struct Connection {
    anonymous_origin: Option<Origin>,
    wire: Arc<dyn HTTPTransport>,
    admission: Admission,
    options: HTTPTransportOptions,
}
impl Exchange for Connection {
    async fn send(&self, mut request: WireRequest) -> Result<policy::WireStart, TransferError> {
        if let Some(origin) = &self.anonymous_origin {
            let target = Url::parse(&request.uri().to_string()).map_err(protocol_error)?;
            if &target.origin() != origin
                || request.method() != http::Method::GET
                || !request.body().is_empty()
            {
                return Err(protocol_error("transport permits only same-origin GET"));
            }
            // Never forward the outer browser's identity or arbitrary inner
            // request headers through the embedder's authority.
            let fields = std::mem::take(request.headers_mut());
            for name in ["accept", "range", "accept-language"] {
                for value in fields.get_all(name) {
                    request.headers_mut().append(name, value.clone());
                }
            }
        }
        let sent = Instant::now();
        let (head, actual) = policy::send_wire(self.wire.as_ref(), request)
            .await
            .map_err(protocol_error)?;
        Ok((head, actual.or(Some(sent))))
    }
}

struct Session(Arc<Connection>);
impl Client for Session {
    fn start(&self, r: &HTTPRequestData) -> io::Result<Box<dyn HTTPRequestOperation>> {
        Ok(Box::new(self.open(r, false)?))
    }
    fn stream(&self, r: &HTTPRequestData) -> io::Result<Box<dyn HTTPStreamOperation>> {
        Ok(Box::new(self.open(r, true)?))
    }
}
impl Session {
    fn open(&self, r: &HTTPRequestData, stream: bool) -> io::Result<Operation> {
        if let (Some(origin), Some(fetch)) = (&self.0.anonymous_origin, &r.fetch) {
            if fetch.mode != FetchMode::Navigate
                && fetch.requestor_origin.Serialize() != origin.ascii_serialization()
            {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        let trace = RequestTrace::queued(r, stream);
        let signal = Arc::new(Signal::default());
        let session = self.0.clone();
        let request = r.clone();
        let priority = Rc::new(Cell::new(r.priority));
        let queued = priority.clone();
        let opening: Opening = Box::pin(async move {
            // Requeue only before admission. Changing priority cannot replay
            // a request whose headers or body are already in flight.
            let mut lane = queued.get();
            let mut permit = std::pin::pin!(session.admission.acquire_slot(lane));
            let slot = poll_fn(|cx| {
                if lane != queued.get() {
                    lane = queued.get();
                    permit.set(session.admission.acquire_slot(lane));
                }
                permit.as_mut().poll(cx)
            })
            .await
            .map_err(io::Error::other)?;
            trace.admitted();
            let start = policy::fetch_response(&request, &session.options.policy(), &*session, trace, 0)
                .await
                .map_err(|e| io::Error::other(e.message))?;
            Ok((
                Active {
                    body: start.incoming,
                    _slot: slot,
                    pending: WireBytes::new(),
                    requested: None,
                },
                start.response,
            ))
        });
        let mut op = Operation {
            priority,
            signal,
            opening: Some(opening),
            active: None,
            response: None,
            remaining: self.0.options.max_response_bytes,
            started: false,
        };
        op.poll_head()?;
        Ok(op)
    }
}

// The callback can be registered after a synchronous completion. Remember
// progress until the consumer starts its next poll.
#[derive(Default)]
struct Signal(Mutex<(Option<HTTPWakeCallback>, bool)>);
impl Signal {
    fn register(&self, callback: HTTPWakeCallback) {
        let mut s = self.0.lock().unwrap();
        s.0 = Some(callback.clone());
        let ready = s.1;
        drop(s);
        if ready {
            callback()
        }
    }
}
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref()
    }
    fn wake_by_ref(self: &Arc<Self>) {
        let callback = {
            let mut s = self.0.lock().unwrap();
            s.1 = true;
            s.0.clone()
        };
        if let Some(w) = callback {
            w()
        }
    }
}
struct Active {
    body: Box<dyn HTTPTransfer>,
    _slot: ScheduledSlot,
    pending: WireBytes,
    requested: Option<usize>,
}
type Opening = Pin<Box<dyn Future<Output = io::Result<(Active, HTTPResponseData)>>>>;
struct Operation {
    priority: Rc<Cell<HTTPRequestPriority>>,
    signal: Arc<Signal>,
    opening: Option<Opening>,
    active: Option<Active>,
    response: Option<HTTPResponseData>,
    remaining: usize,
    started: bool,
}
impl Operation {
    fn poll_head(&mut self) -> io::Result<bool> {
        let Some(future) = self.opening.as_mut() else {
            return Ok(self.active.is_some());
        };
        let waker = Waker::from(self.signal.clone());
        let Poll::Ready(result) = future.as_mut().poll(&mut Context::from_waker(&waker)) else {
            return Ok(false);
        };
        self.opening = None;
        let (active, head) = result?;
        self.started = true;
        self.active = Some(active);
        self.response = Some(head);
        self.signal.clone().wake();
        Ok(true)
    }
    fn read(&mut self, max: usize) -> Poll<io::Result<Option<WireBytes>>> {
        let waker = Waker::from(self.signal.clone());
        let active = self.active.as_mut().unwrap();
        // The consumer can shrink its read buffer while a pull is pending.
        // Preserve the original budget and drain any remainder before reading again.
        if !active.pending.is_empty() {
            let count = max.min(active.pending.len());
            return Poll::Ready(Ok(Some(active.pending.split_to(count))));
        }
        let budget = *active
            .requested
            .get_or_insert_with(|| max.min(self.remaining.saturating_add(1)));
        let Poll::Ready(result) = active
            .body
            .poll_read(&mut Context::from_waker(&waker), budget)
        else {
            return Poll::Pending;
        };
        active.requested = None;
        match result {
            Ok(Some(mut data)) => {
                if data.is_empty() || data.len() > budget || data.len() > self.remaining {
                    self.active = None;
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid or oversized HTTP body chunk",
                    )));
                }
                self.remaining -= data.len();
                if data.len() > max {
                    active.pending = data.split_off(max);
                }
                Poll::Ready(Ok(Some(data)))
            }
            Ok(None) => {
                self.active = None;
                Poll::Ready(Ok(None))
            }
            Err(error) => {
                self.active = None;
                Poll::Ready(Err(error))
            }
        }
    }
}
impl HTTPStreamOperation for Operation {
    fn SetWakeCallback(&mut self, wake: HTTPWakeCallback) {
        self.signal.register(wake)
    }
    fn Poll(&mut self, max: usize) -> io::Result<Option<HTTPStreamEvent>> {
        if max == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.signal.0.lock().unwrap().1 = false;
        if !self.poll_head()? {
            return Ok(None);
        }
        if let Some(head) = self.response.take() {
            return Ok(Some(head.into_head()));
        }
        match self.read(max.min(MAX_STREAM_CHUNK)) {
            Poll::Pending => Ok(None),
            Poll::Ready(chunk) => Ok(Some(match chunk? {
                Some(bytes) => HTTPStreamEvent::Data(bytes.into(), Instant::now()),
                None => HTTPStreamEvent::Finished(None, Instant::now()),
            })),
        }
    }
}
impl HTTPRequestOperation for Operation {
    fn SetWakeCallback(&mut self, wake: HTTPWakeCallback) {
        self.signal.register(wake)
    }
    fn SetPriority(&mut self, priority: HTTPRequestPriority) {
        if self.opening.is_some() && self.priority.replace(priority) != priority {
            self.signal.wake_by_ref()
        }
    }
    fn HasResponseStarted(&self) -> Option<bool> {
        Some(self.started)
    }
    fn Poll(&mut self) -> io::Result<Option<HTTPResponseData>> {
        self.signal.0.lock().unwrap().1 = false;
        if !self.poll_head()? {
            return Ok(None);
        }
        let mut budget = MAX_NUM_CONSUMED_BYTES_IN_TASK;
        while budget != 0 {
            match self.read(budget) {
                Poll::Pending => return Ok(None),
                Poll::Ready(chunk) => match chunk? {
                    Some(bytes) => {
                        budget -= bytes.len();
                        // ResourceLoader::DidReceiveDataImpl passes a span to
                        // Resource::AppendData. Keep the wire owner alive for
                        // the append, without first materializing another Vec.
                        self.response.as_mut().unwrap().body.extend_from_slice(&bytes);
                    }
                    None => {
                        let mut response = self.response.take().unwrap();
                        response.response_end = Some(Instant::now());
                        return Ok(Some(response));
                    }
                },
            }
        }
        // A synchronous source may still be readable. No pending wire read
        // will wake the client after yielding at the task boundary.
        self.signal.wake_by_ref();
        Ok(None)
    }
}
