mod support;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;
use transport::{
    DefaultURLLoader, RequestDestination, URLLoadOperation, URLLoader,
    URLRequest,
};

fn wait(operation: &mut dyn URLLoadOperation) -> io::Result<transport::URLResponse> {
    for _ in 0..500 {
        if let Some(response) = operation.Poll()? {
            return Ok(response);
        }
        thread::sleep(Duration::from_millis(10));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "URL load test timed out",
    ))
}

#[test]
fn default_loader_preserves_scheme_bytes_and_response_metadata() {
    let mut loader = DefaultURLLoader::new(support::options()).unwrap();

    let request = URLRequest {
        url: "data:text/plain;charset=WINDOWS-1252;base64,SGVsbG8=".to_owned(),
        ..URLRequest::default()
    };
    let mut data = loader.Load(&request).unwrap();
    let response = wait(&mut *data).unwrap();
    assert_eq!(response.body, b"Hello");
    assert_eq!(response.mime_type, "text/plain");
    assert_eq!(response.text_encoding, "windows-1252");
    assert!(data.Poll().unwrap().is_none());

    for (url, expected) in [
        ("data:image/png;base64,iVBORw0KGgo=#icon", b"\x89PNG\r\n\x1a\n".as_slice()),
        ("data:text/plain,a%23b#ignored", b"a#b".as_slice()),
    ] {
        let mut data = loader.Load(&URLRequest {
            url: url.to_owned(),
            ..URLRequest::default()
        }).unwrap();
        let response = wait(&mut *data).unwrap();
        assert_eq!(response.body, expected);
    }

    loader
        .RegisterMemoryURL(
            "memory:logo".to_owned(),
            "image/png".to_owned(),
            vec![0, 255, 1],
            "utf-8".to_owned(),
        )
        .unwrap();
    assert!(loader
        .RegisterMemoryURL(
            "memory:logo".to_owned(),
            "image/png".to_owned(),
            vec![],
            "utf-8".to_owned(),
        )
        .is_err());
    let mut memory = loader
        .Load(&URLRequest {
            url: "memory:logo".to_owned(),
            destination: RequestDestination::kImage,
            ..URLRequest::default()
        })
        .unwrap();
    assert_eq!(wait(&mut *memory).unwrap().body, [0, 255, 1]);

    let path = std::env::temp_dir().join(format!("layoutng url {}.bin", std::process::id()));
    std::fs::write(&path, [0, 255, 1]).unwrap();
    let file_url = format!("file://{}", path.to_string_lossy().replace(' ', "%20"));
    let mut file = loader
        .Load(&URLRequest {
            url: file_url.clone(),
            destination: RequestDestination::kFont,
            ..URLRequest::default()
        })
        .unwrap();
    let response = wait(&mut *file).unwrap();
    assert_eq!(response.body, [0, 255, 1]);
    assert_eq!(response.final_url, file_url);
    assert_eq!(response.mime_type, "application/octet-stream");
    std::fs::remove_file(path).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut input = [0_u8; 2048];
            let size = stream.read(&mut input).unwrap();
            let request = String::from_utf8_lossy(&input[..size]);
            let response = if request.starts_with("GET /start ") {
                "HTTP/1.1 302 Found\r\nLocation: /style.css\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                assert!(request.starts_with("GET /style.css "));
                "HTTP/1.1 200 OK\r\nContent-Type: text/css; charset=Windows-1252\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbody"
            };
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    let mut http = loader
        .Load(&URLRequest {
            url: format!("http://127.0.0.1:{port}/start"),
            destination: RequestDestination::kStyleSheet,
            ..URLRequest::default()
        })
        .unwrap();
    let response = wait(&mut *http).unwrap();
    server.join().unwrap();
    assert_eq!(response.status_code, 200);
    assert_eq!(
        response.final_url,
        format!("http://127.0.0.1:{port}/style.css")
    );
    assert_eq!(response.mime_type, "text/css");
    assert_eq!(response.text_encoding, "windows-1252");
    assert_eq!(response.body, b"body");
}

#[test]
fn streaming_sources_deliver_headers_bounded_chunks_and_one_eof() {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use transport::{DefaultURLLoader, URLLoadEvent, URLLoader, URLRequest};
    let bytes = b"<p>hello</p>";
    let path = std::env::temp_dir().join(format!(
        "url-stream-{}-{}.html",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, bytes).unwrap();
    let mut loader = DefaultURLLoader::new(Default::default()).unwrap();
    loader
        .RegisterMemoryURL(
            "memory:stream".into(),
            "text/html".into(),
            bytes.to_vec(),
            "utf-8".into(),
        )
        .unwrap();
    for url in [
        "memory:stream".to_owned(),
        "data:text/html,%3Cp%3Ehello%3C%2Fp%3E".into(),
        format!("file://{}", path.display()),
    ] {
        let mut stream = loader
            .LoadStream(&URLRequest {
                url,
                ..Default::default()
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut header = false;
        let mut body = vec![];
        loop {
            match stream.Poll(3).unwrap() {
                Some(URLLoadEvent::Response(head)) => {
                    assert!(!header);
                    header = true;
                    assert_eq!(head.mime_type, "text/html");
                }
                Some(URLLoadEvent::Data(data)) => {
                    assert!(header);
                    assert!(data.len() <= 3);
                    body.extend(data);
                }
                Some(URLLoadEvent::Finished) => {
                    assert!(header);
                    break;
                }
                None => {
                    assert!(Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
        assert_eq!(body, bytes);
        assert!(stream.Poll(3).unwrap().is_none());
    }
    let mut limited = DefaultURLLoader::new(transport::DefaultURLLoaderOptions {
        max_response_bytes: 3,
        ..Default::default()
    })
    .unwrap();
    let mut stream = limited
        .LoadStream(&URLRequest {
            url: format!("file://{}", path.display()),
            ..Default::default()
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut header = false;
    loop {
        match stream.Poll(3) {
            Ok(Some(URLLoadEvent::Response(_))) => header = true,
            Err(error) => {
                assert!(header);
                assert!(error.to_string().contains("size limit"));
                break;
            }
            Ok(None) => {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            other => panic!("unexpected over-limit delivery: {other:?}"),
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn dispatcher_keeps_the_selected_file_service_for_both_read_modes() {
    use std::sync::Arc;
    use transport::URLStreamOperation;

    struct Files {
        last: Option<String>,
        lifetime: Arc<()>,
    }
    impl URLLoader for Files {
        fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            self.last = Some(request.url.clone());
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "file rejected"))
        }

        fn LoadStream(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLStreamOperation>> {
            assert_eq!(self.last.as_deref(), Some("file:///first"));
            assert_eq!(request.url, "file:///second");
            assert_eq!(Arc::strong_count(&self.lifetime), 1);
            Err(io::Error::new(io::ErrorKind::Unsupported, "stream rejected"))
        }
    }

    let lifetime = Arc::new(());
    let weak = Arc::downgrade(&lifetime);
    let files = Box::new(Files { last: None, lifetime });
    let mut loader = DefaultURLLoader::with_files(Default::default(), files).unwrap();
    let request = |url: &str| URLRequest { url: url.into(), ..Default::default() };
    let error = loader.Load(&request("file:///first")).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let mut data = loader.Load(&request("data:text/plain,local")).unwrap();
    assert_eq!(wait(&mut *data).unwrap().body, b"local");
    let error = loader.LoadStream(&request("file:///second")).err().unwrap();
    assert_eq!(error.to_string(), "stream rejected");
    drop(loader);
    assert!(weak.upgrade().is_none());
}

#[test]
fn native_websocket_observes_the_bound_network_context() {
    use std::sync::Arc;
    use transport::websocket::{WebSocketEvent, WebSocketRequest};
    use transport::xhr_transport::CreateHTTPXMLHttpRequestTransport;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let store = Arc::new(cookies::CookieMonster::new());
    let mut options = support::options();
    options.user_agent = "loader-test".into();
    options.accept_language = "fr-CA".into();
    options.connect_timeout_ms = 5000;
    options.cookie_store = Some(store.clone());
    let mut client = CreateHTTPXMLHttpRequestTransport(&options).unwrap();
    drop(options);

    // The cookie changes after service selection. The handshake must see it.
    assert!(
        cookies::RestrictedCookieManager::new(store).SetCookieFromString(
            &format!("http://{address}/"),
            Some(("http", "127.0.0.1")),
            "channel=local",
        )
    );
    let socket = client
        .StartWebSocket(WebSocketRequest {
            url: format!("ws://{address}/events"),
            origin: format!("http://{address}"),
            site_for_cookies: Some(("http".into(), "127.0.0.1".into())),
            ..Default::default()
        })
        .unwrap();
    let (wake, ready) = std::sync::mpsc::channel();
    socket.SetWakeCallback(Arc::new(move || {
        let _ = wake.send(());
    }));
    let timeout = Duration::from_secs(5);
    listener.set_nonblocking(true).unwrap();
    let start = std::time::Instant::now();
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && start.elapsed() < timeout => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("missing handshake: {e}, {:?}", socket.Poll()),
        }
    };
    stream.set_read_timeout(Some(timeout)).unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with("GET /events HTTP/1.1\r\n"));
    assert!(head.contains("\r\nUser-Agent: loader-test\r\n"));
    assert!(head.contains("\r\nAccept-Language: fr-CA\r\n"));
    assert!(head.contains("\r\nCookie: channel=local\r\n"));
    stream
        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    ready.recv_timeout(timeout).unwrap();
    assert!(matches!(socket.Poll(), Some(WebSocketEvent::Failed(error)) if error.contains("403")));
}
