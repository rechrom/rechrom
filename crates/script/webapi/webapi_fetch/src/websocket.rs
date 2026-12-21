//! WebSocket (Blink modules/websockets/dom_websocket.cc, websocket_common.cc
//! and the renderer half of websocket_channel_impl.cc at 6c1d401f) and
//! CloseEvent (close_event.h).
//!
//! [`DOMWebSocket`] keeps WebSocketCommon's state, the buffered amounts and
//! the selected subprotocol / extensions; its channel is the network
//! service's connection (`loader::network::websocket`), driven through the
//! context's [`NetworkChannelHost`]. Every network message reaches it as a
//! networking task ([`NetworkChannelClient::RunTask`]), whose events the
//! context dispatches: DidConnect's `open`, DidReceiveTextMessage /
//! DidReceiveBinaryMessage's `message`, DidError's `error`, DidClose's
//! `close`. A failure (WebSocketChannelImpl::Fail, including close() while
//! connecting) posts TearDownFailedConnection as its own task.
//!
//! The same native serves the Window (generated `WebSocketImpl` over
//! [`WebSocketBinding`]) and a dedicated worker (`workers::
//! worker_global_scope`'s `__workerNetwork` natives).
//!
//! Not translated: the BFCache freeze / unpause of the event queue
//! (ContextLifecycleStateChanged), WebSocketInit (the runtime-disabled
//! option bag), Content-Security-Policy connect-src, upgrade-insecure-
//! requests, the handshake throttle and DevTools probes.

use crate::idl::{BinaryType, CloseEventImpl, WebSocketImpl};
use crate::network_channels::{
    ChannelContext, ChannelEvent, ChannelMessageData, IsLocalhost, IsPortAllowedForScheme,
    NetworkChannelClient, NetworkChannelHost,
};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::events::{
    Event, EventClock, EventInit as NativeEventInit, EventInterface, EventRef, EventTarget,
};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use loader::network::websocket::{
    WebSocketChannel, WebSocketEvent, WebSocketRequest, WebSocketSend,
};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use webapi_bindings::idl::{DOMString, IDLBufferSource, IDLException, IDLOperation, IDLResult};

// WebSocketCommon::State.
pub const CONNECTING: u16 = 0;
pub const OPEN: u16 = 1;
pub const CLOSING: u16 = 2;
pub const CLOSED: u16 = 3;

/// WebSocketChannel::kCloseEventCodeNoStatusRcvd /
/// kCloseEventCodeAbnormalClosure.
const kCloseEventCodeNoStatusRcvd: u16 = 1005;
const kCloseEventCodeAbnormalClosure: u16 = 1006;
/// WebSocketCommon::kMaxReasonSizeInBytes.
const kMaxReasonSizeInBytes: usize = 123;

/// V8BinaryType.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebSocketBinaryType {
    Blob,
    ArrayBuffer,
}

/// IsValidSubprotocolCharacter (websocket_common.cc): a token character of
/// RFC 2616 (0x21-0x7E without the separators).
fn IsValidSubprotocolCharacter(character: char) -> bool {
    const SEPARATORS: &str = "()<>@,;:\\\"/[]?={}";
    ('\u{21}'..='\u{7e}').contains(&character) && !SEPARATORS.contains(character)
}

/// WebSocketCommon::IsValidSubprotocolString.
fn IsValidSubprotocolString(protocol: &str) -> bool {
    !protocol.is_empty() && protocol.chars().all(IsValidSubprotocolCharacter)
}

/// WebSocketCommon::EncodeSubprotocolString: non-printable characters as
/// \uXXXX.
fn EncodeSubprotocolString(protocol: &str) -> String {
    let mut out = String::new();
    for unit in protocol.encode_utf16() {
        if (0x20..0x7f).contains(&unit) && unit != u16::from(b'\\') {
            out.push(char::from(unit as u8));
        } else if unit == u16::from(b'\\') {
            out.push_str("\\\\");
        } else {
            out.push_str(&format!("\\u{unit:04X}"));
        }
    }
    out
}

/// The protocols argument (DOMString or sequence<DOMString>) as the
/// generated union conversion delivers it.
pub fn ProtocolsFromValue(value: Option<&HostValue>) -> Vec<String> {
    fn Text(value: &HostValue) -> String {
        match value {
            HostValue::String(text) => text.clone(),
            HostValue::String16(units) => String::from_utf16_lossy(units),
            HostValue::Number(number) => {
                if number.fract() == 0.0 && number.is_finite() {
                    format!("{}", *number as i64)
                } else {
                    number.to_string()
                }
            }
            HostValue::Boolean(flag) => flag.to_string(),
            HostValue::Null(_) => "null".into(),
            HostValue::Undefined(_) => "undefined".into(),
            _ => "[object Object]".into(),
        }
    }
    match value {
        None | Some(HostValue::Undefined(_)) => Vec::new(),
        Some(HostValue::Array(items)) => items.iter().map(Text).collect(),
        Some(value) => vec![Text(value)],
    }
}

/// DOMWebSocket (dom_websocket.h) with its WebSocketCommon.
pub struct DOMWebSocket {
    self_: Weak<Self>,
    /// The Window's EventTarget of the wrapper (none in a worker).
    target: Option<Rc<EventTarget>>,
    state: Cell<u16>,
    /// WebSocketCommon::url_.
    url: String,
    /// origin_: SecurityOrigin::Create(url_), the MessageEvents' origin.
    origin: String,
    subprotocol: RefCell<String>,
    extensions: RefCell<String>,
    binary_type: Cell<WebSocketBinaryType>,
    buffered_amount: Cell<u64>,
    consumed_buffered_amount: Cell<u64>,
    buffered_amount_after_close: Cell<u64>,
    /// channel_: the network connection, while the channel lives.
    channel: RefCell<Option<WebSocketChannel>>,
    /// The channel's id on the context's networking task source (0: none).
    channel_id: Cell<u64>,
    /// A WebSocketChannelImpl::Fail posted TearDownFailedConnection.
    tear_down_posted: Cell<bool>,
}

impl ScriptNativeObject for DOMWebSocket {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "WebSocket"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        self.target.clone()
    }
}

impl DOMWebSocket {
    /// DOMWebSocket::Create + Connect (dom_websocket.cc:206-349) with
    /// WebSocketCommon::Connect: validate the URL and the protocols, then
    /// open the channel. `Err` is the exception the constructor throws.
    pub fn Create(
        host: &dyn NetworkChannelHost,
        target: Option<Rc<EventTarget>>,
        context: &ChannelContext,
        url: &str,
        protocols: Vec<String>,
    ) -> IDLResult<Rc<Self>> {
        // WebSocketCommon::Connect: url_ = CompleteURL(url).
        let Ok(mut parsed) = context.url.join(url) else {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("The URL '{url}' is invalid."),
            ));
        };
        // A http(s) URL is upgraded to ws(s).
        let scheme = match parsed.scheme() {
            "http" => Some("ws"),
            "https" => Some("wss"),
            _ => None,
        };
        if let Some(scheme) = scheme {
            let _ = parsed.set_scheme(scheme);
        }
        if !matches!(parsed.scheme(), "ws" | "wss") {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!(
                    "The URL's scheme must be either 'http', 'https', 'ws', or 'wss'. '{}' is not allowed.",
                    parsed.scheme()
                ),
            ));
        }
        if let Some(fragment) = parsed.fragment() {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!(
                    "The URL contains a fragment identifier ('{fragment}'). Fragment identifiers are not allowed in WebSocket URLs."
                ),
            ));
        }
        if !IsPortAllowedForScheme(parsed.port()) {
            return Err(IDLException::DOM(
                "SecurityError",
                format!(
                    "The port {} is not allowed.",
                    parsed.port().map_or_else(String::new, |port| port.to_string())
                ),
            ));
        }
        // The protocols: each a token, none repeated.
        for (index, protocol) in protocols.iter().enumerate() {
            if !IsValidSubprotocolString(protocol) {
                return Err(IDLException::DOM(
                    "SyntaxError",
                    format!(
                        "The subprotocol '{}' is invalid.",
                        EncodeSubprotocolString(protocol)
                    ),
                ));
            }
            if protocols[..index].contains(protocol) {
                return Err(IDLException::DOM(
                    "SyntaxError",
                    format!("The subprotocol '{protocol}' is duplicated."),
                ));
            }
        }
        // WebSocketChannelImpl::Connect: BaseFetchContext::
        // ShouldBlockWebSocketByMixedContentCheck (MixedContentChecker::
        // IsWebSocketAllowed): a ws: connection from a secure context is
        // blocked, unless its host is localhost.
        if context.secure
            && parsed.scheme() == "ws"
            && !parsed.host_str().is_some_and(IsLocalhost)
        {
            return Err(IDLException::DOM(
                "SecurityError",
                "An insecure WebSocket connection may not be initiated from a page loaded over HTTPS.",
            ));
        }
        let url_string = parsed.as_str().to_owned();
        let socket = Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            target,
            state: Cell::new(CONNECTING),
            origin: parsed.origin().ascii_serialization(),
            url: url_string.clone(),
            subprotocol: RefCell::new(String::new()),
            extensions: RefCell::new(String::new()),
            binary_type: Cell::new(WebSocketBinaryType::Blob),
            buffered_amount: Cell::new(0),
            consumed_buffered_amount: Cell::new(0),
            buffered_amount_after_close: Cell::new(0),
            channel: RefCell::new(None),
            channel_id: Cell::new(0),
            tear_down_posted: Cell::new(false),
        });
        let client: Weak<dyn NetworkChannelClient> = socket.self_.clone();
        let (id, wake) = host.RegisterChannel(client);
        socket.channel_id.set(id);
        let request = WebSocketRequest {
            url: url_string,
            protocols,
            origin: context.origin.clone(),
            site_for_cookies: context.SiteForCookies(),
        };
        match host.StartWebSocket(request) {
            Ok(channel) => {
                channel.SetWakeCallback(wake);
                *socket.channel.borrow_mut() = Some(channel);
            }
            // The network context refused the connection: it fails as the
            // network service's connection error would.
            Err(_) => socket.Fail(host),
        }
        Ok(socket)
    }

    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn readyState(&self) -> u16 {
        self.state.get()
    }
    /// DOMWebSocket::bufferedAmount (dom_websocket.cc:507-511).
    pub fn bufferedAmount(&self) -> u64 {
        self.buffered_amount_after_close.get() + self.buffered_amount.get()
    }
    pub fn protocol(&self) -> String {
        self.subprotocol.borrow().clone()
    }
    pub fn extensions(&self) -> String {
        self.extensions.borrow().clone()
    }
    pub fn binaryType(&self) -> WebSocketBinaryType {
        self.binary_type.get()
    }
    pub fn setBinaryType(&self, binary_type: WebSocketBinaryType) {
        self.binary_type.set(binary_type);
    }

    /// WebSocketChannelImpl::Fail: TearDownFailedConnection is posted as a
    /// networking task.
    fn Fail(&self, host: &dyn NetworkChannelHost) {
        if self.tear_down_posted.replace(true) {
            return;
        }
        host.PostChannelTask(self.channel_id.get());
    }

    /// DOMWebSocket::send's shared steps (dom_websocket.cc:390-477) for a
    /// message of `length` bytes.
    fn Send(&self, message: WebSocketSend, length: u64) -> IDLResult<()> {
        match self.state.get() {
            CONNECTING => {
                return Err(IDLException::DOM("InvalidStateError", "Still in CONNECTING state."))
            }
            // No exception once the connection was established and then
            // closed (UpdateBufferedAmountAfterClose).
            CLOSING | CLOSED => {
                self.buffered_amount_after_close
                    .set(self.buffered_amount_after_close.get() + length);
                return Ok(());
            }
            _ => {}
        }
        self.buffered_amount.set(self.buffered_amount.get() + length);
        if let Some(channel) = &*self.channel.borrow() {
            channel.Send(message);
        }
        Ok(())
    }
    pub fn SendText(&self, message: &str) -> IDLResult<()> {
        self.Send(WebSocketSend::Text(message.to_owned()), message.len() as u64)
    }
    pub fn SendBinary(&self, bytes: &[u8]) -> IDLResult<()> {
        self.Send(WebSocketSend::Binary(bytes.to_vec()), bytes.len() as u64)
    }

    /// DOMWebSocket::close -> WebSocketCommon::CloseInternal.
    pub fn close(
        &self,
        host: &dyn NetworkChannelHost,
        code: Option<u16>,
        reason: &str,
    ) -> IDLResult<()> {
        if let Some(code) = code {
            if !(code == 1000 || (3000..=4999).contains(&code)) {
                return Err(IDLException::DOM(
                    "InvalidAccessError",
                    format!(
                        "The close code must be either 1000, or between 3000 and 4999. {code} is neither."
                    ),
                ));
            }
        }
        if reason.len() > kMaxReasonSizeInBytes {
            return Err(IDLException::DOM(
                "SyntaxError",
                "The close reason must not be greater than 123 UTF-8 bytes.",
            ));
        }
        match self.state.get() {
            CLOSING | CLOSED => Ok(()),
            CONNECTING => {
                self.state.set(CLOSING);
                // channel_->Fail("WebSocket is closed before the connection
                // is established.").
                self.Fail(host);
                Ok(())
            }
            _ => {
                self.state.set(CLOSING);
                if let Some(channel) = &*self.channel.borrow() {
                    // WebSocketChannelImpl::Close: an unspecified code
                    // sends no status.
                    channel.Send(WebSocketSend::Close {
                        code: code.unwrap_or(kCloseEventCodeNoStatusRcvd),
                        reason: reason.to_owned(),
                    });
                }
                Ok(())
            }
        }
    }

    /// DOMWebSocket::ReflectBufferedAmountConsumption.
    fn ReflectBufferedAmountConsumption(&self) {
        let consumed = self.consumed_buffered_amount.replace(0);
        self.buffered_amount
            .set(self.buffered_amount.get().saturating_sub(consumed));
    }

    /// DOMWebSocket::ReleaseChannel / WebSocketChannelImpl::Dispose.
    fn ReleaseChannel(&self, host: &dyn NetworkChannelHost) {
        let channel = self.channel.borrow_mut().take();
        drop(channel);
        let id = self.channel_id.replace(0);
        if id != 0 {
            host.UnregisterChannel(id);
        }
    }

    /// DOMWebSocket::DidClose (dom_websocket.cc:662-682).
    fn DidClose(
        &self,
        host: &dyn NetworkChannelHost,
        closing_handshake_complete: bool,
        code: u16,
        reason: String,
        events: &mut Vec<ChannelEvent>,
    ) {
        self.ReflectBufferedAmountConsumption();
        if self.channel_id.get() == 0 {
            return;
        }
        let all_data_has_been_consumed =
            self.buffered_amount.get() == self.consumed_buffered_amount.get();
        let was_clean = self.state.get() == CLOSING
            && all_data_has_been_consumed
            && closing_handshake_complete
            && code != kCloseEventCodeAbnormalClosure;
        self.state.set(CLOSED);
        self.ReleaseChannel(host);
        events.push(ChannelEvent::Close {
            was_clean,
            code,
            reason,
        });
    }

    /// TearDownFailedConnection (websocket_channel_impl.cc:1252-1262):
    /// DidError, then DidClose(false, kCloseEventCodeAbnormalClosure, "").
    fn TearDownFailedConnection(&self, host: &dyn NetworkChannelHost, events: &mut Vec<ChannelEvent>) {
        if self.channel_id.get() == 0 {
            return;
        }
        // DOMWebSocket::DidError.
        self.ReflectBufferedAmountConsumption();
        self.state.set(CLOSED);
        events.push(ChannelEvent::Simple("error"));
        self.DidClose(host, false, kCloseEventCodeAbnormalClosure, String::new(), events);
    }
}

impl NetworkChannelClient for DOMWebSocket {
    /// One networking task: TearDownFailedConnection when a failure posted
    /// it, otherwise the next network message.
    fn RunTask(&self, host: &dyn NetworkChannelHost) -> Vec<ChannelEvent> {
        let mut events = Vec::new();
        if self.tear_down_posted.get() {
            self.TearDownFailedConnection(host, &mut events);
            return events;
        }
        let event = self.channel.borrow().as_ref().and_then(WebSocketChannel::Poll);
        let Some(event) = event else {
            return events;
        };
        match event {
            // DOMWebSocket::DidConnect.
            WebSocketEvent::Connected { protocol, extensions } => {
                if self.state.get() == CONNECTING {
                    self.state.set(OPEN);
                    *self.subprotocol.borrow_mut() = protocol;
                    *self.extensions.borrow_mut() = extensions;
                    events.push(ChannelEvent::Simple("open"));
                }
            }
            // DidReceiveTextMessage / DidReceiveBinaryMessage.
            WebSocketEvent::TextMessage(text) => {
                self.ReflectBufferedAmountConsumption();
                if self.state.get() == OPEN {
                    events.push(ChannelEvent::Message {
                        event_type: "message".into(),
                        data: ChannelMessageData::Text(text),
                        origin: self.origin.clone(),
                        last_event_id: String::new(),
                    });
                }
            }
            WebSocketEvent::BinaryMessage(bytes) => {
                self.ReflectBufferedAmountConsumption();
                if self.state.get() == OPEN {
                    let data = match self.binary_type.get() {
                        WebSocketBinaryType::Blob => ChannelMessageData::Blob(bytes),
                        WebSocketBinaryType::ArrayBuffer => ChannelMessageData::ArrayBuffer(bytes),
                    };
                    events.push(ChannelEvent::Message {
                        event_type: "message".into(),
                        data,
                        origin: self.origin.clone(),
                        last_event_id: String::new(),
                    });
                }
            }
            // DidConsumeBufferedAmount; its update task runs here.
            WebSocketEvent::BufferedAmountConsumed(consumed) => {
                if self.state.get() != CLOSED {
                    self.consumed_buffered_amount
                        .set(self.consumed_buffered_amount.get() + consumed);
                    self.ReflectBufferedAmountConsumption();
                }
            }
            // DidStartClosingHandshake.
            WebSocketEvent::ClosingHandshake => {
                self.ReflectBufferedAmountConsumption();
                self.state.set(CLOSING);
            }
            // OnDropChannel -> HandleDidClose.
            WebSocketEvent::Closed {
                was_clean,
                code,
                reason,
            } => self.DidClose(host, was_clean, code, reason, &mut events),
            // OnConnectionError / OnFailChannel -> FailAsError: the
            // teardown runs in this task.
            WebSocketEvent::Failed(message) => {
                if browser_tracing::enabled() {
                    browser_tracing::instant_with_text(
                        "fetch",
                        "WebSocketFailed",
                        &format!("WebSocket connection to '{}' failed: {message}", self.url),
                        &[],
                    );
                }
                self.tear_down_posted.set(true);
                self.TearDownFailedConnection(host, &mut events);
            }
        }
        // More network messages wait: each is its own task.
        if self
            .channel
            .borrow()
            .as_ref()
            .is_some_and(WebSocketChannel::HasEvent)
        {
            host.PostChannelTask(self.channel_id.get());
        }
        events
    }
    fn ShouldDispatch(&self, _event: &ChannelEvent) -> bool {
        true
    }
    /// DOMWebSocket::HasPendingActivity: the channel lives.
    fn HasPendingActivity(&self) -> bool {
        self.channel_id.get() != 0
    }
    /// DOMWebSocket::ContextDestroyed (dom_websocket.cc:537-546).
    fn ContextDestroyed(&self, host: &dyn NetworkChannelHost) {
        self.ReleaseChannel(host);
        self.state.set(CLOSED);
    }
    fn Target(&self) -> Option<Rc<EventTarget>> {
        self.target.clone()
    }
}

/// CloseEvent (modules/websockets/close_event.h).
pub struct CloseEvent {
    event: Event,
    was_clean: bool,
    code: u16,
    reason: String,
}

impl CloseEvent {
    /// CloseEvent(was_clean, code, reason): the `close` event DOMWebSocket
    /// dispatches (Bubbles::kNo, Cancelable::kNo).
    pub fn Create(was_clean: bool, code: u16, reason: String, clock: &dyn EventClock) -> Self {
        Self {
            event: Event::CreateWithType("close", clock),
            was_clean,
            code,
            reason,
        }
    }
    /// CloseEvent(type, initializer).
    pub fn WithInitializer(
        event_type: String,
        init: &NativeEventInit,
        was_clean: bool,
        code: u16,
        reason: String,
        clock: &dyn EventClock,
    ) -> Self {
        Self {
            event: Event::CreateWithInitializer(event_type, init, clock),
            was_clean,
            code,
            reason,
        }
    }
    pub fn wasClean(&self) -> bool {
        self.was_clean
    }
    pub fn code(&self) -> u16 {
        self.code
    }
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl EventInterface for CloseEvent {
    fn BaseEvent(&self) -> &Event {
        &self.event
    }
    fn BaseEventMut(&mut self) -> &mut Event {
        &mut self.event
    }
    fn InterfaceName(&self) -> &str {
        "CloseEvent"
    }
}

/// Whether `interface` is one this module binds.
pub fn IsWebSocket(interface: &str) -> bool {
    matches!(interface, "WebSocket" | "CloseEvent")
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// The receiver of one generated WebSocket / CloseEvent member: wrapper
/// `receiver` of the Window's store (0 for a constructor), the Window's
/// networking task source and its context facts.
pub struct WebSocketBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub host: &'a dyn NetworkChannelHost,
    pub context: &'a ChannelContext,
    pub receiver: u64,
}

impl WebSocketBinding<'_> {
    fn Socket(&self) -> IDLResult<Rc<DOMWebSocket>> {
        NativeFromValue::<DOMWebSocket>(self.store, &HostValue::Object(HostObjectRef { id: self.receiver }))
            .ok_or_else(Illegal)
    }
    fn Event(&self) -> IDLResult<Rc<RefCell<CloseEvent>>> {
        self.store
            .BoundEvent(self.receiver)
            .and_then(|event| event.Typed::<CloseEvent>())
            .ok_or_else(Illegal)
    }
}

// cpp: third_party/blink/renderer/modules/websockets/dom_websocket.cc
impl WebSocketImpl for WebSocketBinding<'_> {
    fn Constructor(
        &mut self,
        url: DOMString,
        protocols_or_options: Option<HostValue>,
    ) -> IDLResult<HostObjectRef> {
        let protocols = ProtocolsFromValue(protocols_or_options.as_ref());
        let id = self.store.Allocate();
        let target = self
            .store
            .CreateEventTarget(id)
            .ok_or(IDLException::NotImplemented)?;
        let socket = DOMWebSocket::Create(self.host, Some(target), self.context, &url.ToText(), protocols)?;
        self.store.StoreAt(id, socket.clone());
        self.store.Trace(socket);
        Ok(HostObjectRef { id })
    }
    fn url(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Socket()?.url().to_owned()))
    }
    fn readyState(&self) -> IDLResult<u16> {
        Ok(self.Socket()?.readyState())
    }
    fn bufferedAmount(&self) -> IDLResult<u64> {
        Ok(self.Socket()?.bufferedAmount())
    }
    fn extensions(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Socket()?.extensions()))
    }
    fn protocol(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Socket()?.protocol()))
    }
    fn close(&mut self, code: Option<u16>, reason: Option<DOMString>) -> IDLResult<()> {
        let reason = reason.map(|reason| reason.ToText()).unwrap_or_default();
        self.Socket()?.close(self.host, code, &reason)
    }
    fn binaryType(&self) -> IDLResult<BinaryType> {
        Ok(match self.Socket()?.binaryType() {
            WebSocketBinaryType::Blob => BinaryType::Blob,
            WebSocketBinaryType::ArrayBuffer => BinaryType::Arraybuffer,
        })
    }
    fn setBinaryType(&mut self, value: BinaryType) -> IDLResult<()> {
        self.Socket()?.setBinaryType(match value {
            BinaryType::Blob => WebSocketBinaryType::Blob,
            BinaryType::Arraybuffer => WebSocketBinaryType::ArrayBuffer,
        });
        Ok(())
    }
    /// send(USVString): the UTF-8 encoding.
    fn send(&mut self, data: DOMString) -> IDLResult<()> {
        self.Socket()?.SendText(&data.ToText())
    }
    /// send(Blob).
    fn send_1(&mut self, data: HostObjectRef) -> IDLResult<()> {
        let socket = self.Socket()?;
        let blob = crate::blob::FromValue(self.store, &HostValue::Object(data)).ok_or_else(|| {
            IDLException::TypeError("parameter 1 is not of type 'Blob'.".into())
        })?;
        let bytes = blob.Bytes()?;
        socket.SendBinary(&bytes)
    }
    /// send(ArrayBuffer).
    fn send_2(&mut self, data: IDLBufferSource) -> IDLResult<()> {
        self.Socket()?.SendBinary(&data)
    }
    /// send(ArrayBufferView).
    fn send_3(&mut self, data: IDLBufferSource) -> IDLResult<()> {
        self.Socket()?.SendBinary(&data)
    }
}

// cpp: third_party/blink/renderer/modules/websockets/close_event.h
impl CloseEventImpl for WebSocketBinding<'_> {
    fn Constructor(
        &mut self,
        event_type: DOMString,
        init: crate::idl::CloseEventInit,
    ) -> IDLResult<HostObjectRef> {
        let clock: Rc<dyn EventClock> = self.store.Clock().ok_or_else(Illegal)?;
        let event = CloseEvent::WithInitializer(
            event_type.ToText(),
            &NativeEventInit {
                bubbles: init.bubbles,
                cancelable: init.cancelable,
                composed: init.composed,
            },
            init.wasClean.unwrap_or(false),
            init.code.unwrap_or(0),
            init.reason.map(|reason| reason.ToText()).unwrap_or_default(),
            clock.as_ref(),
        );
        // A CloseEvent retains no script value: the bound event is its only
        // native (BoundEvent), read back by its getters.
        let native = EventRef::FromShared(Rc::new(RefCell::new(event)));
        let id = self.store.BindConstructedEvent(&native);
        Ok(HostObjectRef { id })
    }
    fn wasClean(&self) -> IDLResult<bool> {
        Ok(self.Event()?.borrow().wasClean())
    }
    fn code(&self) -> IDLResult<u16> {
        Ok(self.Event()?.borrow().code())
    }
    fn reason(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Event()?.borrow().reason().to_owned()))
    }
}

/// Dispatch `member` of WebSocket or CloseEvent on wrapper `receiver` (0
/// for a constructor). `None` when the interface binds no such member.
pub fn DispatchWebSocket(
    binding: &mut WebSocketBinding<'_>,
    interface: &str,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    match interface {
        "WebSocket" => idl::DispatchWebSocket(binding, operation, member, arguments),
        "CloseEvent" => idl::DispatchCloseEvent(binding, operation, member, arguments),
        _ => None,
    }
}
