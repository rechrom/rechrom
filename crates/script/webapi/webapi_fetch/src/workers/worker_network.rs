//! The WebSockets and EventSources of a dedicated worker
//! (modules/websockets and modules/eventsource are [Exposed=(Window,
//! Worker)]): the worker's networking task source and the `__workerNetwork`
//! natives its bootstrap part (`worker_network.js`) calls.
//!
//! The natives are the Window's (`websocket::DOMWebSocket`,
//! `event_source::EventSource`); this module is their
//! [`NetworkChannelHost`] on the worker thread: the worker's transport is
//! the network context, each channel's network wake posts its id onto the
//! worker's networking queue and wakes the worker loop, and the loop runs
//! one task per posted id or fired timer ([`WorkerNetworkChannels::
//! TakeTask`]), whose events the bootstrap dispatches at the script object
//! through its `network` callback.

use crate::network_channels::{
    ChannelContext, ChannelEvent, ChannelMessageData, NetworkChannelClient, NetworkChannelHost,
};
use crate::websocket::{DOMWebSocket, ProtocolsFromValue, WebSocketBinaryType};
use crate::event_source::EventSource;
use crate::workers::cross_thread_port::PortWake;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptExceptionKind};
use loader::fetch::xhr_transport::{XMLHttpRequestData, XMLHttpRequestTransport, XMLHttpStreamOperation};
use loader::network::websocket::{WebSocketChannel, WebSocketRequest};
use loader::network::URLWakeCallback;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use webapi_bindings::idl::{IDLException, IDLExceptionData};

/// One channel of the worker: its client and its one-shot timer.
struct Channel {
    client: Weak<dyn NetworkChannelClient>,
    deadline: Option<Instant>,
}

/// The worker's network channels and the script objects of its clients.
pub struct WorkerNetworkChannels {
    /// The clients by the id their script object holds.
    clients: RefCell<BTreeMap<u64, Rc<dyn NetworkChannelClient>>>,
    next_client: Cell<u64>,
    channels: RefCell<BTreeMap<u64, Channel>>,
    next_channel: Cell<u64>,
    /// The networking task source's incoming queue (written on the network
    /// thread).
    posted: Arc<Mutex<VecDeque<u64>>>,
    /// The worker loop's wake.
    wake: PortWake,
}

/// The worker's channel host over its transport.
pub struct WorkerChannelHost<'a> {
    pub channels: &'a WorkerNetworkChannels,
    pub transport: &'a RefCell<Option<Box<dyn XMLHttpRequestTransport>>>,
}

impl NetworkChannelHost for WorkerChannelHost<'_> {
    fn RegisterChannel(&self, client: Weak<dyn NetworkChannelClient>) -> (u64, URLWakeCallback) {
        let id = self.channels.next_channel.get() + 1;
        self.channels.next_channel.set(id);
        self.channels
            .channels
            .borrow_mut()
            .insert(id, Channel { client, deadline: None });
        let posted = self.channels.posted.clone();
        let wake = self.channels.wake.clone();
        (
            id,
            Arc::new(move || {
                posted.lock().expect("worker network tasks").push_back(id);
                wake();
            }),
        )
    }
    fn UnregisterChannel(&self, id: u64) {
        self.channels.channels.borrow_mut().remove(&id);
    }
    fn PostChannelTask(&self, id: u64) {
        if self.channels.channels.borrow().contains_key(&id) {
            self.channels
                .posted
                .lock()
                .expect("worker network tasks")
                .push_back(id);
        }
    }
    fn SetChannelDeadline(&self, id: u64, deadline: Option<Instant>) {
        if let Some(channel) = self.channels.channels.borrow_mut().get_mut(&id) {
            channel.deadline = deadline;
        }
    }
    fn StartWebSocket(&self, request: WebSocketRequest) -> io::Result<WebSocketChannel> {
        match self.transport.borrow_mut().as_mut() {
            Some(transport) => transport.StartWebSocket(request),
            None => Err(io::Error::new(io::ErrorKind::NotConnected, "no network context")),
        }
    }
    fn StartStream(&self, request: &XMLHttpRequestData) -> io::Result<Box<dyn XMLHttpStreamOperation>> {
        match self.transport.borrow_mut().as_mut() {
            Some(transport) => transport.StartStream(request),
            None => Err(io::Error::new(io::ErrorKind::NotConnected, "no network context")),
        }
    }
}

/// A DOMException the bootstrap throws: `[name, message]`.
fn Failure(error: IDLException) -> HostResult {
    let (name, message) = match error.IntoData() {
        Some(IDLExceptionData::DOMException { name, message }) => (name, message),
        Some(IDLExceptionData::TypeError(message)) => {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, message)
        }
        Some(IDLExceptionData::RangeError(message)) => {
            return HostResult::Failure(JavaScriptExceptionKind::kRangeError, message)
        }
        _ => ("InvalidStateError".to_owned(), "The operation failed.".to_owned()),
    };
    HostResult {
        value: HostValue::Array(vec![HostValue::String(name), HostValue::String(message)]),
        ..Default::default()
    }
}

fn Text(value: &HostValue) -> String {
    match value {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        _ => String::new(),
    }
}

/// The state the bootstrap's getters read: WebSocket `[readyState,
/// bufferedAmount, protocol, extensions, url, binaryType]`, EventSource
/// `[readyState, url, withCredentials]`.
fn Snapshot(client: &dyn NetworkChannelClient) -> HostValue {
    let any = client.AsAny();
    if let Some(socket) = any.downcast_ref::<DOMWebSocket>() {
        return HostValue::Array(vec![
            HostValue::Number(f64::from(socket.readyState())),
            HostValue::Number(socket.bufferedAmount() as f64),
            HostValue::String(socket.protocol()),
            HostValue::String(socket.extensions()),
            HostValue::String(socket.url().to_owned()),
            HostValue::String(
                match socket.binaryType() {
                    WebSocketBinaryType::Blob => "blob",
                    WebSocketBinaryType::ArrayBuffer => "arraybuffer",
                }
                .into(),
            ),
        ]);
    }
    if let Some(source) = any.downcast_ref::<EventSource>() {
        return HostValue::Array(vec![
            HostValue::Number(f64::from(source.readyState())),
            HostValue::String(source.url().to_owned()),
            HostValue::Boolean(source.withCredentials()),
        ]);
    }
    HostValue::default()
}

impl WorkerNetworkChannels {
    pub fn new(wake: PortWake) -> Self {
        Self {
            clients: RefCell::new(BTreeMap::new()),
            next_client: Cell::new(0),
            channels: RefCell::new(BTreeMap::new()),
            next_channel: Cell::new(0),
            posted: Arc::default(),
            wake,
        }
    }

    fn Client(&self, id: &HostValue) -> Option<Rc<dyn NetworkChannelClient>> {
        let HostValue::Number(id) = id else {
            return None;
        };
        if !id.is_finite() || *id < 0.0 {
            return None;
        }
        self.clients.borrow().get(&(*id as u64)).cloned()
    }

    fn Adopt(&self, client: Rc<dyn NetworkChannelClient>) -> u64 {
        let id = self.next_client.get() + 1;
        self.next_client.set(id);
        self.clients.borrow_mut().insert(id, client);
        id
    }

    /// A client whose channel ended leaves the table (its script object
    /// keeps the last state the bootstrap read).
    fn Release(&self, id: u64) {
        let finished = self
            .clients
            .borrow()
            .get(&id)
            .is_some_and(|client| !NetworkChannelClient::HasPendingActivity(client.as_ref()));
        if finished {
            self.clients.borrow_mut().remove(&id);
        }
    }

    /// `__workerNetwork(operation, ...)`: the WebSocket and EventSource
    /// members of the worker's bootstrap.
    pub fn Invoke(
        &self,
        host: &WorkerChannelHost<'_>,
        context: &ChannelContext,
        args: &[HostValue],
    ) -> HostResult {
        let argument = |index: usize| args.get(index).cloned().unwrap_or_default();
        let value = |value: HostValue| HostResult {
            value,
            ..Default::default()
        };
        let operation = Text(&argument(0));
        match operation.as_str() {
            // new WebSocket(url, protocols...).
            "websocket" => {
                let protocols = ProtocolsFromValue(Some(&HostValue::Array(
                    args.get(2..).map(<[HostValue]>::to_vec).unwrap_or_default(),
                )));
                match DOMWebSocket::Create(host, None, context, &Text(&argument(1)), protocols) {
                    Ok(socket) => value(HostValue::Number(self.Adopt(socket) as f64)),
                    Err(error) => Failure(error),
                }
            }
            // new EventSource(url, withCredentials).
            "eventsource" => {
                let with_credentials = matches!(argument(2), HostValue::Boolean(true));
                match EventSource::Create(host, None, context, &Text(&argument(1)), with_credentials) {
                    Ok(source) => value(HostValue::Number(self.Adopt(source) as f64)),
                    Err(error) => Failure(error),
                }
            }
            "state" => value(
                self.Client(&argument(1))
                    .map_or(HostValue::default(), |client| Snapshot(&*client)),
            ),
            // WebSocket.send(data): a string, or the bytes of a Blob,
            // ArrayBuffer or view.
            "send" => {
                let Some(client) = self.Client(&argument(1)) else {
                    return HostResult::default();
                };
                let Some(socket) = client.AsAny().downcast_ref::<DOMWebSocket>() else {
                    return HostResult::default();
                };
                let result = match argument(2) {
                    HostValue::Bytes(bytes) => socket.SendBinary(&bytes),
                    data => socket.SendText(&Text(&data)),
                };
                match result {
                    Ok(()) => HostResult::default(),
                    Err(error) => Failure(error),
                }
            }
            // WebSocket.close(code, reason).
            "close" => {
                let Some(client) = self.Client(&argument(1)) else {
                    return HostResult::default();
                };
                let code = match argument(2) {
                    HostValue::Number(code) if code.is_finite() => {
                        Some(code.clamp(0.0, f64::from(u16::MAX)) as u16)
                    }
                    _ => None,
                };
                let reason = Text(&argument(3));
                let result = if let Some(socket) = client.AsAny().downcast_ref::<DOMWebSocket>() {
                    socket.close(host, code, &reason)
                } else if let Some(source) = client.AsAny().downcast_ref::<EventSource>() {
                    source.close(host);
                    Ok(())
                } else {
                    Ok(())
                };
                if let HostValue::Number(id) = argument(1) {
                    self.Release(id as u64);
                }
                match result {
                    Ok(()) => HostResult::default(),
                    Err(error) => Failure(error),
                }
            }
            // WebSocket.binaryType = value.
            "binarytype" => {
                if let Some(client) = self.Client(&argument(1)) {
                    if let Some(socket) = client.AsAny().downcast_ref::<DOMWebSocket>() {
                        match Text(&argument(2)).as_str() {
                            "blob" => socket.setBinaryType(WebSocketBinaryType::Blob),
                            "arraybuffer" => socket.setBinaryType(WebSocketBinaryType::ArrayBuffer),
                            _ => {}
                        }
                    }
                }
                HostResult::default()
            }
            _ => HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation"),
        }
    }

    /// The next networking task: a posted channel id, or a channel whose
    /// timer fired.
    pub fn TakeTask(&self) -> Option<u64> {
        loop {
            let posted = self.posted.lock().expect("worker network tasks").pop_front();
            let Some(id) = posted else {
                break;
            };
            if self.channels.borrow().contains_key(&id) {
                return Some(id);
            }
        }
        let now = Instant::now();
        let mut channels = self.channels.borrow_mut();
        let (&id, channel) = channels
            .iter_mut()
            .find(|(_, channel)| channel.deadline.is_some_and(|deadline| now >= deadline))?;
        channel.deadline = None;
        Some(id)
    }

    /// The earliest channel timer, for the worker loop's wait.
    pub fn NextDeadline(&self) -> Option<Instant> {
        self.channels
            .borrow()
            .values()
            .filter_map(|channel| channel.deadline)
            .min()
    }

    /// Whether a channel posted a task not yet taken.
    pub fn HasPostedTask(&self) -> bool {
        !self.posted.lock().expect("worker network tasks").is_empty()
    }

    /// One networking task of channel `id`: its client's script object id,
    /// the client and the events its steps dispatch.
    pub fn RunTask(
        &self,
        host: &WorkerChannelHost<'_>,
        id: u64,
    ) -> Option<(u64, Rc<dyn NetworkChannelClient>, Vec<ChannelEvent>)> {
        let client = self.channels.borrow().get(&id)?.client.upgrade()?;
        let identity = client.ScriptIdentity();
        let object = self
            .clients
            .borrow()
            .iter()
            .find(|(_, candidate)| candidate.ScriptIdentity() == identity)
            .map(|(&object, _)| object)?;
        let events = client.RunTask(host);
        Some((object, client, events))
    }

    /// The bootstrap callback's arguments for one event: (object id, state,
    /// kind, ...).
    pub fn EventArguments(
        object: u64,
        client: &dyn NetworkChannelClient,
        event: ChannelEvent,
    ) -> Vec<HostValue> {
        let mut arguments = vec![HostValue::Number(object as f64), Snapshot(client)];
        match event {
            ChannelEvent::Simple(event_type) => {
                arguments.push(HostValue::String("event".into()));
                arguments.push(HostValue::String(event_type.into()));
            }
            ChannelEvent::Message {
                event_type,
                data,
                origin,
                last_event_id,
            } => {
                arguments.push(HostValue::String("message".into()));
                arguments.push(HostValue::String(event_type));
                let (data, blob) = match data {
                    ChannelMessageData::Text(text) => (HostValue::String(text), false),
                    ChannelMessageData::Blob(bytes) => (HostValue::Bytes(bytes.into()), true),
                    ChannelMessageData::ArrayBuffer(bytes) => (HostValue::Bytes(bytes.into()), false),
                };
                arguments.push(data);
                arguments.push(HostValue::String(origin));
                arguments.push(HostValue::String(last_event_id));
                arguments.push(HostValue::Boolean(blob));
            }
            ChannelEvent::Close {
                was_clean,
                code,
                reason,
            } => {
                arguments.push(HostValue::String("close".into()));
                arguments.push(HostValue::Boolean(was_clean));
                arguments.push(HostValue::Number(f64::from(code)));
                arguments.push(HostValue::String(reason));
            }
        }
        arguments
    }

    /// After a task: a client whose channel ended leaves the table.
    pub fn FinishTask(&self, object: u64) {
        self.Release(object);
    }

    /// WorkerGlobalScope::Dispose: every client's ContextDestroyed.
    pub fn Dispose(&self, host: &WorkerChannelHost<'_>) {
        let clients: Vec<Rc<dyn NetworkChannelClient>> =
            std::mem::take(&mut *self.clients.borrow_mut()).into_values().collect();
        for client in clients {
            client.ContextDestroyed(host);
        }
        self.channels.borrow_mut().clear();
        self.posted.lock().expect("worker network tasks").clear();
    }
}
