//! Desktop transport for the window's local CDP channels.
use browser_app::{CdpEndpoint, CdpEvent, CdpTarget};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc, Arc,
};
use std::time::Duration;

const MAX_HEADER: usize = 16 * 1024;
const MAX_CLIENTS: usize = 8;

struct Server {
    cdp: CdpEndpoint,
    port: u16,
}
pub fn serve(
    port: u16,
    cdp: CdpEndpoint,
    initialize: platform::ThreadInitializer,
) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).or_else(|e| {
        if e.kind() == io::ErrorKind::AddrInUse {
            TcpListener::bind(("127.0.0.1", 0))
        } else {
            Err(e)
        }
    })?;
    let port = listener.local_addr()?.port();
    let server = Arc::new(Server { port, cdp });
    let thread_start = move || initialize();
    let clients = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("cdp-listener".into())
        .spawn(move || {
            thread_start();
            for connection in listener.incoming() {
                let Ok(mut stream) = connection else {
                    continue;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                if clients.fetch_add(1, Ordering::Relaxed) >= MAX_CLIENTS {
                    clients.fetch_sub(1, Ordering::Relaxed);
                    let _ = respond(
                        &mut stream,
                        "503 Service Unavailable",
                        "application/json",
                        br#"{"error":"Too many connections"}"#,
                    );
                    continue;
                }
                let guard = ClientGuard(clients.clone());
                let server = server.clone();
                let thread_start = thread_start.clone();
                let _ = std::thread::Builder::new()
                    .name("devtools-request".into())
                    .spawn(move || {
                        thread_start();
                        let _guard = guard;
                        handle_connection(&mut stream, &server);
                    });
            }
        })?;
    println!("devtools-url\thttp://127.0.0.1:{port}/");
    Ok(())
}

struct ClientGuard(Arc<AtomicUsize>);
impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
}

fn read_request(reader: &mut impl Read) -> Result<Request, String> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        let count = reader.read(&mut chunk).map_err(|e| e.to_string())?;
        if count == 0 {
            return Err("Incomplete request headers".into());
        }
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            if index + 4 > MAX_HEADER {
                return Err("Request headers too large".into());
            }
            break index + 4;
        }
        if bytes.len() >= MAX_HEADER {
            return Err("Request headers too large".into());
        }
    };
    let text = std::str::from_utf8(&bytes[..header_end]).map_err(|_| "Invalid request headers")?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_ascii_whitespace();
    let method = first.next().ok_or("Missing HTTP method")?.to_owned();
    let path = first.next().ok_or("Missing request path")?.to_owned();
    let version = first.next().ok_or("Missing HTTP version")?;
    if first.next().is_some() || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
        return Err("Invalid request line".into());
    }
    let mut headers = BTreeMap::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let (name, value) = line.split_once(':').ok_or("Invalid HTTP header")?;
        let name = name.to_ascii_lowercase();
        if name.is_empty()
            || name
                .bytes()
                .any(|b| !b.is_ascii_alphanumeric() && b != b'-')
        {
            return Err("Invalid HTTP header name".into());
        }
        if headers.insert(name, value.trim().to_owned()).is_some() {
            return Err("Duplicate HTTP header".into());
        }
    }
    if headers.contains_key("transfer-encoding")
        || headers
            .get("content-length")
            .is_some_and(|length| length != "0")
        || bytes.len() != header_end
    {
        return Err("Only discovery and WebSocket handshakes are supported".into());
    }
    Ok(Request {
        method,
        path,
        headers,
    })
}

fn local_host(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn handle_connection(stream: &mut TcpStream, server: &Server) {
    let port = server.port;
    let request = match read_request(stream) {
        Ok(request) => request,
        Err(error) => {
            let _ = respond_json(stream, "400 Bad Request", json!({"error":error}));
            return;
        }
    };
    if !request
        .headers
        .get("host")
        .is_some_and(|host| local_host(host, port))
    {
        let _ = respond_json(
            stream,
            "403 Forbidden",
            json!({"error":"Local Host header required"}),
        );
        return;
    }
    if request.method == "GET" {
        let Ok(page) = server.cdp.active_target() else {
            return;
        };
        let base = format!("ws://127.0.0.1:{port}/devtools");
        match request.path.as_str() {
            "/json/list" | "/json" => {
                let _ = respond_json(
                    stream,
                    "200 OK",
                    json!([{"id":page.id.to_string(),"type":"page","url":page.url,"title":page.title,"webSocketDebuggerUrl":format!("{base}/page/{}",page.id)}]),
                );
            }
            "/json/version" => {
                let _ = respond_json(
                    stream,
                    "200 OK",
                    json!({"Browser":"Rechrom","Protocol-Version":"1.3","webSocketDebuggerUrl":format!("{base}/browser")}),
                );
            }
            "/devtools/browser" => {
                let _ = websocket(stream, &request, server, CdpTarget::Browser);
            }
            path if path == format!("/devtools/page/{}", page.id) => {
                let _ = websocket(stream, &request, server, CdpTarget::Id(page.id));
            }
            _ => {
                let _ = respond_json(stream, "404 Not Found", json!({"error":"Not found"}));
            }
        }
        return;
    }
    let _ = respond_json(
        stream,
        "405 Method Not Allowed",
        json!({"error":"GET required"}),
    );
}

fn respond_json(stream: &mut TcpStream, status: &str, value: Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(&value).map_err(io::Error::other)?;
    respond(stream, status, "application/json; charset=utf-8", &bytes)
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\n\r\n", body.len())?;
    stream.write_all(body)
}

// DevToolsHttpHandler (Chromium 6c1d401, devtools_http_handler.cc:365-380).
// A WebSocket owns exactly one local attachment. Never expose an unverified
// browser Origin to this privileged endpoint.
fn websocket(
    stream: &mut TcpStream,
    request: &Request,
    server: &Server,
    target: CdpTarget,
) -> io::Result<()> {
    use tungstenite::{
        protocol::{Role, WebSocketConfig},
        Message, WebSocket,
    };
    let header = |key: &str| request.headers.get(key).map(String::as_str).unwrap_or("");
    let key = header("sec-websocket-key");
    let origin = header("origin");
    if !origin.is_empty()
        && !origin
            .strip_prefix("http://")
            .is_some_and(|host| local_host(host, server.port))
        && origin != "devtools://devtools"
    {
        return respond_json(stream, "403 Forbidden", json!({"error":"Untrusted Origin"}));
    }
    if !header("upgrade").eq_ignore_ascii_case("websocket")
        || !header("connection")
            .split(',')
            .any(|h| h.trim().eq_ignore_ascii_case("upgrade"))
        || header("sec-websocket-version") != "13"
        || key.len() != 24
    {
        return respond_json(
            stream,
            "400 Bad Request",
            json!({"error":"Invalid WebSocket handshake"}),
        );
    }
    let (tx, rx) = mpsc::sync_channel(8);
    let Ok(channel) = server.cdp.get_cdp(target, move |event| {
        if let CdpEvent::Message(message) = event {
            let _ = tx.send(message);
        }
    }) else {
        return respond_json(stream, "404 Not Found", json!({"error":"Unknown target"}));
    };
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    write!(stream,"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_millis(10)))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(1024 * 1024))
        .max_frame_size(Some(1024 * 1024));
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, Some(config));
    loop {
        loop {
            match rx.try_recv() {
                Ok(message) => socket
                    .send(Message::Text(message.into()))
                    .map_err(io::Error::other)?,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        match socket.read() {
            Ok(Message::Text(message)) => {
                if channel.send(message.to_string()).is_err() {
                    break;
                }
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            _ => break,
        }
    }
    let _ = socket.close(None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_headers_are_bounded_and_unambiguous() {
        let mut request = &b"GET /json/list HTTP/1.1\r\nHost: localhost:9000\r\n\r\n"[..];
        assert_eq!(read_request(&mut request).unwrap().path, "/json/list");
        let oversized = vec![b'x'; MAX_HEADER + 1];
        assert!(read_request(&mut oversized.as_slice()).is_err());
        let mut ambiguous = &b"GET /json HTTP/1.1\r\nHost: a\r\nhost: b\r\n\r\n"[..];
        assert!(read_request(&mut ambiguous).is_err());
        let mut chunked = &b"GET /json HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"[..];
        assert!(read_request(&mut chunked).is_err());
    }
    #[test]
    fn local_control_is_exact() {
        assert!(local_host("127.0.0.1:9000", 9000));
        assert!(!local_host("localhost.evil:9000", 9000));
        assert!(!local_host("localhost:9001", 9000));
    }
}
