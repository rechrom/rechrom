//! The Window's AbortSignal context (moved from the facade's
//! `dom_bindings/window_store.rs`): Chromium core/dom/abort_signal.cc:45-443
//! and abort_signal_registry.cc:20-99 over the Window's wrapper store. The
//! registry's wrapper is rooted for the context's lifetime; a timeout
//! task's captured signals are rooted while it is posted (AbortSignal's
//! ActiveScriptWrappable while its timer runs) and run in the Window's
//! event invocation with the store's namespace entered.

use crate::doors::AbortTaskScheduler;
use crate::window_fetch::WindowFetchStore;
use interaction::abort::{
    AbortSignal, AbortSignalContext, AbortSignalRegistry, AbortSignalRegistryObserver,
    AbortSignalTimeoutTask, AlgorithmHandle, CancellableAbortTask,
};
use interaction::events::{EventClock, EventListenerRef, EventTarget};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectTraceChange as C, HostValue, JavaScriptHostRuntime};
use std::any::Any;
use std::cell::{Cell, OnceCell};
use std::rc::{Rc, Weak};
use webapi_bindings::wrapper_store::NativeObjectStore;

/// Root reason of the registry's wrapper.
const REGISTRY_ROOT: u64 = 8;
/// Root reason of a posted timeout task's captures.
const TIMEOUT_TASK_ROOT: u64 = 10;

/// The AbortSignal context state of one Window.
#[derive(Default)]
pub struct AbortContextState {
    registry: OnceCell<Rc<AbortSignalRegistry>>,
    observer: OnceCell<Rc<dyn AbortSignalRegistryObserver>>,
    scheduler: OnceCell<AbortTaskScheduler>,
}

impl AbortContextState {
    /// Create the Window's AbortSignalRegistry over `owner`.
    pub fn Install<S: WindowFetchStore>(owner: &Rc<S>) {
        let observer: Rc<dyn AbortSignalRegistryObserver> = Rc::new(RegistryObserver {
            owner: Rc::downgrade(owner),
        });
        let state = &owner.FetchState().abort;
        assert!(state
            .registry
            .set(AbortSignalRegistry::new(Rc::downgrade(&observer)))
            .is_ok());
        assert!(state.observer.set(observer).is_ok());
    }
    /// Bind the Page's timeout task door.
    pub fn BindScheduler(&self, scheduler: AbortTaskScheduler) {
        assert!(self.scheduler.set(scheduler).is_ok());
    }
    pub fn HasTimeoutScheduler(&self) -> bool {
        self.scheduler.get().is_some()
    }
    /// One task with the realm runtime on the Window's host task queue (the
    /// zero-delay task of the Page's timeout door); `false` before the door
    /// is bound.
    pub fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        let Some(schedule) = self.scheduler.get() else {
            return false;
        };
        schedule(0, false, task);
        true
    }
    /// One task on the Window's host task queue after `delay_ms` (the
    /// Page's timeout door, as a DOMTimer's delayed task); `false` before
    /// the door is bound.
    pub fn PostDelayedTask(&self, delay_ms: u64, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool {
        let Some(schedule) = self.scheduler.get() else {
            return false;
        };
        schedule(delay_ms, false, task);
        true
    }
    fn Registry(&self) -> &Rc<AbortSignalRegistry> {
        self.registry.get().unwrap()
    }
    /// AbortSignal::AddAlgorithm for an `addEventListener({signal})` entry.
    pub fn RegisterAbortAlgorithm(&self, listener: &EventListenerRef, handle: Rc<dyn std::any::Any>) {
        let handle: Rc<dyn Any> = handle;
        self.Registry().RegisterAbortAlgorithm(
            listener,
            Some(
                handle
                    .downcast::<AlgorithmHandle>()
                    .expect("native AbortSignal algorithm handle"),
            ),
        );
    }
}

/// The AbortSignal context of the signal bound to wrapper `id`.
pub fn Context<S: WindowFetchStore>(owner: &S, id: u64) -> Rc<dyn AbortSignalContext> {
    Rc::new(SignalContext {
        owner: owner.WeakSelf(),
        id,
        clock: owner
            .Clock()
            .expect("native AbortSignal requires the embedding EventClock"),
    })
}

/// The AbortSignal a script value wraps, including one wrapped in another
/// namespace (whose binding cell the store remembers).
pub fn SignalFromValue(
    owner: &impl NativeObjectStore<Native = dyn ScriptNativeObject>,
    value: &HostValue,
) -> Option<Rc<AbortSignal>> {
    if let HostValue::Object(value) = value {
        let object: Rc<dyn Any> = owner.ScriptObject(value.id)?;
        // A TaskSignal is an AbortSignal (DOMTaskSignal : AbortSignal).
        return match object.downcast::<AbortSignal>() {
            Ok(signal) => Some(signal),
            Err(object) => object
                .downcast::<crate::scheduler::DOMTaskSignal>()
                .ok()
                .map(|signal| signal.AbortSignal().clone()),
        };
    }
    let reference = webapi_bindings::native_reference::RetainedNativeReference(value)?;
    reference.Namespace().Upgrade()?;
    let signal = match reference.NativeOwner::<AbortSignal>() {
        Some(signal) => signal,
        None => reference
            .NativeOwner::<crate::scheduler::DOMTaskSignal>()?
            .AbortSignal()
            .clone(),
    };
    owner.RememberForeignBinding(signal.Identity(), reference.BindingCell().Downgrade()?);
    Some(signal)
}

/// The collector released the weak keys `ids` of the registry's entries.
pub fn WeakKeysReleased<S: WindowFetchStore>(owner: &S, ids: &[u64]) {
    let registry = owner.FetchState().abort.Registry();
    let Some(registry_id) = owner.WrapperId(registry.ScriptIdentity()) else {
        return;
    };
    registry.WeakKeysReleased(ids);
    for &key in ids {
        owner.PublishChange(C::Ephemeron {
            owner: registry_id,
            slot: key,
            entry: None,
        });
    }
}

/// ExecutionContext teardown: every signal's and the registry's
/// ContextDestroyed.
pub fn ContextDestroyed<S: WindowFetchStore>(owner: &S, objects: &[Rc<dyn ScriptNativeObject>]) {
    // A TaskSignal's AbortSignal half too (DOMTaskSignal : AbortSignal).
    let signals: Vec<_> = objects
        .iter()
        .filter_map(|object| {
            object.AsAny().downcast_ref::<AbortSignal>().map(|signal| signal.Identity()).or_else(|| {
                object
                    .AsAny()
                    .downcast_ref::<crate::scheduler::DOMTaskSignal>()
                    .map(|signal| signal.AbortSignal().Identity())
            })
        })
        .collect();
    for identity in signals {
        if let Some(id) = owner.WrapperId(identity) {
            if let Some(signal) = crate::abort_signal::Signal(owner, id) {
                signal.ContextDestroyed();
            }
        }
    }
    owner.FetchState().abort.Registry().ContextDestroyed();
}

struct RegistryObserver<S> {
    owner: Weak<S>,
}
impl<S: WindowFetchStore> AbortSignalRegistryObserver for RegistryObserver<S> {
    fn RegistryChanged(&self, registry: Rc<AbortSignalRegistry>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let id = owner.EnsureObject(registry.clone());
        owner.PublishChange(C::Root {
            id,
            reason: REGISTRY_ROOT,
            rooted: !owner.IsContextDestroyed(),
        });
        owner.Trace(registry);
    }
}

struct SignalContext<S> {
    owner: Weak<S>,
    id: u64,
    clock: Rc<dyn EventClock>,
}
impl<S: WindowFetchStore> AbortSignalContext for SignalContext<S> {
    fn IsContextDestroyed(&self) -> bool {
        self.owner
            .upgrade()
            .is_none_or(|owner| owner.IsContextDestroyed())
    }
    fn Clock(&self) -> &dyn EventClock {
        self.clock.as_ref()
    }
    fn CreateEventTarget(&self, signal: Weak<AbortSignal>) -> Rc<EventTarget> {
        let owner = self.owner.upgrade().expect("live abort context");
        owner.CreateAbortTarget(self.id, signal)
    }
    fn Registry(&self) -> Rc<AbortSignalRegistry> {
        self.owner
            .upgrade()
            .expect("live abort context")
            .FetchState()
            .abort
            .Registry()
            .clone()
    }
    fn TraceSignal(&self, signal: Rc<AbortSignal>) {
        if let Some(owner) = self.owner.upgrade() {
            owner.Trace(signal);
        }
    }
    fn PostTimeout(
        &self,
        ms: u64,
        high_nesting: bool,
        task: Rc<AbortSignalTimeoutTask>,
    ) -> Rc<dyn CancellableAbortTask> {
        let owner = self.owner.upgrade().expect("live abort timeout context");
        let captures = task.Captures();
        for capture in &captures {
            if capture.AsAny().is::<AbortSignal>() {
                owner.StoreAt(self.id, capture.clone());
            }
        }
        let roots: Vec<_> = captures
            .into_iter()
            .map(|capture| owner.EnsureObject(capture))
            .collect();
        for &id in &roots {
            owner.PublishChange(C::Root {
                id,
                reason: TIMEOUT_TASK_ROOT,
                rooted: true,
            });
        }
        let lease = Rc::new(TaskRoots {
            owner: self.owner.clone(),
            ids: roots,
            active: true.into(),
        });
        let captured_roots = lease.clone();
        let weak = self.owner.clone();
        let token = owner
            .FetchState()
            .abort
            .scheduler
            .get()
            .expect("native timeout runner")(
            ms,
            high_nesting,
            Box::new(move |runtime| {
                let _roots = captured_roots;
                if let Some(owner) = weak.upgrade().filter(|owner| !owner.IsContextDestroyed()) {
                    let namespace = owner.WindowNamespace();
                    let _namespace = namespace
                        .as_ref()
                        .map(|namespace| runtime.EnterHostObjectNamespace(namespace));
                    owner.WithEventInvocation(runtime, &mut |invocation| {
                        task.Run(invocation.Signal())
                    });
                }
                _roots.Release();
            }),
        );
        Rc::new(TimeoutToken {
            token,
            roots: lease,
        })
    }
}

/// The roots of one posted timeout task's captures.
struct TaskRoots<S: WindowFetchStore> {
    owner: Weak<S>,
    ids: Vec<u64>,
    active: Cell<bool>,
}
impl<S: WindowFetchStore> TaskRoots<S> {
    fn Release(&self) {
        if self.active.replace(false) {
            if let Some(owner) = self.owner.upgrade() {
                for &id in &self.ids {
                    owner.PublishChange(C::Root {
                        id,
                        reason: TIMEOUT_TASK_ROOT,
                        rooted: false,
                    });
                }
            }
        }
    }
}

struct TimeoutToken<S: WindowFetchStore> {
    token: Rc<dyn CancellableAbortTask>,
    roots: Rc<TaskRoots<S>>,
}
impl<S: WindowFetchStore> CancellableAbortTask for TimeoutToken<S> {
    fn Cancel(&self) {
        self.token.Cancel();
        self.roots.Release();
    }
}
