//! The long-lived network clients of an ExecutionContext: WebSocket
//! (modules/websockets) and EventSource (modules/eventsource). Each is a
//! [`NetworkChannelClient`] whose network messages and timers reach it as
//! tasks on its context's networking task source, the [`NetworkChannelHost`]
//! (the Window's `XMLHttpRequestLoader`, a worker's own channel table), as
//! Blink binds WebSocketChannelImpl's mojo receivers and EventSource's
//! ThreadableLoader and connect timer to the context's kNetworking /
//! kWebSocket / kRemoteEvent task runners.
//!
//! A task runs the client's network steps (DOMWebSocket's
//! WebSocketChannelClient callbacks, EventSource's ThreadableLoaderClient
//! callbacks and timer), which change only native state and return the
//! events those steps dispatch, in order ([`ChannelEvent`]). The owning
//! context dispatches them: the Window at the client's EventTarget through
//! its listener invocation, a worker through its bootstrap's EventTarget.
//! Before each dispatch the context asks [`NetworkChannelClient::
//! ShouldDispatch`], so a listener that closed the client stops the events
//! the same task would otherwise still deliver (EventSourceParser::Stop).

use interaction::events::EventTarget;
use interaction::script::ScriptNativeObject;
use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpStreamOperation};
use loader::network::websocket::{WebSocketChannel, WebSocketRequest};
use loader::network::URLWakeCallback;
use std::io;
use std::rc::{Rc, Weak};
use std::time::Instant;

/// The data of a message event.
#[derive(Clone, Debug)]
pub enum ChannelMessageData {
    Text(String),
    /// A binary WebSocket message delivered as a Blob (binaryType "blob").
    Blob(Vec<u8>),
    /// A binary WebSocket message delivered as an ArrayBuffer.
    ArrayBuffer(Vec<u8>),
}

/// One event a networking task dispatches at the client.
#[derive(Clone, Debug)]
pub enum ChannelEvent {
    /// A plain trusted Event (`open`, `error`).
    Simple(&'static str),
    /// A MessageEvent (MessageEvent::Create(data, origin) for a WebSocket
    /// message; initMessageEvent(type, false, false, data, origin,
    /// last_event_id) for an EventSource event).
    Message {
        event_type: String,
        data: ChannelMessageData,
        origin: String,
        last_event_id: String,
    },
    /// A CloseEvent (wasClean, code, reason).
    Close {
        was_clean: bool,
        code: u16,
        reason: String,
    },
}

/// A network client of an ExecutionContext.
// Kept: WebSocketChannelClient / ThreadableLoaderClient, implemented by
// DOMWebSocket and EventSource for both the Window and the worker hosts.
pub trait NetworkChannelClient: ScriptNativeObject {
    /// One networking task of the client: the events its steps dispatch.
    fn RunTask(&self, host: &dyn NetworkChannelHost) -> Vec<ChannelEvent>;
    /// Whether `event`, computed by the task that runs, is still dispatched
    /// after the listeners of the earlier ones ran.
    fn ShouldDispatch(&self, event: &ChannelEvent) -> bool;
    /// [ActiveScriptWrappable] HasPendingActivity.
    fn HasPendingActivity(&self) -> bool;
    /// ExecutionContextLifecycleObserver::ContextDestroyed.
    fn ContextDestroyed(&self, host: &dyn NetworkChannelHost);
    /// The EventTarget the Window dispatches at (none in a worker, whose
    /// bootstrap owns the EventTarget).
    fn Target(&self) -> Option<Rc<EventTarget>>;
}

/// The networking task source and network context of one ExecutionContext.
// Kept: the ExecutionContext's task runners and URLLoaderFactory /
// NetworkContext as these clients use them; implemented by the Window's
// XMLHttpRequestLoader and a worker's channel table.
pub trait NetworkChannelHost {
    /// A new channel of `client`: its id and the wake its network work
    /// calls (on any thread) to post the client's networking task.
    fn RegisterChannel(&self, client: Weak<dyn NetworkChannelClient>) -> (u64, URLWakeCallback);
    /// The channel ends: its posted tasks and timer are dropped.
    fn UnregisterChannel(&self, id: u64);
    /// Post one networking task of channel `id` now.
    fn PostChannelTask(&self, id: u64);
    /// The channel's one-shot timer: a task at `deadline` (`None` stops it).
    fn SetChannelDeadline(&self, id: u64, deadline: Option<Instant>);
    /// NetworkContext::CreateWebSocket.
    fn StartWebSocket(&self, request: WebSocketRequest) -> io::Result<WebSocketChannel>;
    /// A load whose body is delivered as it arrives.
    fn StartStream(&self, request: &XMLHttpRequestData) -> io::Result<Box<dyn XMLHttpStreamOperation>>;
}

/// The facts of the creating ExecutionContext a client reads.
#[derive(Clone)]
pub struct ChannelContext {
    pub settings: Option<loader::fetch::FetchClientSettings>,
    /// The referrer stays the document URL even with a different <base>.
    pub referrer: String,
    /// The base for CompleteURL.
    pub url: url::Url,
    /// The context's origin serialization.
    pub origin: String,
    /// Whether the context's origin is potentially trustworthy over a
    /// secure transport (MixedContentChecker's secure-context check).
    pub secure: bool,
}

impl ChannelContext {
    /// The context of a document or worker at `url`.
    pub fn ForURL(url: url::Url) -> Self {
        let origin = url.origin().ascii_serialization();
        let secure = matches!(url.scheme(), "https" | "wss")
            || (url.scheme() == "http" && url.host_str().is_some_and(IsLocalhost));
        Self {
            referrer: url.to_string(),
            url,
            origin,
            secure,
            settings: None,
        }
    }
    /// The site for cookies: the context URL's (scheme, host).
    pub fn SiteForCookies(&self) -> Option<(String, String)> {
        Some((self.url.scheme().to_owned(), self.url.host_str()?.to_owned()))
    }
}

/// net::IsLocalhost: a loopback name or address (potentially trustworthy
/// without TLS, so never mixed content).
pub fn IsLocalhost(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// The fetch standard's bad ports (net/base/port_util.cc kRestrictedPorts),
/// which IsPortAllowedForScheme refuses.
pub fn IsPortAllowedForScheme(port: Option<u16>) -> bool {
    const RESTRICTED: &[u16] = &[
        1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101,
        102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389,
        427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636,
        989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566,
        6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
    ];
    port.is_none_or(|port| !RESTRICTED.contains(&port))
}
