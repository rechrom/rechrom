//! Exercise the public HTTP and XHR surfaces over the same supplied wire.
#![allow(non_snake_case)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    io,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use transport::http_transport::*;

#[derive(Default, Debug)]
struct Wire {
    requests: Mutex<Vec<WireRequest>>,
    reads: Arc<AtomicUsize>,
}

impl HTTPTransport for Wire {
    fn start(&self, request: WireRequest) -> io::Result<Box<dyn HTTPTransfer>> {
        let mut head = http::Response::builder();
        head = match request.uri().path() {
            "/redirect" => head.status(302).header("Location", "/ok"),
            "/escape" => head.status(302).header("Location", "https://outside.test/"),
            _ => head
                .header("Content-Type", "text/plain; charset=utf-8")
                .header("Content-DPR", "-2"),
        };
        let delayed = request.uri().path() == "/delayed";
        let body = if request.uri().path() == "/large" {
            vec![b'x'; 1024 * 1024 + 5]
        } else {
            b"abcd".to_vec()
        };
        self.requests.lock().unwrap().push(request);
        Ok(Box::new(Reply {
            head: Some(head.body(()).unwrap()),
            delayed,
            reads: self.reads.clone(),
            body,
        }))
    }
}
struct Reply {
    head: Option<WireResponse>,
    reads: Arc<AtomicUsize>,
    delayed: bool,
    body: Vec<u8>,
}
impl HTTPTransfer for Reply {
    fn poll_headers(&mut self, _: &mut Context<'_>) -> Poll<io::Result<WireResponse>> {
        Poll::Ready(Ok(self.head.take().unwrap()))
    }
    fn poll_read(
        &mut self,
        cx: &mut Context<'_>,
        max: usize,
    ) -> Poll<io::Result<Option<WireBytes>>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        if std::mem::take(&mut self.delayed) {
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        // Return a short read so a buffered task has to account for more
        // than one available chunk before it yields.
        let count = max.min(700 * 1024).min(self.body.len());
        Poll::Ready(Ok((count != 0).then(|| self.body.drain(..count).collect())))
    }
}

fn client(slots: usize, limit: usize) -> (Arc<Wire>, HTTPRequestTransport) {
    let wire = Arc::new(Wire::default());
    let transport = HTTPRequestTransport::new(HTTPTransportOptions {
        backend: NetworkTransport::same_origin("https://example.test", wire.clone()).unwrap(),
        max_parallel_requests: slots,
        max_response_bytes: limit,
        ..Default::default()
    })
    .unwrap();
    (wire, transport)
}
fn get(path: &str) -> HTTPRequestData {
    HTTPRequestData {
        method: "GET".into(),
        url: format!("https://example.test/{path}"),
        ..Default::default()
    }
}

#[test]
fn policy_follows_redirects_and_filters_credentials_before_each_exchange() {
    let (wire, mut client) = client(1, 4);
    let mut request = get("redirect");
    request.headers = vec![
        ("Cookie".into(), "a=b".into()),
        ("Range".into(), "bytes=0-3".into()),
    ];
    let response = client.Start(&request).unwrap().Poll().unwrap().unwrap();
    assert_eq!(response.final_url, "https://example.test/ok");
    assert_eq!(response.redirects.len(), 1);
    assert_eq!(response.content_dpr, None);
    assert_eq!(response.body, b"abcd");
    let requests = wire.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].headers()["range"], "bytes=0-3");
    assert!(requests.iter().all(|r| !r.headers().contains_key("cookie")));
}

#[test]
fn origin_check_applies_to_redirects_before_transport() {
    let (wire, mut client) = client(1, 4);
    assert!(client.Start(&get("escape")).is_err());
    assert!(client
        .Start(&HTTPRequestData {
            method: "POST".into(),
            ..get("ok")
        })
        .is_err());
    assert_eq!(wire.requests.lock().unwrap().len(), 1);
}

#[test]
fn cancel_releases_lane_and_stream_reads_only_on_demand() {
    let (wire, mut client) = client(1, 4);
    let mut first = client.StartStream(&get("ok")).unwrap();
    assert!(matches!(
        first.Poll(2).unwrap(),
        Some(HTTPStreamEvent::Response { .. })
    ));
    let mut next = client.Start(&get("ok")).unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    next.SetWakeCallback(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    assert_eq!(wire.reads.load(Ordering::Relaxed), 0);
    assert!(next.Poll().unwrap().is_none());
    drop(first);
    assert!(wakes.load(Ordering::Relaxed) > 0);
    assert_eq!(next.Poll().unwrap().unwrap().body, b"abcd");
}

#[test]
fn a_pending_read_can_complete_into_smaller_buffers() {
    let (wire, mut client) = client(1, 4);
    let mut stream = client.StartStream(&get("delayed")).unwrap();
    stream.Poll(4).unwrap();
    assert!(stream.Poll(4).unwrap().is_none());
    for expected in [b"ab", b"cd"] {
        assert!(
            matches!(stream.Poll(2).unwrap(),Some(HTTPStreamEvent::Data(data, _)) if data==expected)
        );
    }
    assert_eq!(wire.reads.load(Ordering::Relaxed), 2);
    assert!(matches!(
        stream.Poll(1).unwrap(),
        Some(HTTPStreamEvent::Finished(..))
    ));
}

#[test]
fn buffered_response_yields_after_one_mib_and_wakes_without_a_pending_read() {
    let (wire, mut client) = client(1, 1024 * 1024 + 5);
    let mut op = client.Start(&get("large")).unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    op.SetWakeCallback(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    let before = wakes.load(Ordering::Relaxed);
    assert!(op.Poll().unwrap().is_none());
    assert_eq!(wire.reads.load(Ordering::Relaxed), 2);
    assert_eq!(wakes.load(Ordering::Relaxed), before + 1);
    let response = op.Poll().unwrap().unwrap();
    assert_eq!(response.body, vec![b'x'; 1024 * 1024 + 5]);
    assert_eq!(wire.reads.load(Ordering::Relaxed), 4);
}

#[test]
fn buffered_response_limit_is_preserved_across_loading_tasks() {
    let (_, mut client) = client(1, 1024 * 1024);
    let mut op = client.Start(&get("large")).unwrap();
    assert!(op.Poll().unwrap().is_none());
    assert_eq!(op.Poll().unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        client.Start(&get("ok")).unwrap().HasResponseStarted(),
        Some(true)
    );
}

#[test]
fn streaming_response_keeps_single_chunk_demand_and_cancel() {
    let (wire, mut client) = client(1, 2 * 1024 * 1024);
    let mut stream = client.StartStream(&get("large")).unwrap();
    assert!(matches!(
        stream.Poll(usize::MAX).unwrap(),
        Some(HTTPStreamEvent::Response { .. })
    ));
    assert_eq!(wire.reads.load(Ordering::Relaxed), 0);
    for (requested, expected) in [(usize::MAX, 64 * 1024), (7, 7)] {
        assert!(matches!(
            stream.Poll(requested).unwrap(),
            Some(HTTPStreamEvent::Data(data, _)) if data.len() == expected
        ));
    }
    drop(stream);
    assert_eq!(wire.reads.load(Ordering::Relaxed), 2);
    let next = client.Start(&get("ok")).unwrap();
    assert_eq!(next.HasResponseStarted(), Some(true));
}

#[test]
fn oversized_body_releases_admission_immediately() {
    let (_, mut client) = client(1, 3);
    let mut op = client.Start(&get("ok")).unwrap();
    assert_eq!(op.Poll().unwrap_err().kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        client.Start(&get("ok")).unwrap().HasResponseStarted(),
        Some(true)
    );
}

#[test]
fn priority_change_admits_queued_work_without_reissuing() {
    let (wire, mut client) = client(4, 4);
    let _a = client.Start(&get("ok")).unwrap();
    let _b = client.Start(&get("ok")).unwrap();
    let mut waiting = client.Start(&get("ok")).unwrap();
    assert_eq!(waiting.HasResponseStarted(), Some(false));
    waiting.SetPriority(HTTPRequestPriority::High);
    assert!(waiting.Poll().unwrap().is_some());
    assert_eq!(wire.requests.lock().unwrap().len(), 3);
}

#[test]
fn default_transport_does_not_open_a_connection() {
    let mut client = HTTPRequestTransport::new(HTTPTransportOptions::default()).unwrap();
    assert_eq!(
        client.Start(&get("page")).err().unwrap().kind(),
        io::ErrorKind::NotConnected
    );
    assert_eq!(
        client.StartStream(&get("page")).err().unwrap().kind(),
        io::ErrorKind::NotConnected
    );
}

#[test]
fn injected_http_sends_one_prepared_exchange_per_hop() {
    let wire = Arc::new(Wire::default());
    let mut client = HTTPRequestTransport::new(HTTPTransportOptions {
        backend: NetworkTransport::http(wire.clone()),
        ..Default::default()
    })
    .unwrap();
    let mut request = get("redirect");
    request.method = "POST".into();
    request.body = vec![0, 255, 7];
    request
        .headers
        .push(("Authorization".into(), "Bearer test".into()));
    let response = client.Start(&request).unwrap().Poll().unwrap().unwrap();
    assert_eq!(response.final_url, "https://example.test/ok");
    assert_eq!(response.redirects.len(), 1);
    let requests = wire.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method(), "POST");
    assert_eq!(requests[0].headers()["authorization"], "Bearer test");
    assert_eq!(requests[0].body().as_ref(), &[0, 255, 7]);
    assert_eq!(requests[1].method(), "GET");
    assert!(requests[1].body().is_empty());
}

#[test]
fn websocket_override_keeps_the_same_http_backend() {
    use transport::websocket::*;
    use transport::xhr_transport::CreateHTTPXMLHttpRequestTransport;

    #[derive(Debug, Default)]
    struct Service(AtomicUsize);

    struct Connection(Mutex<Option<WebSocketEvent>>);
    impl WebSocketConnection for Connection {
        fn Send(&self, _: WebSocketSend) {}
        fn Poll(&self) -> Option<WebSocketEvent> {
            self.0.lock().unwrap().take()
        }
        fn HasEvent(&self) -> bool {
            self.0.lock().unwrap().is_some()
        }
        fn SetWakeCallback(&self, _: URLWakeCallback) {}
    }
    impl WebSocketTransport for Service {
        fn connect(&self, request: WebSocketRequest) -> io::Result<Box<dyn WebSocketConnection>> {
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err(io::Error::other("rejected connection"));
            }
            let event = WebSocketEvent::TextMessage(request.url);
            Ok(Box::new(Connection(Mutex::new(Some(event)))))
        }
    }

    let wire = Arc::new(Wire::default());
    let mut options = HTTPTransportOptions {
        backend: NetworkTransport::same_origin("https://example.test", wire.clone()).unwrap(),
        ..Default::default()
    };
    let request = WebSocketRequest {
        url: "wss://example.test/events".into(),
        ..Default::default()
    };
    let err = StartWebSocket(request.clone(), &options).err().unwrap();
    assert_eq!(err.kind(), io::ErrorKind::Unsupported);

    let service = Arc::new(Service::default());
    options.backend = options.backend.with_websocket(service.clone());
    let mut client = CreateHTTPXMLHttpRequestTransport(&options).unwrap();
    let err = client.StartWebSocket(request.clone()).err().unwrap();
    assert_eq!(err.to_string(), "rejected connection");
    let first = client.StartWebSocket(request.clone()).unwrap();
    let second = StartWebSocket(request.clone(), &options).unwrap();
    assert!(matches!(first.Poll(), Some(WebSocketEvent::TextMessage(url)) if url == request.url));
    assert!(!first.HasEvent() && second.HasEvent());
    assert!(wire.requests.lock().unwrap().is_empty());

    let response = client
        .Start(&get("redirect"))
        .unwrap()
        .Poll()
        .unwrap()
        .unwrap();
    assert_eq!(response.final_url, "https://example.test/ok");
    assert_eq!(wire.requests.lock().unwrap().len(), 2);
    assert_eq!(service.0.load(Ordering::Relaxed), 3);
}

#[test]
fn shared_xhr_delivers_streams_and_observes_cancellation_once() {
    use std::{cell::RefCell, rc::Rc};
    use transport::xhr_transport::{
        CreateObservedHTTPTransport, SharedXMLHttpRequestTransport, TransferEvent,
        XMLHttpRequestTransport, XMLHttpStreamEvent,
    };

    let wire = Arc::new(Wire::default());
    let options = HTTPTransportOptions {
        backend: NetworkTransport::same_origin("https://example.test", wire.clone()).unwrap(),
        max_parallel_requests: 1,
        ..Default::default()
    };
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let client = CreateObservedHTTPTransport(
        &options,
        Some(Box::new(move |_| {
            let log = log.clone();
            Some(Box::new(move |event| {
                log.borrow_mut().push(match event {
                    TransferEvent::Response(_) => "response",
                    TransferEvent::Stream(HTTPStreamEvent::Response { .. }) => "head",
                    TransferEvent::Stream(HTTPStreamEvent::Data(..)) => "data",
                    TransferEvent::Stream(HTTPStreamEvent::Finished(..)) => "eof",
                    TransferEvent::Failed(_) => "failed",
                    TransferEvent::Canceled => "cancel",
                });
            }))
        })),
    )
    .unwrap();
    let owner = Rc::new(RefCell::new(client));
    let mut first = SharedXMLHttpRequestTransport(owner.clone());
    let mut second = SharedXMLHttpRequestTransport(owner.clone());
    let mut pending = first.Start(&get("delayed")).unwrap();
    assert!(pending.Poll().unwrap().is_none());
    pending.Cancel();
    pending.Cancel();
    drop(pending);
    assert!(first.Start(&get("escape")).is_err());
    drop(first);

    let mut stream = second.StartStream(&get("ok")).unwrap();
    assert!(matches!(
        stream.Poll(2).unwrap(),
        Some(XMLHttpStreamEvent::Response { status: 200, .. })
    ));
    for bytes in [b"ab", b"cd"] {
        assert!(
            matches!(stream.Poll(2).unwrap(), Some(XMLHttpStreamEvent::Data(chunk)) if chunk == bytes)
        );
    }
    assert!(matches!(
        stream.Poll(2).unwrap(),
        Some(XMLHttpStreamEvent::Finished)
    ));
    let response = second
        .Start(&get("redirect"))
        .unwrap()
        .Poll()
        .unwrap()
        .unwrap();
    assert_eq!(response.body, b"abcd");
    assert_eq!(
        response.url_list,
        ["https://example.test/redirect", "https://example.test/ok"]
    );
    assert_eq!(
        &*events.borrow(),
        &["cancel", "failed", "head", "data", "data", "eof", "response"]
    );
    assert_eq!(wire.requests.lock().unwrap().len(), 5);
    drop(second);
    assert_eq!(Rc::strong_count(&owner), 1);
}

#[test]
fn data_url_clients_share_decoding_and_keep_head_bodyless() {
    use transport::xhr_transport::StartDataURLXMLHttpRequest;
    let url = "data:text/plain;charset=UTF-8,A%23%FF%2G%#ignored";
    let expected = b"A#\xff%2G%";
    let (bytes, mime) = transport::DecodeStaticDataURL(url, expected.len()).unwrap();
    assert_eq!(bytes, expected);
    assert_eq!(mime, "text/plain");
    assert!(transport::DecodeStaticDataURL(url, expected.len() - 1).is_err());
    for method in ["GET", "HEAD"] {
        let mut op = StartDataURLXMLHttpRequest(&HTTPRequestData {
            method: method.into(),
            url: url.into(),
            ..Default::default()
        })
        .unwrap();
        let response = op.Poll().unwrap().unwrap();
        assert_eq!(response.mime_type, mime);
        assert_eq!(
            response.body,
            if method == "HEAD" {
                &[][..]
            } else {
                &expected[..]
            }
        );
        assert!(op.Poll().unwrap().is_none());
    }
}
