//! WebSocket messages and connection lifetime shared by host and native providers.
//! The caller chooses a transport. Each successful open owns one connection.
#![allow(non_snake_case, non_upper_case_globals)]

use std::io;
pub use url_loader::URLWakeCallback;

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
    Close {
        code: u16,
        reason: String,
    },
}

/// One network event (network::mojom::WebSocketHandshakeClient and
/// WebSocketClient messages).
#[derive(Clone, Debug)]
pub enum WebSocketEvent {
    /// OnConnectionEstablished: the selected subprotocol and extensions.
    Connected {
        protocol: String,
        extensions: String,
    },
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
    Closed {
        was_clean: bool,
        code: u16,
        reason: String,
    },
    /// OnFailChannel / a connection error: the message is for the console.
    Failed(String),
}

/// Message-level host service (services/network/websocket.cc). The provider
/// owns RFC 6455 framing and TLS. It must isolate guest connections from
/// any ambient credentials of the embedder.
pub trait WebSocketTransport: std::fmt::Debug + Send + Sync {
    fn connect(&self, request: WebSocketRequest) -> io::Result<Box<dyn WebSocketConnection>>;
}

pub trait WebSocketConnection: Send + Sync {
    fn Send(&self, message: WebSocketSend);
    fn Poll(&self) -> Option<WebSocketEvent>;
    fn HasEvent(&self) -> bool;
    fn SetWakeCallback(&self, callback: URLWakeCallback);
}

pub struct WebSocketChannel(Box<dyn WebSocketConnection>);
impl WebSocketChannel {
    /// Bind this channel to the connection returned by the selected service.
    pub fn connect(
        transport: &dyn WebSocketTransport,
        request: WebSocketRequest,
    ) -> io::Result<Self> {
        transport.connect(request).map(Self)
    }

    pub fn Send(&self, message: WebSocketSend) {
        self.0.Send(message)
    }
    pub fn Poll(&self) -> Option<WebSocketEvent> {
        self.0.Poll()
    }
    pub fn HasEvent(&self) -> bool {
        self.0.HasEvent()
    }
    pub fn SetWakeCallback(&self, callback: URLWakeCallback) {
        self.0.SetWakeCallback(callback)
    }
}
