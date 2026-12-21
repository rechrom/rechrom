//! Web Locks behind the generated `LockManagerImpl` and `LockImpl`
//! (idl/lock_manager.idl, lock.idl, lock_options.idl, lock_info.idl;
//! Chromium modules/locks/lock_manager.cc and lock.cc at 6c1d401f) and the
//! process-wide lock table their requests join (the browser process's
//! LockManager, content/browser/locks/lock_manager.cc, keyed by StorageKey:
//! one table per origin shared by every Window and dedicated worker of this
//! browser process; a worker's LockManager is `workers::worker_platform`).
//!
//! A request crosses to the [`LockTable`] with its wait mode (WAIT,
//! NO_WAIT for `ifAvailable`, PREEMPT for `steal`). The table grants in
//! request order per name: an exclusive request when it is the first entry
//! of its name, a shared one when every earlier entry is shared. Its
//! answers (Granted, Failed, and a held lock's break by a stealing request)
//! are queued on the requesting context's [`LockInbox`] and wake its thread,
//! which takes each one in its own task (LockRequestImpl's associated
//! receiver on TaskType::kWebLocks): Granted invokes the callback with a new
//! Lock and holds the lock until the callback's result settles
//! (Lock::HoldUntil), Failed invokes it with null, a break rejects the
//! request's promise with an AbortError. A context's held locks and pending
//! requests are released when it is destroyed. Only owned values cross
//! threads.

use crate::idl::{self, LockImpl, LockManagerImpl};
use crate::script_tasks::{NewResolver, Settle, Thrown};
use crate::script_value::host;
use crate::window_fetch::{WindowFetch, WindowFetchStore};
use interaction::abort::{AbortAlgorithm, AbortSignal, AbortSignalInvocation, AlgorithmHandle};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
    JavaScriptNativeFunction, JavaScriptNull,
};
use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// The interfaces this module binds.
pub fn IsLocks(interface: &str) -> bool {
    matches!(interface, "LockManager" | "Lock")
}

/// mojom::blink::LockMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    Shared,
    Exclusive,
}

/// mojom::blink::LockManager::WaitMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitMode {
    Wait,
    NoWait,
    Preempt,
}

/// The browser side's answers to one request (mojom::blink::LockRequest's
/// Granted / Failed, and the LockHandle's disconnection by a steal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockEvent {
    Granted(u64),
    Failed(u64),
    Broken(u64),
}

/// The wake of the thread that owns an inbox (callable from any thread).
pub type LockWake = Arc<dyn Fn() + Send + Sync>;

/// The answers queued for one context's requests and its thread's wake
/// (the receiving end of its LockRequest pipes).
pub struct LockInbox {
    client: u64,
    events: Mutex<VecDeque<LockEvent>>,
    wake: Mutex<Option<LockWake>>,
    closed: AtomicBool,
}

impl LockInbox {
    fn Deliver(&self, event: LockEvent) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        self.events
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(event);
        let wake = self.wake.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(wake) = wake {
            wake();
        }
    }
    /// The oldest answer.
    pub fn TakeEvent(&self) -> Option<LockEvent> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        self.events.lock().unwrap_or_else(|error| error.into_inner()).pop_front()
    }
    pub fn HasEvent(&self) -> bool {
        !self.closed.load(Ordering::Acquire)
            && !self.events.lock().unwrap_or_else(|error| error.into_inner()).is_empty()
    }
    /// The context's teardown: no answer is delivered or taken any more.
    pub(crate) fn Close(&self) {
        self.closed.store(true, Ordering::Release);
        self.events.lock().unwrap_or_else(|error| error.into_inner()).clear();
        *self.wake.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }
}

/// One request of the table (the browser LockManager's Lock record).
struct Entry {
    id: u64,
    mode: LockMode,
    client_id: String,
    granted: bool,
    inbox: Arc<LockInbox>,
}

/// One origin's locks: per resource name, its requests in order (granted
/// ones first among them).
#[derive(Default)]
struct OriginLocks {
    names: Vec<(String, VecDeque<Entry>)>,
}

impl OriginLocks {
    fn Queue(&mut self, name: &str) -> &mut VecDeque<Entry> {
        let index = match self.names.iter().position(|(n, _)| n == name) {
            Some(index) => index,
            None => {
                self.names.push((name.to_owned(), VecDeque::new()));
                self.names.len() - 1
            }
        };
        &mut self.names[index].1
    }
    /// Whether a request of `mode` appended to `queue` is grantable now.
    fn GrantableAtEnd(queue: &VecDeque<Entry>, mode: LockMode) -> bool {
        match mode {
            LockMode::Exclusive => queue.is_empty(),
            LockMode::Shared => queue.iter().all(|entry| entry.mode == LockMode::Shared),
        }
    }
    /// Grant every grantable request (the browser LockManager's
    /// ProcessRequests): an exclusive one first in its queue, a shared one
    /// behind only shared ones. The granted requests' answers.
    fn Process(&mut self, out: &mut Vec<(Arc<LockInbox>, LockEvent)>) {
        for (_, queue) in &mut self.names {
            let mut all_shared = true;
            for (index, entry) in queue.iter_mut().enumerate() {
                let grantable = match entry.mode {
                    LockMode::Exclusive => index == 0,
                    LockMode::Shared => all_shared,
                };
                if !grantable {
                    break;
                }
                if !entry.granted {
                    entry.granted = true;
                    out.push((entry.inbox.clone(), LockEvent::Granted(entry.id)));
                }
                all_shared &= entry.mode == LockMode::Shared;
                if entry.mode == LockMode::Exclusive {
                    break;
                }
            }
        }
        self.names.retain(|(_, queue)| !queue.is_empty());
    }
}

/// The browser process's lock table (content's LockManager): every
/// origin's locks, shared by every context of the process.
#[derive(Default)]
pub struct LockTable {
    origins: Mutex<HashMap<String, OriginLocks>>,
    next_id: AtomicU64,
    next_client: AtomicU64,
}

/// One held or requested lock as LockManager::query reports it.
pub struct LockRecord {
    pub name: String,
    pub mode: LockMode,
    pub client_id: String,
}

impl LockTable {
    /// The browser process's table.
    pub fn Get() -> &'static LockTable {
        static TABLE: OnceLock<LockTable> = OnceLock::new();
        TABLE.get_or_init(LockTable::default)
    }
    /// A new context's inbox, whose answers wake its thread through
    /// `wake`.
    pub fn NewInbox(&self, wake: Option<LockWake>) -> Arc<LockInbox> {
        Arc::new(LockInbox {
            client: self.next_client.fetch_add(1, Ordering::Relaxed) + 1,
            events: Mutex::new(VecDeque::new()),
            wake: Mutex::new(wake),
            closed: AtomicBool::new(false),
        })
    }
    /// A new request id.
    pub fn NextRequestId(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed) + 1
    }
    fn Deliver(events: Vec<(Arc<LockInbox>, LockEvent)>) {
        for (inbox, event) in events {
            inbox.Deliver(event);
        }
    }
    /// LockManager::RequestLock (content/browser/locks/lock_manager.cc):
    /// WAIT queues the request; NO_WAIT grants it if grantable now and
    /// fails it otherwise; PREEMPT breaks the name's held locks and grants it
    /// first.
    #[allow(clippy::too_many_arguments)]
    pub fn RequestLock(
        &self,
        key: &str,
        name: &str,
        mode: LockMode,
        wait: WaitMode,
        client_id: &str,
        inbox: &Arc<LockInbox>,
        id: u64,
    ) {
        let mut out = Vec::new();
        {
            let mut origins = self.origins.lock().unwrap_or_else(|error| error.into_inner());
            let origin = origins.entry(key.to_owned()).or_default();
            let queue = origin.Queue(name);
            let entry = Entry {
                id,
                mode,
                client_id: client_id.to_owned(),
                granted: false,
                inbox: inbox.clone(),
            };
            match wait {
                WaitMode::Wait => queue.push_back(entry),
                WaitMode::NoWait => {
                    if OriginLocks::GrantableAtEnd(queue, mode) {
                        queue.push_back(entry);
                    } else {
                        out.push((inbox.clone(), LockEvent::Failed(id)));
                    }
                }
                WaitMode::Preempt => {
                    // Break every held lock of the name; the stealing
                    // request goes first.
                    let mut index = 0;
                    while index < queue.len() {
                        if queue[index].granted {
                            let broken = queue.remove(index).unwrap();
                            out.push((broken.inbox.clone(), LockEvent::Broken(broken.id)));
                        } else {
                            index += 1;
                        }
                    }
                    queue.push_front(entry);
                }
            }
            origin.Process(&mut out);
        }
        Self::Deliver(out);
    }
    /// The LockHandle's or the LockRequest's disconnection: request `id`
    /// leaves the table (released if held, withdrawn if pending). Whether
    /// it was still pending.
    pub fn ReleaseLock(&self, key: &str, id: u64) -> bool {
        let mut out = Vec::new();
        let mut pending = false;
        {
            let mut origins = self.origins.lock().unwrap_or_else(|error| error.into_inner());
            let Some(origin) = origins.get_mut(key) else {
                return false;
            };
            for (_, queue) in &mut origin.names {
                if let Some(index) = queue.iter().position(|entry| entry.id == id) {
                    pending = !queue[index].granted;
                    queue.remove(index);
                }
            }
            origin.Process(&mut out);
            if origin.names.is_empty() {
                origins.remove(key);
            }
        }
        Self::Deliver(out);
        pending
    }
    /// A destroyed context's requests and locks leave the table.
    pub fn ReleaseClient(&self, key: &str, inbox: &Arc<LockInbox>) {
        let mut out = Vec::new();
        {
            let mut origins = self.origins.lock().unwrap_or_else(|error| error.into_inner());
            let Some(origin) = origins.get_mut(key) else {
                return;
            };
            for (_, queue) in &mut origin.names {
                queue.retain(|entry| entry.inbox.client != inbox.client);
            }
            origin.Process(&mut out);
            if origin.names.is_empty() {
                origins.remove(key);
            }
        }
        Self::Deliver(out);
    }
    /// LockManager::QueryState: the origin's held locks and pending
    /// requests.
    pub fn Query(&self, key: &str) -> (Vec<LockRecord>, Vec<LockRecord>) {
        let origins = self.origins.lock().unwrap_or_else(|error| error.into_inner());
        let mut held = Vec::new();
        let mut pending = Vec::new();
        if let Some(origin) = origins.get(key) {
            for (name, queue) in &origin.names {
                for entry in queue {
                    let record = LockRecord {
                        name: name.clone(),
                        mode: entry.mode,
                        client_id: entry.client_id.clone(),
                    };
                    if entry.granted {
                        held.push(record);
                    } else {
                        pending.push(record);
                    }
                }
            }
        }
        (held, pending)
    }
}

/// Lock (lock.h): a granted lock's name and mode.
pub struct Lock {
    name: String,
    mode: LockMode,
}

impl ScriptNativeObject for Lock {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Lock"
    }
}

/// LockManager: the Window's `navigator.locks`.
pub struct LockManager;

impl ScriptNativeObject for LockManager {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "LockManager"
    }
}

/// A LockRequestImpl not answered yet.
struct PendingRequest {
    key: String,
    name: String,
    mode: LockMode,
    callback: JavaScriptFunction,
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    signal: Option<Rc<AbortSignal>>,
    abort: Option<Rc<AlgorithmHandle>>,
}

/// A held Lock and its request's resolver (Lock::resolver_).
struct HeldLock {
    key: String,
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
}

/// The Window's LockManager state.
#[derive(Default)]
pub struct LockManagerState {
    manager: RefCell<Option<Rc<LockManager>>>,
    inbox: RefCell<Option<Arc<LockInbox>>>,
    keys: RefCell<Vec<String>>,
    source: Cell<Option<u64>>,
    /// The source's `take`: moves the inbox's answers onto the Window's
    /// task runner, one task each.
    take: RefCell<Option<Rc<dyn Fn()>>>,
    client_id: OnceCell<String>,
    pending: RefCell<HashMap<u64, PendingRequest>>,
    held: RefCell<HashMap<u64, HeldLock>>,
}

impl LockManagerState {
    /// The LockManager, once created.
    pub(crate) fn Existing(&self) -> Option<Rc<LockManager>> {
        self.manager.borrow().clone()
    }
    /// The Window's one LockManager (NavigatorLocks::locks).
    pub(crate) fn Manager(&self) -> Rc<LockManager> {
        self.manager
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(LockManager))
            .clone()
    }
}

/// The storage key the Window's locks live under: its origin's
/// serialization; `None` for an opaque origin
/// (SecurityOrigin::CanAccessLocks).
fn LockKey<S: WindowFetchStore>(store: &S) -> Option<String> {
    let origin = crate::workers::dedicated_worker::WindowOrigin(&store.DocumentURL(), &store.BaseURL());
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// A new ExecutionContext client id (a random UUID), the Window's or a
/// worker global scope's.
pub(crate) fn NewClientId() -> String {
    let mut bytes = [0u8; 16];
    crate::window_fetch::RandomBytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: Vec<String> = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        hex[0..4].concat(),
        hex[4..6].concat(),
        hex[6..8].concat(),
        hex[8..10].concat(),
        hex[10..16].concat()
    )
}

/// The Window's client id (ExecutionContext's client id, a UUID).
fn ClientId<S: WindowFetchStore>(store: &S) -> String {
    store.FetchState().locks.client_id.get_or_init(NewClientId).clone()
}

/// LockManager::request's option checks (lock_manager.cc:248-300), shared
/// by the Window's and the workers' LockManager: the name, then the option
/// combinations. The request's WaitMode.
pub(crate) fn ValidateLockRequest(
    name: &str,
    mode: LockMode,
    if_available: bool,
    steal: bool,
    has_signal: bool,
) -> IDLResult<WaitMode> {
    if name.starts_with('-') {
        return Err(IDLException::DOM("NotSupportedError", "Names cannot start with '-'."));
    }
    if steal && if_available {
        return Err(IDLException::DOM(
            "NotSupportedError",
            "The 'steal' and 'ifAvailable' options cannot be used together.",
        ));
    }
    if steal && mode != LockMode::Exclusive {
        return Err(IDLException::DOM(
            "NotSupportedError",
            "The 'steal' option may only be used with 'exclusive' locks.",
        ));
    }
    if has_signal && if_available {
        return Err(IDLException::DOM(
            "NotSupportedError",
            "The 'signal' and 'ifAvailable' options cannot be used together.",
        ));
    }
    if has_signal && steal {
        return Err(IDLException::DOM(
            "NotSupportedError",
            "The 'signal' and 'steal' options cannot be used together.",
        ));
    }
    Ok(if steal {
        WaitMode::Preempt
    } else if if_available {
        WaitMode::NoWait
    } else {
        WaitMode::Wait
    })
}

/// The Window's inbox, created with its cross-thread task source on the
/// Window's task runner: each answer becomes one Window task.
fn Inbox<S: WindowFetchStore>(store: &S) -> Arc<LockInbox> {
    let state = &store.FetchState().locks;
    if let Some(inbox) = state.inbox.borrow().as_ref() {
        return inbox.clone();
    }
    let inbox = LockTable::Get().NewInbox(store.DocumentThreadWakeForPosts());
    *state.inbox.borrow_mut() = Some(inbox.clone());
    if let Some(runner) = store.FetchState().workers.TaskRunner() {
        let has_inbox = inbox.clone();
        let has_posted: Rc<dyn Fn() -> bool> = Rc::new(move || has_inbox.HasEvent());
        let take_inbox = inbox.clone();
        let owner = store.WeakSelf();
        let post = runner.post.clone();
        let take: Rc<dyn Fn()> = Rc::new(move || {
            while let Some(event) = take_inbox.TakeEvent() {
                let owner = owner.clone();
                post(Box::new(move |runtime| {
                    if let Some(owner) = owner.upgrade() {
                        RunLockEvent(&*owner, event, runtime);
                    }
                }));
            }
        });
        *state.take.borrow_mut() = Some(take.clone());
        state.source.set(Some((runner.register)(has_posted, take)));
    }
    inbox
}

/// The answers the table delivered to this Window's own inbox while one
/// of its requests or releases ran (the browser's reply to that message):
/// posted now as Window tasks, so they keep their order relative to the
/// Window's later messages' replies (a query issued after an uncontended
/// request resolves after the request's grant, as the LockManager pipe's
/// replies arrive in message order).
fn DrainInbox<S: WindowFetchStore>(store: &S) {
    let take = store.FetchState().locks.take.borrow().clone();
    if let Some(take) = take {
        take();
    }
}

/// The abort algorithm of a pending request (LockRequestImpl::Abort).
struct LockAbortAlgorithm<S> {
    owner: Weak<S>,
    id: u64,
    signal: Weak<AbortSignal>,
}

impl<S: WindowFetchStore> AbortAlgorithm for LockAbortAlgorithm<S> {
    fn Run(&self, invocation: &dyn AbortSignalInvocation) {
        let (Some(owner), Some(signal)) = (self.owner.upgrade(), self.signal.upgrade()) else {
            return;
        };
        let reason = host(&signal.Reason(invocation));
        let weak = self.owner.clone();
        let id = self.id;
        owner.FetchState().DeferSettlement(Box::new(move |runtime| {
            if let Some(owner) = weak.upgrade() {
                RequestAborted(&*owner, id, reason, runtime);
            }
        }));
    }
}

/// LockRequestImpl::Abort: a request still pending leaves the table and
/// its promise rejects with the signal's reason; a granted one ignores
/// the abort.
fn RequestAborted<S: WindowFetchStore>(owner: &S, id: u64, reason: HostValue, runtime: &mut dyn JavaScriptHostRuntime) {
    let Some(request) = owner.FetchState().locks.pending.borrow_mut().remove(&id) else {
        return;
    };
    LockTable::Get().ReleaseLock(&request.key, id);
    DrainInbox(owner);
    if owner.IsContextDestroyed() {
        return;
    }
    Settle(runtime, &request.reject, reason);
}

/// A native function settling a held lock's request when the callback's
/// result settles (Lock::ThenFunction).
struct HoldUntilReaction<S> {
    owner: Weak<S>,
    id: u64,
    fulfilled: bool,
}

impl<S: WindowFetchStore> JavaScriptNativeFunction for HoldUntilReaction<S> {
    fn Call(&self, runtime: &mut dyn JavaScriptHostRuntime, _receiver: &HostValue, arguments: &[HostValue]) -> HostResult {
        let value = arguments.first().cloned().unwrap_or_default();
        if let Some(owner) = self.owner.upgrade() {
            // Lock::ReleaseIfHeld, then the request's resolver.
            let held = owner.FetchState().locks.held.borrow_mut().remove(&self.id);
            if let Some(held) = held {
                LockTable::Get().ReleaseLock(&held.key, self.id);
                DrainInbox(&*owner);
                let function = if self.fulfilled { &held.resolve } else { &held.reject };
                Settle(runtime, function, value);
            }
        }
        HostResult::default()
    }
}

/// One answer of the table, in its Window task (LockRequestImpl::Granted /
/// Failed, Lock::OnConnectionError).
fn RunLockEvent<S: WindowFetchStore>(owner: &S, event: LockEvent, runtime: &mut dyn JavaScriptHostRuntime) {
    let state = &owner.FetchState().locks;
    match event {
        LockEvent::Granted(id) => {
            let Some(request) = state.pending.borrow_mut().remove(&id) else {
                // Aborted meanwhile: the grant is released.
                if !state.held.borrow().contains_key(&id) {
                    LockTable::Get().ReleaseLock(&LockKey(owner).unwrap_or_default(), id);
                }
                return;
            };
            if let (Some(signal), Some(handle)) = (&request.signal, &request.abort) {
                signal.RemoveAlgorithm(handle);
            }
            if owner.IsContextDestroyed() || owner.WindowNamespace().is_none() {
                LockTable::Get().ReleaseLock(&request.key, id);
                return;
            }
            let lock = Rc::new(Lock {
                name: request.name.clone(),
                mode: request.mode,
            });
            let object: Rc<dyn ScriptNativeObject> = lock;
            let lock_id = owner.EnsureObject(object);
            state.held.borrow_mut().insert(
                id,
                HeldLock {
                    key: request.key.clone(),
                    resolve: request.resolve.clone(),
                    reject: request.reject.clone(),
                },
            );
            let lock_value = owner.NativeValue(lock_id);
            let result = runtime.CallValue(
                &HostValue::JavaScriptFunction(request.callback.clone()),
                &HostValue::default(),
                &[lock_value],
            );
            // Lock::HoldUntil(callback result as a promise).
            let promise = match Thrown(runtime, &result) {
                Some(thrown) => crate::promise::RejectedWith(runtime, thrown),
                None => crate::promise::Resolved(runtime, result.value),
            };
            let Ok(promise) = promise else {
                ReleaseHeld(owner, id);
                return;
            };
            let reaction = |fulfilled: bool, runtime: &mut dyn JavaScriptHostRuntime| {
                let function = runtime.CreateNativeFunction(Rc::new(HoldUntilReaction {
                    owner: owner.WeakSelf(),
                    id,
                    fulfilled,
                }));
                runtime.CallableFunction(&function.value)
            };
            let (Some(fulfilled), Some(rejected)) = (reaction(true, runtime), reaction(false, runtime)) else {
                ReleaseHeld(owner, id);
                return;
            };
            let _ = runtime.PerformPromiseThen(&promise, &fulfilled, &rejected);
        }
        LockEvent::Failed(id) => {
            let Some(request) = state.pending.borrow_mut().remove(&id) else {
                return;
            };
            if owner.IsContextDestroyed() {
                return;
            }
            // ifAvailable and not available: the callback with null.
            let result = runtime.CallValue(
                &HostValue::JavaScriptFunction(request.callback.clone()),
                &HostValue::default(),
                &[HostValue::Null(JavaScriptNull)],
            );
            match Thrown(runtime, &result) {
                Some(thrown) => Settle(runtime, &request.reject, thrown),
                None => Settle(runtime, &request.resolve, result.value),
            }
        }
        LockEvent::Broken(id) => {
            // Lock::OnConnectionError: stolen by a `steal` request.
            let Some(held) = state.held.borrow_mut().remove(&id) else {
                return;
            };
            if owner.IsContextDestroyed() {
                return;
            }
            let error = owner.Exception("AbortError", "Lock broken by another request with the 'steal' option.");
            Settle(runtime, &held.reject, error);
        }
    }
}

/// Lock::ReleaseIfHeld of held lock `id`.
fn ReleaseHeld<S: WindowFetchStore>(owner: &S, id: u64) {
    let held = owner.FetchState().locks.held.borrow_mut().remove(&id);
    if let Some(held) = held {
        LockTable::Get().ReleaseLock(&held.key, id);
        DrainInbox(owner);
    }
}

/// The receiver of one generated LockManager / Lock member.
pub struct LocksBinding<'a, S: WindowFetchStore> {
    pub store: &'a S,
    pub runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    pub receiver: u64,
}

impl<S: WindowFetchStore> LocksBinding<'_, S> {
    fn Runtime(&mut self) -> IDLResult<&mut dyn JavaScriptHostRuntime> {
        match self.runtime.as_deref_mut() {
            Some(runtime) => Ok(runtime),
            None => Err(IDLException::NotImplemented),
        }
    }
    fn Lock(&self) -> IDLResult<Rc<Lock>> {
        crate::wrapper_store::NativeFromValue::<Lock>(self.store, &HostValue::Object(HostObjectRef { id: self.receiver }))
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    /// LockManager::request with its options.
    fn Request(&mut self, name: DOMString, options: idl::LockOptions, callback: JavaScriptFunction) -> IDLResult<HostValue> {
        let store = self.store;
        if store.IsContextDestroyed() {
            return Err(IDLException::DOM("InvalidStateError", "The document is not active."));
        }
        let Some(key) = LockKey(store) else {
            return Err(IDLException::DOM(
                "SecurityError",
                "Access to the Locks API is denied in this context.",
            ));
        };
        let mode = match options.mode {
            idl::LockMode::Shared => LockMode::Shared,
            idl::LockMode::Exclusive => LockMode::Exclusive,
        };
        let name = name.ToText();
        let wait = ValidateLockRequest(
            &name,
            mode,
            options.ifAvailable,
            options.steal,
            options.signal.is_some(),
        )?;
        let signal = match options.signal {
            Some(signal) => Some(store.SignalFromValue(&HostValue::Object(signal)).ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to read the 'signal' property from 'LockOptions': Failed to convert value to 'AbortSignal'."
                        .into(),
                )
            })?),
            None => None,
        };
        if let Some(signal) = &signal {
            if let Err(reason) = signal.ThrowIfAborted() {
                let runtime = self.Runtime()?;
                return crate::promise::RejectedWith(runtime, host(&reason));
            }
        }
        let runtime = self.Runtime()?;
        let resolver = NewResolver(runtime)?;
        let table = LockTable::Get();
        let id = table.NextRequestId();
        let inbox = Inbox(store);
        let state = &store.FetchState().locks;
        if !state.keys.borrow().contains(&key) {
            state.keys.borrow_mut().push(key.clone());
        }
        let abort = signal.as_ref().and_then(|signal| {
            signal.AddScopedAlgorithm(Rc::new(LockAbortAlgorithm {
                owner: store.WeakSelf(),
                id,
                signal: Rc::downgrade(signal),
            }))
        });
        state.pending.borrow_mut().insert(
            id,
            PendingRequest {
                key: key.clone(),
                name: name.clone(),
                mode,
                callback,
                resolve: resolver.resolve,
                reject: resolver.reject,
                signal,
                abort,
            },
        );
        table.RequestLock(&key, &name, mode, wait, &ClientId(store), &inbox, id);
        DrainInbox(store);
        Ok(resolver.promise)
    }
}

fn LockInfoValue(record: LockRecord) -> HostValue {
    HostValue::Record(vec![
        ("name".into(), HostValue::String(record.name)),
        (
            "mode".into(),
            HostValue::String(
                match record.mode {
                    LockMode::Shared => "shared",
                    LockMode::Exclusive => "exclusive",
                }
                .into(),
            ),
        ),
        ("clientId".into(), HostValue::String(record.client_id)),
    ])
}

/// The LockManagerSnapshot of origin `key` (LockManager::QueryState's
/// reply): its held locks and pending requests, read when the reply runs.
pub(crate) fn QuerySnapshot(key: &str) -> HostValue {
    let (held, pending) = LockTable::Get().Query(key);
    HostValue::Record(vec![
        ("held".into(), HostValue::Array(held.into_iter().map(LockInfoValue).collect())),
        ("pending".into(), HostValue::Array(pending.into_iter().map(LockInfoValue).collect())),
    ])
}

// cpp: third_party/blink/renderer/modules/locks/lock_manager.cc
impl<S: WindowFetchStore> LockManagerImpl for LocksBinding<'_, S> {
    /// request(name, callback): the default LockOptions.
    fn request(&mut self, name: DOMString, callback: JavaScriptFunction) -> IDLResult<HostValue> {
        let options = idl::LockOptions {
            mode: idl::LockMode::Exclusive,
            ifAvailable: false,
            steal: false,
            signal: None,
        };
        self.Request(name, options, callback)
    }
    fn request_1(
        &mut self,
        name: DOMString,
        options: idl::LockOptions,
        callback: JavaScriptFunction,
    ) -> IDLResult<HostValue> {
        self.Request(name, options, callback)
    }
    /// LockManager::query: the origin's snapshot, answered in a task (the
    /// browser's QueryState reply).
    fn query(&mut self) -> IDLResult<HostValue> {
        let store = self.store;
        if store.IsContextDestroyed() {
            return Err(IDLException::DOM("InvalidStateError", "The document is not active."));
        }
        let Some(key) = LockKey(store) else {
            return Err(IDLException::DOM(
                "SecurityError",
                "Access to the Locks API is denied in this context.",
            ));
        };
        let runtime = self.Runtime()?;
        let resolver = NewResolver(runtime)?;
        let Some(runner) = store.FetchState().workers.TaskRunner() else {
            return Err(IDLException::DOM("InvalidStateError", "The document is not active."));
        };
        let owner = store.WeakSelf();
        let resolve = resolver.resolve.clone();
        (runner.post)(Box::new(move |runtime| {
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if owner.IsContextDestroyed() {
                return;
            }
            Settle(runtime, &resolve, QuerySnapshot(&key));
        }));
        Ok(resolver.promise)
    }
}

// cpp: third_party/blink/renderer/modules/locks/lock.cc
impl<S: WindowFetchStore> LockImpl for LocksBinding<'_, S> {
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Lock()?.name.clone()))
    }
    fn mode(&self) -> IDLResult<idl::LockMode> {
        Ok(match self.Lock()?.mode {
            LockMode::Shared => idl::LockMode::Shared,
            LockMode::Exclusive => idl::LockMode::Exclusive,
        })
    }
}

/// One generated LockManager / Lock member on wrapper `receiver`.
pub fn Dispatch<'a, S: WindowFetchStore>(
    store: &'a S,
    runtime: Option<&'a mut dyn JavaScriptHostRuntime>,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = LocksBinding {
        store,
        runtime,
        receiver,
    };
    match interface {
        "LockManager" => idl::DispatchLockManager(&mut binding, operation, member, arguments),
        "Lock" => idl::DispatchLock(&mut binding, operation, member, arguments),
        _ => None,
    }
}

/// ExecutionContext teardown (Lock::ContextDestroyed, LockManager::
/// ContextDestroyed): the Window's held locks and pending requests leave
/// the table and its inbox closes.
pub fn ContextDestroyed<S: WindowFetchStore>(store: &S) {
    let state = &store.FetchState().locks;
    let inbox = state.inbox.borrow_mut().take();
    if let Some(inbox) = inbox {
        inbox.Close();
        for key in state.keys.borrow().iter() {
            LockTable::Get().ReleaseClient(key, &inbox);
        }
    }
    let take = state.take.borrow_mut().take();
    drop(take);
    if let Some(source) = state.source.take() {
        if let Some(runner) = store.FetchState().workers.TaskRunner() {
            (runner.unregister)(source);
        }
    }
    let pending: Vec<PendingRequest> = state.pending.borrow_mut().drain().map(|(_, request)| request).collect();
    let held: Vec<HeldLock> = state.held.borrow_mut().drain().map(|(_, held)| held).collect();
    drop(pending);
    drop(held);
}
