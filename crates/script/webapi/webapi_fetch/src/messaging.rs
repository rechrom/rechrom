//! MessageChannel, MessagePort and MessageEvent behind their generated
//! traits (idl/message_channel.idl, message_port.idl, message_event.idl,
//! message_event_init.idl, post_message_options.idl and
//! structured_serialize_options.idl; Chromium core/messaging/
//! message_channel.cc, message_port.cc and core/events/message_event.cc at
//! 6c1d401f).
//!
//! Same-realm only, as window_webidl.js today: the two ports of a channel
//! live in one Window and are entangled directly (the mojo message pipe of
//! MessagePortDescriptorPair is the receiving port's queue). Transferring
//! objects (ports included) is not supported: a non-empty transfer list is
//! a DataCloneError after Blink's own "contains the source port" check.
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

/// MessagePort (message_port.h) over its entangled peer.
pub struct MessagePort {
    target: Rc<EventTarget>,
    /// The entangled port (`connector_`'s other end); empty once either
    /// side closed.
    entangled: RefCell<Weak<MessagePort>>,
    /// The messages the peer posted that this port has not dispatched yet
    /// (the pipe's queue; drained by the accept tasks once started).
    queue: RefCell<VecDeque<Rc<dyn SerializedScriptValue>>>,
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
            entangled: RefCell::new(Weak::new()),
            queue: RefCell::new(VecDeque::new()),
            started: Cell::new(false),
            closed: Cell::new(false),
        });
        store.StoreAt(id, port.clone());
        Ok((port, id))
    }
    pub fn Target(&self) -> &Rc<EventTarget> {
        &self.target
    }
    /// MessagePort::IsEntangled.
    pub fn IsEntangled(&self) -> bool {
        !self.closed.get() && self.entangled.borrow().strong_count() > 0
    }
    /// MessagePort::postMessage (message_port.cc:102-168): serialize
    /// (SerializedScriptValue, the realm's structured clone), refuse a
    /// transfer list, and queue the message on the entangled port. Returns
    /// the receiving port when it is started (the facade posts one accept
    /// task for it); a detached or closed pair drops the message.
    pub fn PostMessage(
        &self,
        invocation: &dyn ScriptInvocation,
        message: HostValue,
        transfer: Vec<HostValue>,
        is_self: &dyn Fn(&HostValue) -> bool,
    ) -> IDLResult<Option<Rc<MessagePort>>> {
        if !self.IsEntangled() {
            return Ok(None);
        }
        let serialized = invocation
            .SerializeForStorage(&value(message))
            .map_err(|error| {
                IDLException::Script(ScriptException {
                    thrown: Some(host(&error)),
                    exception: None,
                })
            })?;
        if let Some(index) = transfer.iter().position(is_self) {
            return Err(IDLException::DOM(
                "DataCloneError",
                format!("Port at index {index} contains the source port."),
            ));
        }
        if !transfer.is_empty() {
            return Err(IDLException::DOM(
                "DataCloneError",
                "Transferable objects are not supported",
            ));
        }
        let Some(peer) = self.entangled.borrow().upgrade() else {
            return Ok(None);
        };
        if peer.closed.get() {
            return Ok(None);
        }
        peer.queue.borrow_mut().push_back(serialized);
        Ok(peer.started.get().then_some(peer.clone()))
    }
    /// MessagePort::start (message_port.cc:184-195): the connector starts
    /// receiving; every queued message becomes an accept task. Returns how
    /// many tasks to post.
    pub fn Start(&self) -> usize {
        if !self.IsEntangled() || self.started.get() {
            return 0;
        }
        self.started.set(true);
        self.queue.borrow().len()
    }
    /// MessagePort::close (message_port.cc:197-208): disentangle and drop
    /// the queue. Returns the former peer, whose connection error the
    /// facade delivers as a task ([`Self::OnConnectionError`]).
    pub fn Close(&self) -> Option<Rc<MessagePort>> {
        if self.closed.get() {
            return None;
        }
        self.closed.set(true);
        self.queue.borrow_mut().clear();
        let peer = std::mem::take(&mut *self.entangled.borrow_mut()).upgrade();
        peer
    }
    /// MessagePort::OnConnectionError (message_port.cc:210-218): the peer
    /// went away, so this port closes (the close event is behind the
    /// disabled MessagePortCloseEvent feature).
    pub fn OnConnectionError(&self) {
        let _ = self.Close();
    }
    /// One accept task: MessagePort::Accept -> DispatchMessageEvent ->
    /// CreateMessageEvent (message_port.cc:347-472) for the oldest queued
    /// message, `None` when the port closed meanwhile. The facade
    /// dispatches the returned event at [`Self::Target`].
    pub fn TakeMessageEvent(&self, clock: &dyn EventClock) -> Option<EventRef> {
        if self.closed.get() || !self.started.get() {
            return None;
        }
        let message = self.queue.borrow_mut().pop_front()?;
        let event = MessageEvent::CreateSerialized(message, Vec::new(), clock);
        Some(EventRef::FromShared(Rc::new(RefCell::new(event))))
    }
    /// MessagePort::HasPendingActivity (message_port.cc:256-267): a started,
    /// entangled port roots its wrapper.
    pub fn HasPendingActivity(&self) -> bool {
        self.started.get() && self.IsEntangled()
    }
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
        let receiver = self.receiver;
        let is_self = |value: &HostValue| matches!(value, HostValue::Object(object) if object.id == receiver);
        if let Some(peer) = port.PostMessage(self.invocation, message, transfer, &is_self)? {
            self.tasks.accept.push(peer);
        }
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
        *port1.entangled.borrow_mut() = Rc::downgrade(&port2);
        *port2.entangled.borrow_mut() = Rc::downgrade(&port1);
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
