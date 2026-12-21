//! The network side of a WebSocket (services/network/websocket.cc over
//! net/websockets at 6c1d401f): the opening handshake of RFC 6455 4.1
//! (websocket_basic_handshake_stream.cc: the request headers, the response
//! validation of ValidateUpgradeResponse / ValidateSubProtocol /
//! ValidateExtensions and the Sec-WebSocket-Accept check), then the framing
//! of websocket_basic_stream.cc and websocket_frame.cc (client masking,
//! fragment reassembly, control frames) and the closing handshake of
//! websocket_channel.cc (echoing a server close, the closing handshake
//! timeout, abnormal closure).
//!
//! The connection runs on the network executor; the renderer side drives a
//! [`WebSocketChannel`] handle: it posts the messages to send and polls the
//! network events, as WebSocketChannelImpl talks to the network service's
//! WebSocket over mojo. Each event is queued and the handle's wake callback
//! is called (on the network thread), as each mojo message arrives on the
//! renderer's networking task runner.
//!
//! Not translated: permessage-deflate (no extension is offered), proxies
//! (the connection is direct), HTTP/2 WebSockets (RFC 8441), the handshake's
//! HTTP authentication and redirects (any status but 101 fails), the
//! throttling of failed connections per IP (WebSocketEndpointLockManager).

use crate::http_transport::HTTPTransportOptions;
use base64::Engine;
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use url::Url;

use crate::URLWakeCallback;

/// The GUID RFC 6455 4.2.2 appends to Sec-WebSocket-Key.
const kWebSocketGuid: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The largest response head the handshake reads
/// (websocket_basic_handshake_stream.cc kMaxHeaderSize via
/// HttpStreamParser's limit).
const kMaxResponseHeaderBytes: usize = 256 * 1024;
/// websocket_channel.cc kClosingHandshakeTimeout.
const kClosingHandshakeTimeout: Duration = Duration::from_secs(60);
/// The largest message the channel reassembles (the renderer receives
/// messages through a data pipe; a larger message fails the channel
/// instead of exhausting memory).
const kMaxMessageBytes: usize = 256 * 1024 * 1024;

/// Close codes (net/websockets/websocket_errors.h).
pub const kWebSocketNormalClosure: u16 = 1000;
pub const kWebSocketErrorProtocolError: u16 = 1002;
pub const kWebSocketErrorNoStatusReceived: u16 = 1005;
pub const kWebSocketErrorAbnormalClosure: u16 = 1006;
pub const kWebSocketErrorInvalidFramePayloadData: u16 = 1007;
pub const kWebSocketErrorMessageTooBig: u16 = 1009;

/// The opening handshake request (network::mojom::WebSocketHandshakeRequest
/// with the WebSocket::Connect arguments).
#[derive(Clone, Debug, Default)]
pub struct WebSocketRequest {
    /// The ws: or wss: URL.
    pub url: String,
    /// The requested subprotocols, in order (Sec-WebSocket-Protocol).
    pub protocols: Vec<String>,
    /// The document's origin serialization (Origin).
    pub origin: String,
    /// The site for cookies (scheme, host); `None` treats the connection
    /// as cross-site for SameSite cookies.
    pub site_for_cookies: Option<(String, String)>,
}

/// One message to send (WebSocket::SendMessage / StartClosingHandshake).
#[derive(Clone, Debug)]
pub enum WebSocketSend {
    Text(String),
    Binary(Vec<u8>),
    /// A close frame; `kWebSocketErrorNoStatusReceived` sends no code.
    Close { code: u16, reason: String },
}

/// One network event (network::mojom::WebSocketHandshakeClient and
/// WebSocketClient messages).
#[derive(Clone, Debug)]
pub enum WebSocketEvent {
    /// OnConnectionEstablished: the selected subprotocol and extensions.
    Connected { protocol: String, extensions: String },
    /// OnDataFrame of a complete text message.
    TextMessage(String),
    /// OnDataFrame of a complete binary message.
    BinaryMessage(Vec<u8>),
    /// The bytes of sent messages written to the connection
    /// (DidConsumeBufferedAmount).
    BufferedAmountConsumed(u64),
    /// OnClosingHandshake: the server started the closing handshake.
    ClosingHandshake,
    /// OnDropChannel.
    Closed { was_clean: bool, code: u16, reason: String },
    /// OnFailChannel / a connection error: the message is for the console.
    Failed(String),
}

/// The events not yet polled and the wake of their consumer.
#[derive(Default)]
struct Shared {
    events: Mutex<VecDeque<WebSocketEvent>>,
    wake: Mutex<Option<URLWakeCallback>>,
}

impl Shared {
    fn Push(&self, event: WebSocketEvent) {
        self.events.lock().expect("websocket events").push_back(event);
        let wake = self.wake.lock().expect("websocket wake").clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// The renderer's handle of one WebSocket connection
/// (network::mojom::WebSocket plus its client receivers). Dropping it
/// abandons the connection (WebSocketChannelImpl::Disconnect).
pub struct WebSocketChannel {
    commands: mpsc::UnboundedSender<WebSocketSend>,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl WebSocketChannel {
    /// Queue `message` for the connection (WebSocket::SendMessage; a close
    /// is StartClosingHandshake).
    pub fn Send(&self, message: WebSocketSend) {
        let _ = self.commands.send(message);
    }
    /// The next network event, if any. Never waits.
    pub fn Poll(&self) -> Option<WebSocketEvent> {
        self.shared.events.lock().expect("websocket events").pop_front()
    }
    /// Whether an event waits for [`Self::Poll`].
    pub fn HasEvent(&self) -> bool {
        !self.shared.events.lock().expect("websocket events").is_empty()
    }
    /// The consumer's wake, called on the network thread for each event,
    /// and once right away when events already wait.
    pub fn SetWakeCallback(&self, callback: URLWakeCallback) {
        *self.shared.wake.lock().expect("websocket wake") = Some(callback.clone());
        if self.HasEvent() {
            callback();
        }
    }
}

impl Drop for WebSocketChannel {
    fn drop(&mut self) {
        *self.shared.wake.lock().expect("websocket wake") = None;
        self.task.abort();
    }
}

/// WebSocket::Connect over the network context of `options` (its user
/// agent, accept language, cookie store and connect timeout).
pub fn StartWebSocket(
    request: WebSocketRequest,
    options: &HTTPTransportOptions,
) -> io::Result<WebSocketChannel> {
    let executor = crate::http_transport::http_request::runtime()?;
    let (commands, receiver) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared::default());
    let task_shared = shared.clone();
    let options = options.clone();
    let task = executor.spawn(async move {
        Run(request, options, receiver, task_shared).await;
    });
    Ok(WebSocketChannel {
        commands,
        shared,
        task,
    })
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// base::RandBytes for the handshake key and the frame masks: each 64-bit
/// block is a freshly keyed SipHash (std's per-process random keys) of a
/// counter and the clock.
fn RandomBytes(out: &mut [u8]) {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    for chunk in out.chunks_mut(8) {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        hasher.write_u128(now);
        let block = hasher.finish().to_le_bytes();
        chunk.copy_from_slice(&block[..chunk.len()]);
    }
}

/// SHA-1 (FIPS 180-4), for Sec-WebSocket-Accept (base::SHA1HashString).
fn Sha1(message: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut data = message.to_vec();
    let bit_length = (message.len() as u64).wrapping_mul(8);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_length.to_be_bytes());
    for block in data.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut digest = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

/// ComputeSecWebSocketAccept (websocket_handshake_challenge.cc).
fn ComputeSecWebSocketAccept(key: &str) -> String {
    let digest = Sha1(format!("{key}{kWebSocketGuid}").as_bytes());
    base64::engine::general_purpose::STANDARD.encode(digest)
}

/// The http(s) URL whose cookies a ws(s) URL carries
/// (net::ChangeWebSocketSchemeToHttpScheme).
fn CookieURL(url: &Url) -> Option<Url> {
    let mut cookie_url = url.clone();
    let scheme = if url.scheme() == "wss" { "https" } else { "http" };
    // `set_scheme` refuses a switch between special schemes only when the
    // port or credentials make it invalid; ws/wss and http/https are all
    // special.
    cookie_url.set_scheme(scheme).ok()?;
    Some(cookie_url)
}

/// The response head of the opening handshake.
struct ResponseHead {
    status: u16,
    headers: Vec<(String, String)>,
}

impl ResponseHead {
    fn Values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn ParseResponseHead(head: &[u8]) -> Result<ResponseHead, String> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/") {
        return Err("Error during WebSocket handshake: Invalid status line".into());
    }
    let status = parts
        .next()
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "Error during WebSocket handshake: Invalid status line".to_string())?;
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err("Error during WebSocket handshake: Invalid header line".into());
        };
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    Ok(ResponseHead { status, headers })
}

/// The handshake's outcome: the stream, the bytes read past the response
/// head, the selected subprotocol and extensions.
struct Established {
    stream: Box<dyn Io>,
    leftover: Vec<u8>,
    protocol: String,
    extensions: String,
}

async fn Connect(url: &Url, options: &HTTPTransportOptions) -> Result<Box<dyn Io>, String> {
    let host = url
        .host_str()
        .ok_or_else(|| "Error in connection establishment: invalid host".to_string())?
        .to_owned();
    let port = url
        .port_or_known_default()
        .unwrap_or(if url.scheme() == "wss" { 443 } else { 80 });
    // An IPv6 literal's brackets are not part of the socket address host.
    let socket_host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
    let connect = tokio::net::TcpStream::connect((socket_host.as_str(), port));
    let tcp = if options.connect_timeout_ms > 0 {
        tokio::time::timeout(Duration::from_millis(options.connect_timeout_ms as u64), connect)
            .await
            .map_err(|_| "Error in connection establishment: net::ERR_TIMED_OUT".to_string())?
    } else {
        connect.await
    }
    .map_err(|error| format!("Error in connection establishment: {error}"))?;
    let _ = tcp.set_nodelay(true);
    if url.scheme() != "wss" {
        return Ok(Box::new(tcp));
    }
    let config = crate::http_transport::http_request::websocket_tls_config()
        .map_err(|error| format!("Error in connection establishment: {error}"))?;
    let name = rustls::pki_types::ServerName::try_from(socket_host)
        .map_err(|error| format!("Error in connection establishment: {error}"))?;
    let tls = tokio_rustls::TlsConnector::from(config)
        .connect(name, tcp)
        .await
        .map_err(|error| format!("Error in connection establishment: {error}"))?;
    Ok(Box::new(tls))
}

/// The opening handshake (WebSocketBasicHandshakeStream::SendRequest and
/// ReadResponseHeaders with ValidateResponse).
async fn Handshake(
    request: &WebSocketRequest,
    url: &Url,
    options: &HTTPTransportOptions,
) -> Result<Established, String> {
    let mut stream = Connect(url, options).await?;
    let mut key_bytes = [0u8; 16];
    RandomBytes(&mut key_bytes);
    let key = base64::engine::general_purpose::STANDARD.encode(key_bytes);
    let host = url.host_str().unwrap_or_default();
    let host_header = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let mut resource = url.path().to_owned();
    if resource.is_empty() {
        resource.push('/');
    }
    if let Some(query) = url.query() {
        resource.push('?');
        resource.push_str(query);
    }
    // websocket_basic_handshake_stream.cc AddVectorHeaders and the request
    // headers WebSocketChannelImpl / the network service add.
    let mut head = format!("GET {resource} HTTP/1.1\r\nHost: {host_header}\r\nConnection: Upgrade\r\nPragma: no-cache\r\nCache-Control: no-cache\r\n");
    if !options.user_agent.is_empty() {
        head.push_str(&format!("User-Agent: {}\r\n", options.user_agent));
    }
    head.push_str("Upgrade: websocket\r\n");
    if !request.origin.is_empty() {
        head.push_str(&format!("Origin: {}\r\n", request.origin));
    }
    head.push_str("Sec-WebSocket-Version: 13\r\n");
    if !options.accept_language.is_empty() {
        head.push_str(&format!("Accept-Language: {}\r\n", options.accept_language));
    }
    // URLRequestHttpJob's cookie header for the handshake request, against
    // the http(s) form of the URL.
    let cookie_url = CookieURL(url);
    let cookie_options = crate::cookies::CookieOptions::ForHTTP(match &request.site_for_cookies {
        Some((scheme, host)) => crate::cookies::ComputeSameSiteContext(
            cookie_url.as_ref().map_or(url.as_str(), Url::as_str),
            Some((scheme.as_str(), host.as_str())),
        ),
        None => crate::cookies::SameSiteCookieContext::CrossSite,
    });
    if let (Some(store), Some(cookie_url)) = (&options.cookie_store, &cookie_url) {
        let cookies = store.GetCookieListWithOptions(cookie_url, &cookie_options);
        if !cookies.is_empty() {
            let line = crate::cookies::CanonicalCookie::BuildCookieLine(&cookies);
            if !line.contains(['\r', '\n']) {
                head.push_str(&format!("Cookie: {line}\r\n"));
            }
        }
    }
    head.push_str(&format!("Sec-WebSocket-Key: {key}\r\n"));
    if !request.protocols.is_empty() {
        head.push_str(&format!("Sec-WebSocket-Protocol: {}\r\n", request.protocols.join(", ")));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|error| format!("Error in connection establishment: {error}"))?;

    // The response head.
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        if buffer.len() > kMaxResponseHeaderBytes {
            return Err("Error during WebSocket handshake: response headers too large".into());
        }
        let count = stream
            .read(&mut chunk)
            .await
            .map_err(|error| format!("Error during WebSocket handshake: {error}"))?;
        if count == 0 {
            return Err("Error during WebSocket handshake: net::ERR_EMPTY_RESPONSE".into());
        }
        buffer.extend_from_slice(&chunk[..count]);
    };
    let response = ParseResponseHead(&buffer[..end])?;
    let leftover = buffer[end + 4..].to_vec();

    // The handshake response's Set-Cookie lines
    // (URLRequestHttpJob::SaveCookiesAndNotifyHeadersComplete).
    if let (Some(store), Some(cookie_url)) = (&options.cookie_store, &cookie_url) {
        let server_time = response
            .Values("date")
            .next()
            .and_then(crate::cookies::ParseCookieExpirationTime);
        for line in response.Values("set-cookie") {
            if let Some(cookie) = crate::cookies::CanonicalCookie::Create(
                cookie_url,
                line,
                store.CurrentTime(),
                server_time,
                crate::cookies::CookieSourceType::HTTP,
            ) {
                store.SetCanonicalCookie(cookie, cookie_url, &cookie_options);
            }
        }
    }

    // ValidateUpgradeResponse (websocket_basic_handshake_stream.cc).
    if response.status != 101 {
        return Err(format!(
            "Error during WebSocket handshake: Unexpected response code: {}",
            response.status
        ));
    }
    let upgrade: Vec<&str> = response.Values("upgrade").collect();
    match upgrade.as_slice() {
        [] => return Err("Error during WebSocket handshake: 'Upgrade' header is missing".into()),
        [value] if value.eq_ignore_ascii_case("websocket") => {}
        [value] => {
            return Err(format!(
                "Error during WebSocket handshake: 'Upgrade' header value is not 'WebSocket': {value}"
            ))
        }
        _ => {
            return Err(
                "Error during WebSocket handshake: 'Upgrade' header must not appear more than once in a response"
                    .into(),
            )
        }
    }
    let connection: Vec<&str> = response.Values("connection").collect();
    if connection.is_empty() {
        return Err("Error during WebSocket handshake: 'Connection' header is missing".into());
    }
    if !connection
        .iter()
        .flat_map(|value| value.split(','))
        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
    {
        return Err(format!(
            "Error during WebSocket handshake: 'Connection' header value must contain 'Upgrade'"
        ));
    }
    let accept: Vec<&str> = response.Values("sec-websocket-accept").collect();
    match accept.as_slice() {
        [] => {
            return Err(
                "Error during WebSocket handshake: 'Sec-WebSocket-Accept' header is missing".into(),
            )
        }
        [value] if *value == ComputeSecWebSocketAccept(&key) => {}
        [_] => {
            return Err(
                "Error during WebSocket handshake: Incorrect 'Sec-WebSocket-Accept' header value"
                    .into(),
            )
        }
        _ => {
            return Err(
                "Error during WebSocket handshake: 'Sec-WebSocket-Accept' header must not appear more than once in a response"
                    .into(),
            )
        }
    }
    // ValidateSubProtocol.
    let protocols: Vec<&str> = response.Values("sec-websocket-protocol").collect();
    let protocol = match protocols.as_slice() {
        [] if request.protocols.is_empty() => String::new(),
        [] => {
            return Err(
                "Error during WebSocket handshake: Sent non-empty 'Sec-WebSocket-Protocol' header but no response was received"
                    .into(),
            )
        }
        [value] if request.protocols.iter().any(|requested| requested.as_str() == *value) => {
            (*value).to_owned()
        }
        [value] if request.protocols.is_empty() => {
            return Err(format!(
                "Error during WebSocket handshake: Response must not include 'Sec-WebSocket-Protocol' header if not present in request: {value}"
            ))
        }
        [value] => {
            return Err(format!(
                "Error during WebSocket handshake: 'Sec-WebSocket-Protocol' header value '{value}' in response does not match any of sent values"
            ))
        }
        _ => {
            return Err(
                "Error during WebSocket handshake: 'Sec-WebSocket-Protocol' header must not appear more than once in a response"
                    .into(),
            )
        }
    };
    // ValidateExtensions: no extension was offered, so none may be
    // accepted.
    if let Some(extension) = response
        .Values("sec-websocket-extensions")
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .find(|value| !value.is_empty())
    {
        let name = extension.split(';').next().unwrap_or_default().trim();
        return Err(format!(
            "Error during WebSocket handshake: Found an unsupported extension '{name}' in 'Sec-WebSocket-Extensions' header"
        ));
    }
    Ok(Established {
        stream,
        leftover,
        protocol,
        extensions: String::new(),
    })
}

/// One client frame (WebSocketFrameHeader with a masked payload,
/// websocket_frame.cc WriteWebSocketFrameHeader / MaskWebSocketFramePayload).
fn EncodeFrame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | opcode);
    let length = payload.len();
    if length < 126 {
        out.push(0x80 | length as u8);
    } else if length <= 0xFFFF {
        out.push(0x80 | 126);
        out.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(length as u64).to_be_bytes());
    }
    let mut mask = [0u8; 4];
    RandomBytes(&mut mask);
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, byte)| byte ^ mask[i % 4]));
    out
}

/// The payload of a close frame (WebSocketChannel::SendClose): no code
/// for kWebSocketErrorNoStatusReceived.
fn ClosePayload(code: u16, reason: &str) -> Vec<u8> {
    if code == kWebSocketErrorNoStatusReceived {
        return Vec::new();
    }
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend_from_slice(reason.as_bytes());
    payload
}

/// One server frame.
struct Frame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

/// WebSocketFrameParser::Decode of the next frame in `input`: `Ok(None)`
/// until the whole frame arrived; `Err` is a protocol error message.
fn DecodeFrame(input: &[u8]) -> Result<Option<(Frame, usize)>, String> {
    if input.len() < 2 {
        return Ok(None);
    }
    let fin = input[0] & 0x80 != 0;
    let reserved = input[0] & 0x70;
    let opcode = input[0] & 0x0F;
    let masked = input[1] & 0x80 != 0;
    let mut length = u64::from(input[1] & 0x7F);
    let mut offset = 2;
    if length == 126 {
        if input.len() < 4 {
            return Ok(None);
        }
        length = u64::from(u16::from_be_bytes([input[2], input[3]]));
        offset = 4;
    } else if length == 127 {
        if input.len() < 10 {
            return Ok(None);
        }
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&input[2..10]);
        length = u64::from_be_bytes(bytes);
        if length >> 63 != 0 {
            return Err("The most significant bit of a 64-bit length field must be 0".into());
        }
        offset = 10;
    }
    if reserved != 0 {
        return Err(format!(
            "One or more reserved bits are on: reserved1 = {}, reserved2 = {}, reserved3 = {}",
            (reserved >> 6) & 1,
            (reserved >> 5) & 1,
            (reserved >> 4) & 1
        ));
    }
    if masked {
        // WebSocketChannel::HandleFrame: a server must not mask.
        return Err("A server must not mask any frames that it sends to the client.".into());
    }
    if !matches!(opcode, 0x0 | 0x1 | 0x2 | 0x8 | 0x9 | 0xA) {
        return Err(format!("Unrecognized frame opcode: {opcode}"));
    }
    if opcode & 0x8 != 0 && (!fin || length > 125) {
        return Err(if !fin {
            "Received fragmented control frame: opcode = ".to_string() + &opcode.to_string()
        } else {
            "Received a control frame which is too long".to_string()
        });
    }
    if length > kMaxMessageBytes as u64 {
        return Err("A message exceeded the maximum message size".into());
    }
    let end = offset + length as usize;
    if input.len() < end {
        return Ok(None);
    }
    Ok(Some((
        Frame {
            fin,
            opcode,
            payload: input[offset..end].to_vec(),
        },
        end,
    )))
}

/// Whether a received close code is valid (websocket_channel.cc
/// IsStrictlyValidCloseStatus).
fn IsValidCloseCode(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

/// What one received frame asks of the connection.
enum FrameAction {
    Continue,
    /// Fail the channel (a protocol error): send a close with this code,
    /// then report the failure.
    Fail(u16, String),
    /// The closing handshake finished (or the server started it): drop the
    /// channel cleanly with this code and reason.
    Closed(u16, String),
}

/// The open connection's state (WebSocketChannel with its
/// WebSocketBasicStream).
struct Connection {
    shared: Arc<Shared>,
    /// The opcode of the message being reassembled, and its bytes.
    message_opcode: Option<u8>,
    message: Vec<u8>,
    close_sent: bool,
}

impl Connection {
    /// WebSocketChannel::HandleFrame. Writes the replies a frame needs
    /// (pong, the close echo) to `writer`.
    async fn HandleFrame<W: AsyncWrite + Unpin>(&mut self, frame: Frame, writer: &mut W) -> FrameAction {
        match frame.opcode {
            0x9 => {
                // Ping: answer with a Pong carrying the same payload.
                let _ = writer.write_all(&EncodeFrame(0xA, &frame.payload)).await;
                FrameAction::Continue
            }
            0xA => FrameAction::Continue,
            0x8 => {
                // HandleCloseFrame / ParseClose.
                let (code, reason) = match frame.payload.len() {
                    0 => (kWebSocketErrorNoStatusReceived, String::new()),
                    1 => {
                        return FrameAction::Fail(
                            kWebSocketErrorProtocolError,
                            "Received a broken close frame containing an invalid size body.".into(),
                        )
                    }
                    _ => {
                        let code = u16::from_be_bytes([frame.payload[0], frame.payload[1]]);
                        if !IsValidCloseCode(code) {
                            return FrameAction::Fail(
                                kWebSocketErrorProtocolError,
                                "Received a broken close frame containing an invalid close code.".into(),
                            );
                        }
                        match String::from_utf8(frame.payload[2..].to_vec()) {
                            Ok(reason) => (code, reason),
                            Err(_) => {
                                return FrameAction::Fail(
                                    kWebSocketErrorProtocolError,
                                    "Received a broken close frame containing invalid UTF-8.".into(),
                                )
                            }
                        }
                    }
                };
                if !self.close_sent {
                    // The server started the closing handshake: tell the
                    // client, then echo the close (RespondToClosingHandshake).
                    self.shared.Push(WebSocketEvent::ClosingHandshake);
                    let echo_code = if code == kWebSocketErrorNoStatusReceived {
                        kWebSocketErrorNoStatusReceived
                    } else {
                        code
                    };
                    let _ = writer
                        .write_all(&EncodeFrame(0x8, &ClosePayload(echo_code, "")))
                        .await;
                    self.close_sent = true;
                }
                FrameAction::Closed(code, reason)
            }
            opcode => {
                // Data frames (HandleDataFrame).
                if opcode == 0x0 {
                    if self.message_opcode.is_none() {
                        return FrameAction::Fail(
                            kWebSocketErrorProtocolError,
                            "Received unexpected continuation frame.".into(),
                        );
                    }
                } else {
                    if self.message_opcode.is_some() {
                        return FrameAction::Fail(
                            kWebSocketErrorProtocolError,
                            "Received start of new message but previous message is unfinished."
                                .into(),
                        );
                    }
                    self.message_opcode = Some(opcode);
                }
                if self.message.len() + frame.payload.len() > kMaxMessageBytes {
                    return FrameAction::Fail(
                        kWebSocketErrorMessageTooBig,
                        "A message exceeded the maximum message size".into(),
                    );
                }
                self.message.extend_from_slice(&frame.payload);
                if !frame.fin {
                    return FrameAction::Continue;
                }
                let opcode = self.message_opcode.take().unwrap_or(0x2);
                let message = std::mem::take(&mut self.message);
                // Data after the close frame was sent is discarded.
                if self.close_sent {
                    return FrameAction::Continue;
                }
                if opcode == 0x1 {
                    match String::from_utf8(message) {
                        Ok(text) => self.shared.Push(WebSocketEvent::TextMessage(text)),
                        Err(_) => {
                            return FrameAction::Fail(
                                kWebSocketErrorInvalidFramePayloadData,
                                "Could not decode a text frame as UTF-8.".into(),
                            )
                        }
                    }
                } else {
                    self.shared.Push(WebSocketEvent::BinaryMessage(message));
                }
                FrameAction::Continue
            }
        }
    }
}

/// The connection's task: the handshake, then the frame loop until the
/// channel is dropped.
async fn Run(
    request: WebSocketRequest,
    options: HTTPTransportOptions,
    mut commands: mpsc::UnboundedReceiver<WebSocketSend>,
    shared: Arc<Shared>,
) {
    let url = match Url::parse(&request.url) {
        Ok(url) if matches!(url.scheme(), "ws" | "wss") => url,
        _ => {
            shared.Push(WebSocketEvent::Failed("Invalid WebSocket URL".into()));
            return;
        }
    };
    let established = match Handshake(&request, &url, &options).await {
        Ok(established) => established,
        Err(message) => {
            shared.Push(WebSocketEvent::Failed(message));
            return;
        }
    };
    shared.Push(WebSocketEvent::Connected {
        protocol: established.protocol,
        extensions: established.extensions,
    });
    let (mut reader, mut writer) = tokio::io::split(established.stream);
    let mut input = established.leftover;
    let mut connection = Connection {
        shared: shared.clone(),
        message_opcode: None,
        message: Vec::new(),
        close_sent: false,
    };
    let mut closing_deadline: Option<tokio::time::Instant> = None;
    let mut chunk = vec![0u8; 16 * 1024];
    let mut commands_open = true;
    loop {
        // Frames already buffered (the handshake's leftover included).
        loop {
            match DecodeFrame(&input) {
                Ok(None) => break,
                Ok(Some((frame, consumed))) => {
                    input.drain(..consumed);
                    match connection.HandleFrame(frame, &mut writer).await {
                        FrameAction::Continue => {}
                        FrameAction::Fail(code, message) => {
                            let _ = writer.write_all(&EncodeFrame(0x8, &ClosePayload(code, ""))).await;
                            let _ = writer.shutdown().await;
                            shared.Push(WebSocketEvent::Failed(message));
                            return;
                        }
                        FrameAction::Closed(code, reason) => {
                            let _ = writer.shutdown().await;
                            shared.Push(WebSocketEvent::Closed {
                                was_clean: true,
                                code,
                                reason,
                            });
                            return;
                        }
                    }
                }
                Err(message) => {
                    let _ = writer
                        .write_all(&EncodeFrame(0x8, &ClosePayload(kWebSocketErrorProtocolError, "")))
                        .await;
                    let _ = writer.shutdown().await;
                    shared.Push(WebSocketEvent::Failed(message));
                    return;
                }
            }
        }
        let deadline = closing_deadline;
        let closing_timeout = async move {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            read = reader.read(&mut chunk) => {
                match read {
                    Ok(0) | Err(_) => {
                        // The connection closed without a closing
                        // handshake: abnormal closure.
                        shared.Push(WebSocketEvent::Closed {
                            was_clean: false,
                            code: kWebSocketErrorAbnormalClosure,
                            reason: String::new(),
                        });
                        return;
                    }
                    Ok(count) => input.extend_from_slice(&chunk[..count]),
                }
            }
            command = commands.recv(), if commands_open => {
                let Some(command) = command else {
                    commands_open = false;
                    continue;
                };
                if connection.close_sent {
                    continue;
                }
                let (frame, consumed) = match command {
                    WebSocketSend::Text(text) => {
                        let length = text.len() as u64;
                        (EncodeFrame(0x1, text.as_bytes()), length)
                    }
                    WebSocketSend::Binary(bytes) => {
                        let length = bytes.len() as u64;
                        (EncodeFrame(0x2, &bytes), length)
                    }
                    WebSocketSend::Close { code, reason } => {
                        connection.close_sent = true;
                        closing_deadline = Some(tokio::time::Instant::now() + kClosingHandshakeTimeout);
                        (EncodeFrame(0x8, &ClosePayload(code, &reason)), 0)
                    }
                };
                if writer.write_all(&frame).await.is_err() {
                    shared.Push(WebSocketEvent::Closed {
                        was_clean: false,
                        code: kWebSocketErrorAbnormalClosure,
                        reason: String::new(),
                    });
                    return;
                }
                if consumed > 0 {
                    shared.Push(WebSocketEvent::BufferedAmountConsumed(consumed));
                }
            }
            _ = closing_timeout => {
                // CloseTimeout: the server never answered the close.
                let _ = writer.shutdown().await;
                shared.Push(WebSocketEvent::Closed {
                    was_clean: false,
                    code: kWebSocketErrorAbnormalClosure,
                    reason: String::new(),
                });
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_key_matches_rfc6455_example() {
        // RFC 6455 1.3.
        assert_eq!(
            ComputeSecWebSocketAccept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn decodes_unmasked_text_frame() {
        let (frame, consumed) = DecodeFrame(&[0x81, 0x05, b'H', b'e', b'l', b'l', b'o'])
            .unwrap()
            .unwrap();
        assert!(frame.fin);
        assert_eq!(frame.opcode, 1);
        assert_eq!(frame.payload, b"Hello");
        assert_eq!(consumed, 7);
    }
}
