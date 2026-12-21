//! MessageChannel, MessagePort and MessageEvent behind their generated
//! traits (idl/message_channel.idl, message_port.idl, message_event.idl,
//! message_event_init.idl, post_message_options.idl and
//! structured_serialize_options.idl; Chromium core/messaging/
//! message_channel.cc, message_port.cc and core/events/message_event.cc at
//! 6c1d401f).
//!
//! Within one agent: the mojo message pipe of MessagePortDescriptorPair is a
//! pair of [`PipeEnd`]s, each holding the messages the other end posted. A
//! transfer list moves ports and ArrayBuffers (PostMessageHelper::
//! SerializeMessageByMove): a transferred port gives up its pipe end
//! (Disentangle), which travels with the message and is entangled with a
//! new port of the receiving Window (MessagePort::EntanglePorts, the
//! MessageEvent's ports); transferred ArrayBuffers are detached and their
//! contents travel in the serialized value. A transferred port the message
//! value itself holds is written by its index among the transferred ports
//! (kMessagePortTag) and read back as the MessageEvent's port of that index
//! (DeserializeOptions::message_ports); a dedicated worker's realm does not
//! read it yet (its message fails to deserialize). A port that
//! moves to a dedicated worker leaves its pipe end bridged ([`PortBridge`])
//! to a cross-thread pipe (`workers::port_bridge`).
//!
//! Routed (the facade's `dom_bindings/window_store/messaging.rs`). The Window's wrapper store holds the ports and
//! channels (EventTargets from `CreateEventTarget`) and the MessageEvents
//! (`BindConstructedEvent`). Message delivery is a Window task the facade
//! posts on the posted-message task source (TaskType::kPostedMessage, the
//! port's `accept_message_task_runner_`): [`MessagePort::PostMessage`]
//! returns the receiving port when the message can be accepted (one task
//! per message), [`MessagePort::Start`] the number of messages queued
//! before start(); each task runs [`MessagePort::TakeMessageEvent`] and
//! dispatches the event at the port's EventTarget
//! (MessagePort::DispatchMessageEvent). Closing a port disconnects its
//! peer, which then closes itself (MessagePort::OnConnectionError, a task
//! the facade posts for the returned peer).

use crate::idl::{self, MessageChannelImpl, MessageEventImpl, MessagePortImpl};
use crate::script_value::{host, value};
use crate::wrapper_store::FetchBindingsHost;
use interaction::script::{
    ScriptInvocation, ScriptNativeObject, SerializedScriptValue, Value,
};
use interaction::events::{
    EventClock, EventInit as NativeEventInit, EventRef, EventTarget, MessageEvent,
};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::{Rc, Weak},
};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult, ScriptException};

/// One message in a pipe (BlinkTransferableMessage): the serialized value
/// and the ports transferred with it.
struct PortMessage {
    message: Rc<dyn SerializedScriptValue>,
    ports: Vec<MessagePortChannel>,
}

/// One end of a port's message pipe (the MessagePortDescriptor's mojo
/// handle): the messages the other end posted that are not dispatched yet,
/// the other end, and the port currently entangled with this end (none
/// while the end travels in a message).
struct PipeEnd {
    queue: RefCell<VecDeque<PortMessage>>,
    peer: RefCell<Weak<PipeEnd>>,
    owner: RefCell<Weak<MessagePort>>,
    /// Set while this end is bridged to a pipe that crosses to another
    /// thread (a port transferred to or from a dedicated worker): what the
    /// peer posts is forwarded instead of queued.
    bridge: RefCell<Option<Rc<PortBridge>>>,
}

impl PipeEnd {
    fn Pair() -> (Rc<Self>, Rc<Self>) {
        let first = Rc::new(Self {
            queue: RefCell::new(VecDeque::new()),
            peer: RefCell::new(Weak::new()),
            owner: RefCell::new(Weak::new()),
            bridge: RefCell::new(None),
        });
        let second = Rc::new(Self {
            queue: RefCell::new(VecDeque::new()),
            peer: RefCell::new(Rc::downgrade(&first)),
            owner: RefCell::new(Weak::new()),
            bridge: RefCell::new(None),
        });
        *first.peer.borrow_mut() = Rc::downgrade(&second);
        (first, second)
    }
}

/// The far side of a pipe end bridged to another thread. Chromium's mojo
/// pipe is one pipe whichever thread each end lives on; Rechrom's Window
/// pipes are thread-confined, so an end whose port moved to a worker is
/// joined to a cross-thread pipe (`workers::cross_thread_port`): the
/// messages its peer posts are forwarded there, and the peer's closing is
/// reported there (the facade-independent half of `workers::port_bridge`).
pub struct PortBridge {
    /// A message the entangled peer posted, with the channels transferred
    /// with it.
    pub forward: Box<dyn Fn(Rc<dyn SerializedScriptValue>, Vec<MessagePortChannel>)>,
    /// The entangled peer closed (MessagePort::close disconnects the pipe).
    pub closed: Box<dyn Fn()>,
}

/// A Window pipe end bridged to a cross-thread pipe: the messages arriving
/// from the other thread are queued on its peer port here.
pub struct BridgedPipeEnd(Rc<PipeEnd>);

impl BridgedPipeEnd {
    /// A message from the other thread (the remote connector's Accept):
    /// queued on the entangled peer. Returns the peer's port when it is
    /// started, whose Window runs one accept task for it.
    pub fn Deliver(
        &self,
        message: Rc<dyn SerializedScriptValue>,
        ports: Vec<MessagePortChannel>,
    ) -> Option<Rc<MessagePort>> {
        let peer = self.0.peer.borrow().upgrade()?;
        peer.queue.borrow_mut().push_back(PortMessage { message, ports });
        let receiver = peer
            .owner
            .borrow()
            .upgrade()
            .filter(|port| port.started.get() && !port.closed.get());
        receiver
    }
    /// The other thread's end closed (mojo's peer-closed signal): the pipe
    /// disconnects. Returns the peer's port, whose Window delivers its
    /// connection error (MessagePort::OnConnectionError).
    pub fn Disconnect(&self) -> Option<Rc<MessagePort>> {
        let bridge = self.0.bridge.borrow_mut().take();
        drop(bridge);
        self.0.queue.borrow_mut().clear();
        let peer = std::mem::take(&mut *self.0.peer.borrow_mut()).upgrade()?;
        *peer.peer.borrow_mut() = Weak::new();
        let port = peer.owner.borrow().upgrade();
        port
    }
}

impl MessagePortChannel {
    /// Bridge this disentangled channel's end to another thread: the
    /// messages its peer already posted and every later one go to
    /// `bridge.forward`.
    pub fn Bridge(self, bridge: PortBridge) -> BridgedPipeEnd {
        let MessagePortChannel(end) = self;
        let bridge = Rc::new(bridge);
        *end.bridge.borrow_mut() = Some(bridge.clone());
        let queued = std::mem::take(&mut *end.queue.borrow_mut());
        for message in queued {
            (bridge.forward)(message.message, message.ports);
        }
        if end.peer.borrow().strong_count() == 0 {
            (bridge.closed)();
        }
        BridgedPipeEnd(end)
    }
    /// A new Window pipe for a port arriving from another thread: the
    /// returned channel is entangled with the new port, the bridged end
    /// joins the pipe to `bridge`.
    pub fn NewBridged(bridge: PortBridge) -> (MessagePortChannel, BridgedPipeEnd) {
        let (local, bridged) = PipeEnd::Pair();
        *bridged.bridge.borrow_mut() = Some(Rc::new(bridge));
        (MessagePortChannel(local), BridgedPipeEnd(bridged))
    }
}

/// MessagePortChannel (core/messaging/message_port_channel.h): a
/// disentangled port's pipe end, moving with its message until
/// MessagePort::EntanglePorts entangles a new port with it in the receiving
/// context. Messages the other end posts meanwhile wait in the end.
pub struct MessagePortChannel(Rc<PipeEnd>);

/// A task a port asks its own Window to run (the port's
/// `accept_message_task_runner_`, TaskType::kPostedMessage).
pub enum PortTask {
    /// MessagePort::Accept of the oldest queued message.
    Accept(Rc<MessagePort>),
    /// MessagePort::OnConnectionError after the peer closed.
    ConnectionError(Rc<MessagePort>),
}

/// Posts a [`PortTask`] on the Window that owns the port.
pub type PortTaskRunner = Rc<dyn Fn(PortTask)>;

/// MessagePort (message_port.h) over its end of the message pipe.
pub struct MessagePort {
    target: Rc<EventTarget>,
    /// The pipe end this port is entangled with (`connector_`); `None`
    /// once the port was transferred (IsNeutered).
    end: RefCell<Option<Rc<PipeEnd>>>,
    /// The port's Window task runner (bound by the facade when the port is
    /// created in that Window).
    task_runner: RefCell<Option<PortTaskRunner>>,
    started: Cell<bool>,
    closed: Cell<bool>,
}

impl MessagePort {
    fn Create(store: &dyn FetchBindingsHost) -> IDLResult<(Rc<Self>, u64)> {
        let id = store.Allocate();
        // A port's listener records live in the facade's host graph.
        let target = store.CreateEventTarget(id).ok_or(IDLException::NotImplemented)?;
        let port = Rc::new(Self {
            target,
            end: RefCell::new(None),
            task_runner: RefCell::new(None),
            started: Cell::new(false),
            closed: Cell::new(false),
        });
        store.StoreAt(id, port.clone());
        Ok((port, id))
    }
    /// MessagePort::Entangle(port_descriptor) (message_port.cc:232-254).
    fn Entangle(self: &Rc<Self>, end: Rc<PipeEnd>) {
        *end.owner.borrow_mut() = Rc::downgrade(self);
        // The other end is already gone: the connector reports the error
        // and the port closes (MessagePort::OnConnectionError).
        if end.peer.borrow().strong_count() == 0 {
            self.closed.set(true);
        }
        *self.end.borrow_mut() = Some(end);
        interaction::script::PendingActivityMayHaveChanged();
    }
    pub fn Target(&self) -> &Rc<EventTarget> {
        &self.target
    }
    /// Binds the port's Window task runner (`accept_message_task_runner_`).
    pub fn BindTaskRunner(&self, runner: PortTaskRunner) {
        self.task_runner.borrow_mut().get_or_insert(runner);
    }
    /// The port's Window task runner, once bound.
    pub fn TaskRunner(&self) -> Option<PortTaskRunner> {
        self.task_runner.borrow().clone()
    }
    /// MessagePort::IsNeutered: the port was transferred.
    pub fn IsNeutered(&self) -> bool {
        self.end.borrow().is_none()
    }
    /// MessagePort::IsEntangled.
    pub fn IsEntangled(&self) -> bool {
        !self.closed.get() && !self.IsNeutered()
    }
    /// MessagePort::Disentangle (message_port.cc:170-182): the port gives
    /// up its pipe end, which becomes the transferred channel.
    fn Disentangle(&self) -> Option<MessagePortChannel> {
        let end = self.end.borrow_mut().take()?;
        *end.owner.borrow_mut() = Weak::new();
        Some(MessagePortChannel(end))
    }
    /// MessagePort::DisentanglePorts (message_port.cc): a neutered port
    /// cannot be transferred; the others give up their pipe ends.
    pub fn DisentanglePorts(ports: &[Rc<MessagePort>]) -> IDLResult<Vec<MessagePortChannel>> {
        if let Some(index) = ports.iter().position(|port| port.IsNeutered()) {
            return Err(IDLException::DOM(
                "DataCloneError",
                format!("Port at index {index} is already neutered."),
            ));
        }
        Ok(ports.iter().filter_map(|port| port.Disentangle()).collect())
    }
    /// MessagePort::EntanglePorts (message_port.cc): a new port of the
    /// receiving context `store` for each transferred channel, as
    /// MessageEvent.ports values. The new ports are returned so the facade
    /// binds their Window task runner.
    pub fn EntanglePorts(
        store: &dyn FetchBindingsHost,
        channels: Vec<MessagePortChannel>,
    ) -> (Vec<Rc<MessagePort>>, Vec<Value>) {
        let mut ports = Vec::with_capacity(channels.len());
        let mut values = Vec::with_capacity(channels.len());
        for MessagePortChannel(end) in channels {
            let Ok((port, id)) = Self::Create(store) else {
                continue;
            };
            port.Entangle(end);
            store.Trace(port.clone() as Rc<dyn ScriptNativeObject>);
            values.push(value(HostValue::Object(HostObjectRef { id })));
            ports.push(port);
        }
        (ports, values)
    }
    /// MessagePort::postMessage (message_port.cc:102-168): serialize with
    /// the transfer list (PostMessageHelper::SerializeMessageByMove), refuse
    /// the source port in it, disentangle the transferred ports and queue
    /// the message on the entangled end. Returns the receiving port when it
    /// is started (its Window runs one accept task); a pipe whose other end
    /// is gone drops the message.
    pub fn PostMessage(
        &self,
        invocation: &dyn ScriptInvocation,
        message: HostValue,
        transfer: Vec<HostValue>,
        port_of: &dyn Fn(&HostValue) -> Option<Rc<MessagePort>>,
    ) -> IDLResult<(Option<Rc<MessagePort>>, Vec<Rc<MessagePort>>)> {
        if !self.IsEntangled() {
            return Ok((None, Vec::new()));
        }
        let (serialized, ports) = SerializeMessageByMove(invocation, message, transfer, port_of)?;
        if let Some(index) = ports.iter().position(|port| std::ptr::eq(port.as_ref(), self)) {
            return Err(IDLException::DOM(
                "DataCloneError",
                format!("Port at index {index} contains the source port."),
            ));
        }
        let channels = Self::DisentanglePorts(&ports)?;
        let Some(end) = self.end.borrow().clone() else {
            return Ok((None, ports));
        };
        let peer = end.peer.borrow().upgrade();
        let Some(peer) = peer else {
            return Ok((None, ports));
        };
        // The peer end is bridged to another thread: the message goes there.
        let bridge = peer.bridge.borrow().clone();
        if let Some(bridge) = bridge {
            (bridge.forward)(serialized, channels);
            return Ok((None, ports));
        }
        peer.queue.borrow_mut().push_back(PortMessage {
            message: serialized,
            ports: channels,
        });
        let receiver = peer
            .owner
            .borrow()
            .upgrade()
            .filter(|port| port.started.get() && !port.closed.get());
        Ok((receiver, ports))
    }
    /// MessagePort::start (message_port.cc:184-195): the connector starts
    /// receiving; every queued message becomes an accept task. Returns how
    /// many tasks to post.
    pub fn Start(&self) -> usize {
        if !self.IsEntangled() || self.started.get() {
            return 0;
        }
        self.started.set(true);
        interaction::script::PendingActivityMayHaveChanged();
        self.end
            .borrow()
            .as_ref()
            .map_or(0, |end| end.queue.borrow().len())
    }
    /// MessagePort::close (message_port.cc:197-208): disconnect from the
    /// pipe and drop the queue. Returns the port entangled with the other
    /// end, whose connection error its Window delivers as a task
    /// ([`Self::OnConnectionError`]).
    pub fn Close(&self) -> Option<Rc<MessagePort>> {
        if self.closed.get() {
            return None;
        }
        self.closed.set(true);
        let end = self.end.borrow().clone()?;
        end.queue.borrow_mut().clear();
        let peer = std::mem::take(&mut *end.peer.borrow_mut()).upgrade()?;
        *peer.peer.borrow_mut() = Weak::new();
        // A peer bridged to another thread reports the closing there.
        let bridge = peer.bridge.borrow_mut().take();
        if let Some(bridge) = bridge {
            (bridge.closed)();
        }
        let port = peer.owner.borrow().upgrade();
        port
    }
    /// MessagePort::OnConnectionError (message_port.cc:210-218): the peer
    /// went away, so this port closes (the close event is behind the
    /// disabled MessagePortCloseEvent feature).
    pub fn OnConnectionError(&self) {
        let _ = self.Close();
    }
    /// One accept task: MessagePort::Accept -> DispatchMessageEvent ->
    /// CreateMessageEvent (message_port.cc:347-472) for the oldest queued
    /// message, `None` when the port closed meanwhile. The transferred
    /// ports are entangled with new ports of `store` (the port's Window)
    /// and returned with the event; the facade dispatches the event at
    /// [`Self::Target`].
    pub fn TakeMessageEvent(
        &self,
        store: &dyn FetchBindingsHost,
        clock: &dyn EventClock,
    ) -> Option<(EventRef, Vec<Rc<MessagePort>>)> {
        if self.closed.get() || !self.started.get() {
            return None;
        }
        let end = self.end.borrow().clone()?;
        let message = end.queue.borrow_mut().pop_front()?;
        let (ports, values) = Self::EntanglePorts(store, message.ports);
        let event = MessageEvent::CreateSerialized(message.message, values, clock);
        Some((EventRef::FromShared(Rc::new(RefCell::new(event))), ports))
    }
    /// MessagePort::HasPendingActivity (message_port.cc:256-267): a started,
    /// entangled port roots its wrapper.
    pub fn HasPendingActivity(&self) -> bool {
        self.started.get() && self.IsEntangled()
    }
}

/// PostMessageHelper::SerializeMessageByMove (core/messaging/
/// post_message_helper.cc) with SerializedScriptValue::ExtractTransferables
/// (serialized_script_value.cc): the transfer list splits into MessagePorts
/// (a port listed twice is a DataCloneError) and ArrayBuffers, then the
/// message is serialized and the buffers are detached into it. Returns the
/// serialized message and the ports to disentangle.
pub fn SerializeMessageByMove(
    invocation: &dyn ScriptInvocation,
    message: HostValue,
    transfer: Vec<HostValue>,
    port_of: &dyn Fn(&HostValue) -> Option<Rc<MessagePort>>,
) -> IDLResult<(Rc<dyn SerializedScriptValue>, Vec<Rc<MessagePort>>)> {
    let mut ports: Vec<Rc<MessagePort>> = Vec::new();
    let mut port_values = Vec::new();
    let mut others = Vec::new();
    for (index, item) in transfer.into_iter().enumerate() {
        if let Some(port) = port_of(&item) {
            if ports.iter().any(|earlier| Rc::ptr_eq(earlier, &port)) {
                return Err(IDLException::DOM(
                    "DataCloneError",
                    format!("Message port at index {index} is a duplicate of an earlier port."),
                ));
            }
            ports.push(port);
            port_values.push(value(item));
        } else {
            others.push(value(item));
        }
    }
    // The ports lead the platform transferables, so a MessagePort the
    // value holds is written with its index among `ports`
    // (V8ScriptValueSerializer::WriteDOMObject's kMessagePortTag, the
    // receiver's MessageEvent.ports); ImageBitmaps and the ArrayBuffers
    // follow.
    let transferables = port_values.into_iter().chain(others).collect::<Vec<_>>();
    let serialized = invocation
        .SerializeWithTransfer(&value(message), &transferables)
        .map_err(|error| {
            IDLException::Script(ScriptException {
                thrown: Some(host(&error)),
                exception: None,
            })
        })?;
    Ok((serialized, ports))
}

impl ScriptNativeObject for MessagePort {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "MessagePort"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
    /// MessagePort is ActiveScriptWrappable (message_port.h).
    fn IsActiveScriptWrappable(&self) -> bool {
        true
    }
    /// MessagePort::HasPendingActivity, asked between host calls: a pipe
    /// end that is borrowed is mid-transfer and still counts as entangled.
    fn HasPendingActivity(&self) -> bool {
        self.started.get()
            && !self.closed.get()
            && self.end.try_borrow().map_or(true, |end| end.is_some())
    }
}

/// MessageChannel (message_channel.h): its two entangled ports.
pub struct MessageChannel {
    port1: Rc<MessagePort>,
    port1_id: u64,
    port2: Rc<MessagePort>,
    port2_id: u64,
}

impl ScriptNativeObject for MessageChannel {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "MessageChannel"
    }
    // message_channel.cc:45-49 MessageChannel::Trace.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.port1.clone() as Rc<dyn ScriptNativeObject>);
        visit(self.port2.clone() as Rc<dyn ScriptNativeObject>);
    }
}

/// The generated interfaces this module binds.
pub fn IsMessaging(interface: &str) -> bool {
    matches!(interface, "MessageChannel" | "MessagePort" | "MessageEvent")
}

/// Whether wrapper `receiver` of the Window store is a `interface`.
pub fn MessagingImplements(store: &dyn FetchBindingsHost, interface: &str, receiver: u64) -> bool {
    match interface {
        "MessageEvent" => store
            .BoundEvent(receiver)
            .is_some_and(|event| event.borrow().InterfaceName() == "MessageEvent"),
        "MessageChannel" | "MessagePort" => store
            .ScriptObject(receiver)
            .is_some_and(|object| object.ScriptInterfaceName() == interface),
        _ => false,
    }
}

/// What one messaging member asks the facade to post after it returns.
#[derive(Default)]
pub struct MessagingTasks {
    /// One accept task per entry (a port may repeat).
    pub accept: Vec<Rc<MessagePort>>,
    /// Ports whose entangled peer closed (OnConnectionError tasks).
    pub disconnected: Vec<Rc<MessagePort>>,
    /// Ports created in this Window (their task runner is the Window's).
    pub created: Vec<Rc<MessagePort>>,
    /// Ports transferred away (no longer pending activity).
    pub neutered: Vec<Rc<MessagePort>>,
}

/// The receiver of one generated messaging member: wrapper `receiver` of
/// the Window's store (0 for a constructor) in the current script
/// invocation ([CallWith=ScriptState]).
pub struct MessagingBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub invocation: &'a dyn ScriptInvocation,
    pub receiver: u64,
    pub tasks: MessagingTasks,
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

impl MessagingBinding<'_> {
    fn Native<T: Any>(&self) -> IDLResult<Rc<T>> {
        let object: Rc<dyn Any> = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        object.downcast::<T>().map_err(|_| Illegal())
    }
    fn Event(&self) -> IDLResult<Rc<RefCell<MessageEvent>>> {
        self.store
            .BoundEvent(self.receiver)
            .and_then(|event| event.Typed::<MessageEvent>())
            .ok_or_else(Illegal)
    }
    /// Trace the MessageEvent's script values on its own wrapper (the
    /// receiver, BoundEvents' id), as MessageEvent::Create does after
    /// BindConstructedEvent: a dispatched event (a posted or MessagePort
    /// message) is otherwise unknown to the wrapper store, which would
    /// trace it on a fresh id whose binding cell nothing retains, so the
    /// cached data and the source would lose their only strong edge
    /// (message_event.cc:474-483 Trace runs on the event's one wrapper).
    fn TraceEvent(&self, typed: &Rc<RefCell<MessageEvent>>) {
        if self.store.ScriptObject(self.receiver).is_none() {
            self.store.StoreAt(self.receiver, typed.clone());
        }
        self.store.Trace(typed.clone() as Rc<dyn ScriptNativeObject>);
    }
    fn Post(&mut self, message: HostValue, transfer: Vec<HostValue>) -> IDLResult<()> {
        let port = self.Native::<MessagePort>()?;
        let store = self.store;
        // The transfer list's MessagePorts: wrappers of this Window, or a
        // lent native owner of another realm's wrapper.
        let port_of = |value: &HostValue| -> Option<Rc<MessagePort>> {
            match value {
                HostValue::Object(object) => {
                    let native: Rc<dyn Any> = store.ScriptObject(object.id)?;
                    native.downcast::<MessagePort>().ok()
                }
                HostValue::Retained(..) => {
                    webapi_bindings::native_reference::RetainedNativeOwner::<MessagePort>(value)
                }
                _ => None,
            }
        };
        let (receiver, transferred) =
            port.PostMessage(self.invocation, message, transfer, &port_of)?;
        if let Some(peer) = receiver {
            self.tasks.accept.push(peer);
        }
        self.tasks.neutered.extend(transferred);
        Ok(())
    }
    fn ObjectValue(value: &Value) -> Option<HostObjectRef> {
        match host(value) {
            HostValue::Object(object) => Some(object),
            _ => None,
        }
    }
}

// cpp: third_party/blink/renderer/core/messaging/message_channel.cc
impl MessageChannelImpl for MessagingBinding<'_> {
    /// MessageChannel::MessageChannel (message_channel.cc:33-43): two ports
    /// entangled with each other.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        let (port1, port1_id) = MessagePort::Create(self.store)?;
        let (port2, port2_id) = MessagePort::Create(self.store)?;
        // MessagePortDescriptorPair: one pipe, one end per port.
        let (end1, end2) = PipeEnd::Pair();
        port1.Entangle(end1);
        port2.Entangle(end2);
        self.tasks.created.push(port1.clone());
        self.tasks.created.push(port2.clone());
        let channel = Rc::new(MessageChannel {
            port1,
            port1_id,
            port2,
            port2_id,
        });
        let id = self.store.Allocate();
        self.store.StoreAt(id, channel.clone());
        self.store.Trace(channel);
        Ok(HostObjectRef { id })
    }
    fn port1(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Native::<MessageChannel>()?.port1_id,
        })
    }
    fn port2(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Native::<MessageChannel>()?.port2_id,
        })
    }
}

// cpp: third_party/blink/renderer/core/messaging/message_port.cc
impl MessagePortImpl for MessagingBinding<'_> {
    /// postMessage(message, transfer) (message_port.cc:92-100).
    fn postMessage(&mut self, message: HostValue, transfer: Vec<HostValue>) -> IDLResult<()> {
        self.Post(message, transfer)
    }
    /// postMessage(message, options) (message_port.cc:102-168).
    fn postMessage_1(
        &mut self,
        message: HostValue,
        options: idl::PostMessageOptions,
    ) -> IDLResult<()> {
        self.Post(message, options.transfer)
    }
    fn start(&mut self) -> IDLResult<()> {
        let port = self.Native::<MessagePort>()?;
        for _ in 0..port.Start() {
            self.tasks.accept.push(port.clone());
        }
        Ok(())
    }
    fn close(&mut self) -> IDLResult<()> {
        let port = self.Native::<MessagePort>()?;
        if let Some(peer) = port.Close() {
            self.tasks.disconnected.push(peer);
        }
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/events/message_event.cc
impl MessageEventImpl for MessagingBinding<'_> {
    /// MessageEvent::data (message_event.cc:329-407).
    fn data(&self) -> IDLResult<HostValue> {
        let typed = self.Event()?;
        let event = typed.borrow();
        let data = event.Data(self.invocation).map_err(|error| {
            IDLException::Script(ScriptException {
                thrown: Some(host(&error)),
                exception: None,
            })
        })?;
        // A deserialized value is cached per world and traced.
        self.TraceEvent(&typed);
        Ok(host(&data))
    }
    fn originForBindings(&self) -> IDLResult<DOMString> {
        let typed = self.Event()?;
        let event = typed.borrow();
        Ok(DOMString::Text(event.originForBindings().into()))
    }
    fn lastEventId(&self) -> IDLResult<DOMString> {
        let typed = self.Event()?;
        let event = typed.borrow();
        Ok(DOMString::Text(event.lastEventId().into()))
    }
    fn source(&self) -> IDLResult<Option<HostObjectRef>> {
        let typed = self.Event()?;
        let event = typed.borrow();
        Ok(event.source().as_ref().and_then(Self::ObjectValue))
    }
    /// MessageEvent::ports (message_event.cc:438-445; the binding freezes
    /// the array, [CachedAttribute=isPortsDirty]).
    fn ports(&self) -> IDLResult<Vec<HostObjectRef>> {
        let typed = self.Event()?;
        let event = typed.borrow();
        Ok(event.ports().iter().filter_map(Self::ObjectValue).collect())
    }
    /// MessageEvent::initMessageEvent (message_event.cc:243-269).
    #[allow(clippy::too_many_arguments)]
    fn initMessageEvent(
        &mut self,
        kind: DOMString,
        bubbles: bool,
        cancelable: bool,
        data: HostValue,
        origin: DOMString,
        last_event_id: DOMString,
        source: Option<HostObjectRef>,
        ports: Vec<HostObjectRef>,
    ) -> IDLResult<()> {
        let typed = self.Event()?;
        typed.borrow_mut().initMessageEvent(
            kind.ToText(),
            bubbles,
            cancelable,
            value(data),
            origin.ToText(),
            last_event_id.ToText(),
            source.map(|source| value(HostValue::Object(source))),
            ports
                .into_iter()
                .map(|port| value(HostValue::Object(port)))
                .collect(),
        );
        self.TraceEvent(&typed);
        Ok(())
    }
    /// MessageEvent::Create(type, initializer) (message_event.cc:93-125,
    /// 232-241): null / undefined data stays empty; IsValidSource holds
    /// for the only sources Rechrom has (a MessagePort or the Window).
    fn Constructor(
        &mut self,
        kind: DOMString,
        init: idl::MessageEventInit,
    ) -> IDLResult<HostObjectRef> {
        let clock: Rc<dyn EventClock> = self.store.Clock().ok_or_else(Illegal)?;
        let data = match init.data {
            HostValue::Null(_) | HostValue::Undefined(_) => None,
            data => Some(value(data)),
        };
        let event = MessageEvent::WithInitializer(
            kind.ToText(),
            &NativeEventInit {
                bubbles: init.bubbles,
                cancelable: init.cancelable,
                composed: init.composed,
            },
            data,
            init.origin.ToText(),
            init.lastEventId.ToText(),
            init.source.map(|source| value(HostValue::Object(source))),
            init.ports
                .into_iter()
                .map(|port| value(HostValue::Object(port)))
                .collect(),
            init.userActivation
                .map(|activation| value(HostValue::Object(activation))),
            clock.as_ref(),
        );
        let typed = Rc::new(RefCell::new(event));
        let native = EventRef::FromShared(typed.clone());
        let id = self.store.BindConstructedEvent(&native);
        self.store.StoreAt(id, typed.clone());
        self.store.Trace(typed);
        Ok(HostObjectRef { id })
    }
}

/// Dispatch `member` of the generated messaging `interface` on wrapper
/// `binding.receiver`. `None` when the interface binds no such member.
pub fn DispatchMessaging(
    binding: &mut MessagingBinding<'_>,
    interface: &str,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "MessageChannel" => idl::DispatchMessageChannel(binding, operation, member, arguments),
        "MessagePort" => idl::DispatchMessagePort(binding, operation, member, arguments),
        "MessageEvent" => idl::DispatchMessageEvent(binding, operation, member, arguments),
        _ => None,
    }
}
