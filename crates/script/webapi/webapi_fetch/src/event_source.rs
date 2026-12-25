//! EventSource (Blink modules/eventsource/event_source.cc and
//! event_source_parser.cc at 6c1d401f).
//!
//! [`EventSource`] keeps the connection state, the reconnection delay and
//! its [`EventSourceParser`]; the load is a streamed request of the
//! context's network context (ThreadableLoader with kDoNotBufferData) and
//! the connect timer is the channel's one-shot deadline on the context's
//! networking task source ([`NetworkChannelHost`]). Each task runs one step
//! (ConnectTimerFired, DidReceiveResponse, DidReceiveData,
//! DidFinishLoading, DidFail) and returns the events it dispatches; a
//! message is dispatched only while the stream is open, so a listener that
//! calls close() stops the rest (EventSourceParser::Stop).
//!
//! The same native serves the Window (generated `EventSourceImpl` over
//! [`EventSourceBinding`]) and a dedicated worker.
//!
//! HTTP streaming uses the network service's CORS check before delivering
//! the response head. DevTools probes are not translated.

use crate::idl::{EventSourceImpl, EventSourceInit};
use crate::network_channels::{
    ChannelContext, ChannelEvent, ChannelMessageData, NetworkChannelClient, NetworkChannelHost,
};
use crate::wrapper_store::{FetchBindingsHost, NativeFromValue};
use interaction::events::EventTarget;
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpStreamEvent, XMLHttpStreamOperation};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

// EventSource::State.
pub const CONNECTING: u16 = 0;
pub const OPEN: u16 = 1;
pub const CLOSED: u16 = 2;

/// EventSource::kDefaultReconnectDelay (milliseconds).
const kDefaultReconnectDelay: u64 = 3000;
/// The most body bytes one networking task hands the parser.
const kMaxBytesPerTask: usize = 64 * 1024;

/// One event the parser produced (EventSourceParser::Client callbacks).
pub enum ParsedEvent {
    /// OnMessageEvent(event_type, data, last_event_id).
    Message {
        event_type: String,
        data: String,
        last_event_id: String,
    },
    /// OnReconnectionTimeSet.
    ReconnectionTime(u64),
}

/// EventSourceParser (event_source_parser.cc): the text/event-stream
/// parser of one response.
pub struct EventSourceParser {
    id: String,
    last_event_id: String,
    line: Vec<u8>,
    event_type: String,
    data: Vec<u8>,
    is_recognizing_crlf: bool,
    is_recognizing_bom: bool,
    is_stopped: bool,
}

impl EventSourceParser {
    pub fn new(last_event_id: String) -> Self {
        Self {
            id: last_event_id.clone(),
            last_event_id,
            line: Vec::new(),
            event_type: String::new(),
            data: Vec::new(),
            is_recognizing_crlf: false,
            is_recognizing_bom: true,
            is_stopped: false,
        }
    }
    pub fn LastEventId(&self) -> &str {
        &self.last_event_id
    }
    pub fn Stop(&mut self) {
        self.is_stopped = true;
    }

    /// EventSourceParser::AddBytes (event_source_parser.cc:27-66).
    pub fn AddBytes(&mut self, bytes: &[u8], out: &mut Vec<ParsedEvent>) {
        const BOM: [u8; 3] = [0xef, 0xbb, 0xbf];
        let mut start = 0;
        let mut i = 0;
        while i < bytes.len() && !self.is_stopped {
            // As BOM contains neither CR nor LF, BOM and the line break are
            // recognized separately.
            if self.is_recognizing_bom && self.line.len() + (i - start) == BOM.len() {
                let mut line = self.line.clone();
                line.extend_from_slice(&bytes[start..i]);
                self.is_recognizing_bom = false;
                if line == BOM {
                    start = i;
                    self.line.clear();
                    // The C++ loop's `continue` still advances `i`.
                    i += 1;
                    continue;
                }
            }
            if self.is_recognizing_crlf && bytes[i] == b'\n' {
                // The latter part of "\r\n".
                self.is_recognizing_crlf = false;
                start += 1;
                i += 1;
                continue;
            }
            self.is_recognizing_crlf = false;
            if bytes[i] == b'\r' || bytes[i] == b'\n' {
                self.line.extend_from_slice(&bytes[start..i]);
                self.ParseLine(out);
                self.line.clear();
                start = i + 1;
                self.is_recognizing_crlf = bytes[i] == b'\r';
                self.is_recognizing_bom = false;
            }
            i += 1;
        }
        if self.is_stopped {
            return;
        }
        self.line.extend_from_slice(&bytes[start..]);
    }

    /// EventSourceParser::ParseLine (event_source_parser.cc:68-131).
    fn ParseLine(&mut self, out: &mut Vec<ParsedEvent>) {
        if self.line.is_empty() {
            self.last_event_id = self.id.clone();
            // An empty line dispatches the event.
            if !self.data.is_empty() {
                let data = String::from_utf8_lossy(&self.data[..self.data.len() - 1]).into_owned();
                let event_type = if self.event_type.is_empty() {
                    "message".to_owned()
                } else {
                    self.event_type.clone()
                };
                out.push(ParsedEvent::Message {
                    event_type,
                    data,
                    last_event_id: self.last_event_id.clone(),
                });
                self.data.clear();
            }
            self.event_type.clear();
            return;
        }
        let (field_name_end, field_value_start) = match self.line.iter().position(|&b| b == b':') {
            None => (self.line.len(), self.line.len()),
            Some(colon) => {
                let mut start = colon + 1;
                if start < self.line.len() && self.line[start] == b' ' {
                    start += 1;
                }
                (colon, start)
            }
        };
        let field_name = String::from_utf8_lossy(&self.line[..field_name_end]).into_owned();
        let field_value = self.line[field_value_start..].to_vec();
        match field_name.as_str() {
            "event" => self.event_type = String::from_utf8_lossy(&field_value).into_owned(),
            "data" => {
                self.data.extend_from_slice(&field_value);
                self.data.push(b'\n');
            }
            "id" => {
                if !field_value.contains(&0) {
                    self.id = String::from_utf8_lossy(&field_value).into_owned();
                }
            }
            "retry" => {
                if field_value.is_empty() {
                    out.push(ParsedEvent::ReconnectionTime(kDefaultReconnectDelay));
                } else if field_value.iter().all(u8::is_ascii_digit) {
                    if let Ok(time) = String::from_utf8_lossy(&field_value).parse::<u64>() {
                        out.push(ParsedEvent::ReconnectionTime(time));
                    }
                }
            }
            // Unrecognized field name. Ignore!
            _ => {}
        }
    }
}

/// The MIME type and charset of a Content-Type value.
fn ParseContentType(content_type: &str) -> (String, String) {
    let mut parts = content_type.split(';');
    let mime = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
    let charset = parts
        .filter_map(|parameter| parameter.split_once('='))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, value)| value.trim().trim_matches('"').to_owned())
        .unwrap_or_default();
    (mime, charset)
}

/// EventSource (event_source.h).
pub struct EventSource {
    self_: Weak<Self>,
    target: Option<Rc<EventTarget>>,
    url: String,
    current_url: RefCell<String>,
    with_credentials: bool,
    referrer: String,
    settings: loader::fetch::FetchClientSettings,
    state: Cell<u16>,
    reconnect_delay: Cell<u64>,
    parser: RefCell<Option<EventSourceParser>>,
    /// loader_: the streamed load in flight.
    loader: RefCell<Option<Box<dyn XMLHttpStreamOperation>>>,
    /// event_stream_origin_.
    event_stream_origin: RefCell<String>,
    /// The channel's id on the networking task source (0: none).
    channel_id: Cell<u64>,
    /// The channel's wake (the stream's client task runner).
    wake: RefCell<Option<loader::network::URLWakeCallback>>,
    /// connect_timer_ is active.
    connect_timer_active: Cell<bool>,
}

impl ScriptNativeObject for EventSource {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "EventSource"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        self.target.clone()
    }
}

impl EventSource {
    /// EventSource::Create (event_source.cc:115-134) and
    /// ScheduleInitialConnect.
    pub fn Create(
        host: &dyn NetworkChannelHost,
        target: Option<Rc<EventTarget>>,
        context: &ChannelContext,
        url: &str,
        with_credentials: bool,
    ) -> IDLResult<Rc<Self>> {
        let Ok(full_url) = context.url.join(url) else {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("Cannot open an EventSource to '{url}'. The URL is invalid."),
            ));
        };
        let settings = context.settings.clone().ok_or_else(Illegal)?;
        let source = Rc::new_cyclic(|self_| Self {
            self_: self_.clone(),
            target,
            url: full_url.as_str().to_owned(),
            current_url: RefCell::new(full_url.as_str().to_owned()),
            with_credentials,
            referrer: context.referrer.clone(),
            settings,
            state: Cell::new(CONNECTING),
            reconnect_delay: Cell::new(kDefaultReconnectDelay),
            parser: RefCell::new(None),
            loader: RefCell::new(None),
            event_stream_origin: RefCell::new(String::new()),
            channel_id: Cell::new(0),
            wake: RefCell::new(None),
            connect_timer_active: Cell::new(false),
        });
        let client: Weak<dyn NetworkChannelClient> = source.self_.clone();
        let (id, wake) = host.RegisterChannel(client);
        source.channel_id.set(id);
        *source.wake.borrow_mut() = Some(wake);
        // ScheduleInitialConnect: connect_timer_.StartOneShot(0).
        source.StartConnectTimer(host, Duration::ZERO);
        Ok(source)
    }

    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn withCredentials(&self) -> bool {
        self.with_credentials
    }
    pub fn readyState(&self) -> u16 {
        self.state.get()
    }

    fn StartConnectTimer(&self, host: &dyn NetworkChannelHost, delay: Duration) {
        self.connect_timer_active.set(true);
        host.SetChannelDeadline(self.channel_id.get(), Some(Instant::now() + delay));
    }

    /// EventSource::Connect (event_source.cc:149-188).
    fn Connect(&self, host: &dyn NetworkChannelHost, events: &mut Vec<ChannelEvent>) {
        let mut headers = vec![
            ("Accept".to_owned(), "text/event-stream".to_owned()),
            // FetchCacheMode::kNoStore.
            ("Cache-Control".to_owned(), "no-cache".to_owned()),
        ];
        if let Some(parser) = &*self.parser.borrow() {
            if !parser.LastEventId().is_empty() {
                headers.push(("Last-Event-ID".to_owned(), parser.LastEventId().to_owned()));
            }
        }
        let request = XMLHttpRequestData {
            method: "GET".into(),
            url: self.current_url.borrow().clone(),
            referrer: self.referrer.clone(),
            referrer_policy: Some(self.settings.referrer_policy),
            fetch: Some(self.settings.CorsRequest(
                weborigin::content_security_policy::CSPRequestContext::EventSource,
                self.with_credentials,
            )),
            headers,
            ..Default::default()
        };
        match host.StartStream(&request) {
            Ok(mut operation) => {
                if let Some(wake) = self.wake.borrow().clone() {
                    operation.SetWakeCallback(wake);
                }
                *self.loader.borrow_mut() = Some(operation);
            }
            // The load failed to start: DidFail with a network error.
            Err(_) => self.NetworkRequestEnded(host, events),
        }
    }

    /// EventSource::NetworkRequestEnded (event_source.cc:190-195).
    fn NetworkRequestEnded(&self, host: &dyn NetworkChannelHost, events: &mut Vec<ChannelEvent>) {
        self.loader.borrow_mut().take();
        if self.state.get() != CLOSED {
            self.ScheduleReconnect(host, events);
        }
    }

    /// EventSource::ScheduleReconnect (event_source.cc:197-201).
    fn ScheduleReconnect(&self, host: &dyn NetworkChannelHost, events: &mut Vec<ChannelEvent>) {
        self.state.set(CONNECTING);
        self.StartConnectTimer(host, Duration::from_millis(self.reconnect_delay.get()));
        events.push(ChannelEvent::Simple("error"));
    }

    /// EventSource::AbortConnectionAttempt (event_source.cc:350-358).
    fn AbortConnectionAttempt(&self, host: &dyn NetworkChannelHost, events: &mut Vec<ChannelEvent>) {
        self.loader.borrow_mut().take();
        self.state.set(CLOSED);
        self.NetworkRequestEnded(host, events);
        self.ReleaseChannel(host);
        events.push(ChannelEvent::Simple("error"));
    }

    fn ReleaseChannel(&self, host: &dyn NetworkChannelHost) {
        let id = self.channel_id.replace(0);
        if id != 0 {
            host.UnregisterChannel(id);
        }
        self.wake.borrow_mut().take();
    }

    /// EventSource::close (event_source.cc:219-241).
    pub fn close(&self, host: &dyn NetworkChannelHost) {
        if self.state.get() == CLOSED {
            return;
        }
        if let Some(parser) = &mut *self.parser.borrow_mut() {
            parser.Stop();
        }
        // Stop trying to reconnect.
        if self.connect_timer_active.replace(false) {
            host.SetChannelDeadline(self.channel_id.get(), None);
        }
        self.state.set(CLOSED);
        self.loader.borrow_mut().take();
        self.ReleaseChannel(host);
    }

    /// EventSource::DidReceiveResponse (event_source.cc:251-311).
    fn DidReceiveResponse(
        &self,
        host: &dyn NetworkChannelHost,
        status: i64,
        final_url: String,
        content_type: &str,
        events: &mut Vec<ChannelEvent>,
    ) {
        *self.event_stream_origin.borrow_mut() = url::Url::parse(&final_url)
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_default();
        *self.current_url.borrow_mut() = final_url;
        let (mime_type, charset) = ParseContentType(content_type);
        let response_is_valid = status == 200
            && mime_type == "text/event-stream"
            && (charset.is_empty() || charset.eq_ignore_ascii_case("UTF-8"));
        if response_is_valid {
            self.state.set(OPEN);
            // The new parser takes over the event ID.
            let last_event_id = self
                .parser
                .borrow()
                .as_ref()
                .map(|parser| parser.LastEventId().to_owned())
                .unwrap_or_default();
            *self.parser.borrow_mut() = Some(EventSourceParser::new(last_event_id));
            events.push(ChannelEvent::Simple("open"));
        } else {
            // loader_->Cancel(): DidFail with a cancellation while not
            // closed aborts the connection attempt.
            self.AbortConnectionAttempt(host, events);
        }
    }

    /// EventSource::DidReceiveData: the parser's events.
    fn DidReceiveData(&self, bytes: &[u8], events: &mut Vec<ChannelEvent>) {
        let mut parsed = Vec::new();
        if let Some(parser) = &mut *self.parser.borrow_mut() {
            parser.AddBytes(bytes, &mut parsed);
        }
        let origin = self.event_stream_origin.borrow().clone();
        for event in parsed {
            match event {
                // EventSource::OnMessageEvent.
                ParsedEvent::Message {
                    event_type,
                    data,
                    last_event_id,
                } => events.push(ChannelEvent::Message {
                    event_type,
                    data: ChannelMessageData::Text(data),
                    origin: origin.clone(),
                    last_event_id,
                }),
                // EventSource::OnReconnectionTimeSet.
                ParsedEvent::ReconnectionTime(time) => self.reconnect_delay.set(time),
            }
        }
    }
}

impl NetworkChannelClient for EventSource {
    /// One networking task: the connect timer or the next step of the load.
    fn RunTask(&self, host: &dyn NetworkChannelHost) -> Vec<ChannelEvent> {
        let mut events = Vec::new();
        if self.state.get() == CLOSED {
            return events;
        }
        let has_loader = self.loader.borrow().is_some();
        if !has_loader {
            // ConnectTimerFired.
            if self.connect_timer_active.replace(false) {
                self.Connect(host, &mut events);
            }
            return events;
        }
        let polled = self
            .loader
            .borrow_mut()
            .as_mut()
            .map(|loader| loader.Poll(kMaxBytesPerTask));
        match polled {
            None | Some(Ok(None)) => {}
            Some(Ok(Some(XMLHttpStreamEvent::Response {
                status,
                final_url,
                content_type,
                ..
            }))) => {
                if self.state.get() == CONNECTING {
                    self.DidReceiveResponse(host, status, final_url, &content_type, &mut events);
                }
            }
            Some(Ok(Some(XMLHttpStreamEvent::Data(bytes)))) => {
                if self.state.get() == OPEN {
                    self.DidReceiveData(&bytes, &mut events);
                }
            }
            // DidFinishLoading / DidFail (a network error, not a
            // cancellation): reconnect.
            Some(Ok(Some(XMLHttpStreamEvent::Finished))) | Some(Err(_)) => {
                self.NetworkRequestEnded(host, &mut events);
                return events;
            }
        }
        // The stream may hold more than one event per wake.
        if self.loader.borrow().is_some() && self.channel_id.get() != 0 {
            host.PostChannelTask(self.channel_id.get());
        }
        events
    }
    /// A message is dispatched only while the stream stays open (a
    /// listener's close() stopped the parser).
    fn ShouldDispatch(&self, event: &ChannelEvent) -> bool {
        match event {
            ChannelEvent::Message { .. } => self.state.get() == OPEN,
            _ => true,
        }
    }
    /// EventSource::HasPendingActivity.
    fn HasPendingActivity(&self) -> bool {
        self.state.get() != CLOSED
    }
    /// EventSource::ContextDestroyed.
    fn ContextDestroyed(&self, host: &dyn NetworkChannelHost) {
        self.close(host);
    }
    fn Target(&self) -> Option<Rc<EventTarget>> {
        self.target.clone()
    }
}

/// The receiver of one generated EventSource member.
pub struct EventSourceBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub host: &'a dyn NetworkChannelHost,
    pub context: &'a ChannelContext,
    pub receiver: u64,
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

impl EventSourceBinding<'_> {
    fn Source(&self) -> IDLResult<Rc<EventSource>> {
        NativeFromValue::<EventSource>(self.store, &HostValue::Object(HostObjectRef { id: self.receiver }))
            .ok_or_else(Illegal)
    }
}

// cpp: third_party/blink/renderer/modules/eventsource/event_source.cc
impl EventSourceImpl for EventSourceBinding<'_> {
    fn Constructor(
        &mut self,
        url: DOMString,
        event_source_init_dict: EventSourceInit,
    ) -> IDLResult<HostObjectRef> {
        let id = self.store.Allocate();
        let target = self
            .store
            .CreateEventTarget(id)
            .ok_or(IDLException::NotImplemented)?;
        let source = EventSource::Create(
            self.host,
            Some(target),
            self.context,
            &url.ToText(),
            event_source_init_dict.withCredentials,
        )?;
        self.store.StoreAt(id, source.clone());
        self.store.Trace(source);
        Ok(HostObjectRef { id })
    }
    fn url(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Source()?.url().to_owned()))
    }
    fn withCredentials(&self) -> IDLResult<bool> {
        Ok(self.Source()?.withCredentials())
    }
    fn readyState(&self) -> IDLResult<u16> {
        Ok(self.Source()?.readyState())
    }
    fn close(&mut self) -> IDLResult<()> {
        self.Source()?.close(self.host);
        Ok(())
    }
}

/// Dispatch `member` of EventSource on wrapper `receiver` (0 for the
/// constructor).
pub fn DispatchEventSource(
    binding: &mut EventSourceBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchEventSource(binding, operation, member, arguments)
}
