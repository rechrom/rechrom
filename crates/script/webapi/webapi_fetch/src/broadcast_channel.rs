//! BroadcastChannel behind its generated `BroadcastChannelImpl`
//! (idl/broadcast_channel.idl; Chromium modules/broadcastchannel/
//! broadcast_channel.cc at 6c1d401f) and the process-wide channel provider
//! its connections join (Chromium's BroadcastChannelProvider /
//! BroadcastChannelService in the browser process, content/browser/
//! broadcast_channel/broadcast_channel_service.cc, keyed by StorageKey and
//! channel name).
//!
//! Every Window and dedicated worker of this browser process connects its
//! channels to one [`BroadcastChannelProvider`]. A posted message is the
//! SerializedScriptValue's storage bytes; the provider queues it on every
//! other connection with the same key and name, in connection order, and
//! wakes the thread that owns each one (the document thread's wake, or the
//! worker loop's). The owning thread takes the message in its own task
//! (BroadcastChannel::OnMessage, which the associated receiver runs on the
//! context's TaskType::kInternalDefault runner) and dispatches a
//! MessageEvent with the receiving context's origin. Only owned bytes cross
//! threads.

use crate::idl::BroadcastChannelImpl;
use crate::script_value::{host, value};
use crate::wrapper_store::FetchBindingsHost;
use interaction::events::EventTarget;
use interaction::script::{ScriptInvocation, ScriptNativeObject};
use javascript::javascript_runtime::HostObjectRef;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult, ScriptException};
use javascript::javascript_runtime::HostValue;

/// The wake of the thread that owns a connection (callable from any
/// thread).
pub type BroadcastWake = Arc<dyn Fn() + Send + Sync>;

/// The messages queued for one connection and its owning thread's wake
/// (the receiving end of the connection's mojo pipe).
pub struct BroadcastInbox {
    queue: Mutex<VecDeque<Arc<[u8]>>>,
    wake: Mutex<Option<BroadcastWake>>,
    closed: AtomicBool,
}

impl BroadcastInbox {
    fn new(wake: Option<BroadcastWake>) -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(VecDeque::new()),
            wake: Mutex::new(wake),
            closed: AtomicBool::new(false),
        })
    }
    fn Deliver(&self, message: Arc<[u8]>) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        self.queue
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(message);
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }
    /// The oldest message delivered to this connection.
    pub fn TakeMessage(&self) -> Option<Arc<[u8]>> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        self.queue
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
    }
    pub fn HasMessage(&self) -> bool {
        !self.closed.load(Ordering::Acquire)
            && !self
                .queue
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .is_empty()
    }
    fn Close(&self) {
        self.closed.store(true, Ordering::Release);
        self.queue
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clear();
        *self.wake.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }
}

struct Receiver {
    id: u64,
    key: String,
    name: String,
    inbox: Arc<BroadcastInbox>,
}

/// BroadcastChannelProvider / BroadcastChannelService: every connected
/// channel of the process, in connection order.
#[derive(Default)]
pub struct BroadcastChannelProvider {
    receivers: Mutex<Vec<Receiver>>,
    next_id: AtomicU64,
}

impl BroadcastChannelProvider {
    /// The browser process's provider.
    pub fn Get() -> &'static BroadcastChannelProvider {
        static PROVIDER: OnceLock<BroadcastChannelProvider> = OnceLock::new();
        PROVIDER.get_or_init(BroadcastChannelProvider::default)
    }
}

/// One channel's connection to the provider (BroadcastChannel's
/// `receiver_` / `remote_client_` pair). Dropping it disconnects.
pub struct BroadcastConnection {
    id: u64,
    key: String,
    name: String,
    inbox: Arc<BroadcastInbox>,
}

impl BroadcastConnection {
    /// BroadcastChannelProvider::ConnectToChannel for storage key `key`
    /// (the origin's serialization) and channel `name`; `wake` is the
    /// owning thread's wake.
    pub fn Connect(key: String, name: String, wake: Option<BroadcastWake>) -> Self {
        let provider = BroadcastChannelProvider::Get();
        let id = provider.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let inbox = BroadcastInbox::new(wake);
        provider
            .receivers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(Receiver {
                id,
                key: key.clone(),
                name: name.clone(),
                inbox: inbox.clone(),
            });
        Self {
            id,
            key,
            name,
            inbox,
        }
    }
    pub fn Inbox(&self) -> &Arc<BroadcastInbox> {
        &self.inbox
    }
    /// BroadcastChannelService's message delivery: every other connection
    /// with this key and name receives `message`.
    pub fn Post(&self, message: Arc<[u8]>) {
        let receivers: Vec<Arc<BroadcastInbox>> = BroadcastChannelProvider::Get()
            .receivers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .filter(|receiver| {
                receiver.id != self.id && receiver.key == self.key && receiver.name == self.name
            })
            .map(|receiver| receiver.inbox.clone())
            .collect();
        for inbox in receivers {
            inbox.Deliver(message.clone());
        }
    }
    fn Disconnect(&self) {
        self.inbox.Close();
        BroadcastChannelProvider::Get()
            .receivers
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|receiver| receiver.id != self.id);
    }
}

impl Drop for BroadcastConnection {
    fn drop(&mut self) {
        self.Disconnect();
    }
}

/// BroadcastChannel (broadcast_channel.h) of a Window.
pub struct BroadcastChannel {
    target: Rc<EventTarget>,
    name: String,
    /// The origin a delivered MessageEvent carries (`origin_->ToString()`).
    origin: String,
    connection: RefCell<Option<BroadcastConnection>>,
    /// `explicitly_closed_`: close() was called.
    explicitly_closed: Cell<bool>,
    /// The connection's cross-thread task source on the Window's task
    /// runner.
    pub(crate) source: Cell<Option<u64>>,
}

impl ScriptNativeObject for BroadcastChannel {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "BroadcastChannel"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
}

impl BroadcastChannel {
    pub fn Target(&self) -> &Rc<EventTarget> {
        &self.target
    }
    pub fn Origin(&self) -> &str {
        &self.origin
    }
    /// The connection's inbox, while connected.
    pub fn Inbox(&self) -> Option<Arc<BroadcastInbox>> {
        self.connection
            .borrow()
            .as_ref()
            .map(|connection| connection.Inbox().clone())
    }
    /// `receiver_.is_bound()`.
    pub fn IsConnected(&self) -> bool {
        self.connection.borrow().is_some()
    }
    /// BroadcastChannel::HasPendingActivity (broadcast_channel.cc): a
    /// connected channel roots its wrapper (Blink adds "with a message
    /// listener"; listener records live in the facade's host graph, so the
    /// connection alone decides here).
    pub fn HasPendingActivity(&self) -> bool {
        self.IsConnected()
    }
    /// BroadcastChannel::CloseInternal (broadcast_channel.cc): disconnect.
    pub fn CloseInternal(&self) {
        let connection = self.connection.borrow_mut().take();
        drop(connection);
    }
}

/// The storage key a context's channels connect under: its origin's
/// serialization. An opaque origin has no partition to share: its channels
/// get a key of their own (`unique`), so they reach no other context.
pub fn BroadcastKey(origin: &url::Origin, unique: usize) -> String {
    if origin.is_tuple() {
        origin.ascii_serialization()
    } else {
        format!("opaque:{unique:x}")
    }
}

/// The receiver of one generated BroadcastChannel member: wrapper
/// `receiver` of the Window's store (0 for the constructor), in the
/// Window's script invocation ([CallWith=ExecutionContext], postMessage
/// serializes).
pub struct BroadcastChannelBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub invocation: &'a dyn ScriptInvocation,
    pub receiver: u64,
    /// The Window's origin serialization and its channels' key.
    pub origin: String,
    pub key: String,
    /// The Window's document-thread wake.
    pub wake: Option<BroadcastWake>,
    /// A channel this member created (the Window glue registers its task
    /// source).
    pub created: Option<Rc<BroadcastChannel>>,
}

impl BroadcastChannelBinding<'_> {
    fn Channel(&self) -> IDLResult<Rc<BroadcastChannel>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<BroadcastChannel>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }
}

// cpp: third_party/blink/renderer/modules/broadcastchannel/broadcast_channel.cc
impl BroadcastChannelImpl for BroadcastChannelBinding<'_> {
    /// BroadcastChannel::Create / BroadcastChannel::BroadcastChannel
    /// (broadcast_channel.cc): connect to the provider under the context's
    /// storage key.
    fn Constructor(&mut self, name: DOMString) -> IDLResult<HostObjectRef> {
        let id = self.store.Allocate();
        let target = self
            .store
            .CreateEventTarget(id)
            .ok_or(IDLException::NotImplemented)?;
        let name = name.ToText();
        // A destroyed context's channel never binds its receiver.
        let connection = (!self.store.IsContextDestroyed()).then(|| {
            BroadcastConnection::Connect(self.key.clone(), name.clone(), self.wake.clone())
        });
        let channel = Rc::new(BroadcastChannel {
            target,
            name,
            origin: self.origin.clone(),
            connection: RefCell::new(connection),
            explicitly_closed: Cell::new(false),
            source: Cell::new(None),
        });
        self.store.StoreAt(id, channel.clone());
        self.store.Trace(channel.clone());
        self.created = Some(channel);
        Ok(HostObjectRef { id })
    }
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Channel()?.name.clone()))
    }
    /// BroadcastChannel::postMessage (broadcast_channel.cc): an explicitly
    /// closed channel throws, an otherwise unbound one ignores the call;
    /// the message is serialized in the caller's realm and sent to the
    /// other connections (PostMessageInternal).
    fn postMessage(&mut self, message: HostValue) -> IDLResult<()> {
        let channel = self.Channel()?;
        if !channel.IsConnected() {
            if channel.explicitly_closed.get() {
                return Err(IDLException::DOM("InvalidStateError", "Channel is closed"));
            }
            return Ok(());
        }
        // Serialization may run author getters (which may close the
        // channel): no borrow of the connection is held meanwhile.
        let serialized = self
            .invocation
            .SerializeWithTransfer(&value(message), &[])
            .map_err(|error| {
                IDLException::Script(ScriptException {
                    thrown: Some(host(&error)),
                    exception: None,
                })
            })?;
        // PostMessageInternal: an unbound receiver drops the message.
        if let Some(connection) = channel.connection.borrow().as_ref() {
            connection.Post(serialized.StorageBytes());
        }
        Ok(())
    }
    /// BroadcastChannel::close (broadcast_channel.cc).
    fn close(&mut self) -> IDLResult<()> {
        let channel = self.Channel()?;
        channel.explicitly_closed.set(true);
        channel.CloseInternal();
        Ok(())
    }
}
