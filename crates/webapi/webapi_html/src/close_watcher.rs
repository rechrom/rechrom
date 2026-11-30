//! CloseWatcher bindings (Blink core/html/closewatcher/close_watcher.cc:
//! 28-40,187-240), moved from
//! crates/webapi/webapi/src/dom_bindings/abort_signals/close_watcher.rs.
//! Web IDL and tracing projection only; Interaction owns every state
//! transition and the document's CloseWatcher stack is reached only through
//! the [`CloseWatcherHost`] door. The Window's native wrapper store stays
//! in the facade and is lent as [`CloseWatcherBindings`].

use std::rc::{Rc, Weak};

use interaction::default::core::dom::abort_signal::{
    AbortAlgorithm, AbortSignal, AbortSignalInvocation,
};
use interaction::default::core::html::closewatcher::close_watcher::NativeCloseWatcher;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use interaction::dispatch::core::dom::events::event_target::EventTarget;
use javascript::javascript_runtime::{
    HostObjectRef, HostObjectTraceChange, HostResult, HostValue, JavaScriptHostRuntime,
};
use webapi_bindings::host_result::type_error;

pub use crate::doors::CloseWatcherHost;

/// The host-graph root reason of a live CloseWatcher wrapper.
const CLOSE_WATCHER_ROOT_REASON: u64 = 13;

/// The facade's native wrapper store as the CloseWatcher bindings see it
/// (DOMDataStore, the ScriptWrappable trace graph and the Window
/// ExecutionContext). Each method forwards to the store's own operation.
pub trait CloseWatcherBindings {
    /// A DOMException value named `name`.
    fn Exception(&self, name: &str, message: &str) -> HostValue;
    /// ExecutionContext::IsContextDestroyed.
    fn IsContextDestroyed(&self) -> bool;
    /// The AbortSignal a script value wraps.
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>>;
    /// A fresh host object id.
    fn Allocate(&self) -> u64;
    /// The native EventTarget of the CloseWatcher wrapper `id`.
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget>;
    /// Bind `object` to the wrapper `id`.
    fn StoreAt(&self, id: u64, object: Rc<dyn ScriptNativeObject>);
    /// Publish `object`'s trace edges.
    fn Trace(&self, object: Rc<dyn ScriptNativeObject>);
    /// Publish one trace-graph change.
    fn PublishChange(&self, change: HostObjectTraceChange);
    /// The `did_destroy` hook of the watcher wrapped by `id`: unroot the
    /// wrapper and retrace `native`, holding the store weakly.
    fn UnrootOnDestroy(&self, id: u64, native: Weak<NativeCloseWatcher>) -> Rc<dyn Fn()>;
    /// The native CloseWatcher bound to the wrapper `id`.
    fn CloseWatcher(&self, id: u64) -> Option<Rc<NativeCloseWatcher>>;
}

struct DestroyOnAbortAlgorithm {
    watcher: Rc<NativeCloseWatcher>,
    host: CloseWatcherHost,
}
impl AbortAlgorithm for DestroyOnAbortAlgorithm {
    fn Run(&self, _: &dyn AbortSignalInvocation) {
        (self.host.destroy)(self.watcher.watcher);
    }
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        visit(self.watcher.clone());
    }
}

fn invalid_state(bindings: &dyn CloseWatcherBindings, message: &str) -> HostResult {
    HostResult {
        thrown: Some(bindings.Exception("InvalidStateError", message)),
        ..Default::default()
    }
}

/// `__closeWatcherCreate` (the CloseWatcher constructor, receiver 0) and
/// the `__closeWatcherDestroy` / `__closeWatcherRequestClose` /
/// `__closeWatcherClose` operations. `host` is `None` in a detached Window.
pub fn Invoke(
    bindings: &dyn CloseWatcherBindings,
    host: Option<CloseWatcherHost>,
    receiver: u64,
    member: &str,
    args: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let Some(host) = host else {
        return invalid_state(bindings, "CloseWatchers cannot be created in detached Windows");
    };
    if member == "__closeWatcherCreate" && receiver == 0 {
        if bindings.IsContextDestroyed() {
            return invalid_state(bindings, "CloseWatchers cannot be created in detached Windows");
        }
        let signal = match args.first() {
            None | Some(HostValue::Undefined(_)) => None,
            Some(value) => match bindings.SignalFromValue(value) {
                Some(signal) => Some(signal),
                None => return type_error("signal is not an AbortSignal"),
            },
        };
        let aborted = signal.as_ref().is_some_and(|signal| signal.Aborted());
        let id = bindings.Allocate();
        let target = bindings.CreateEventTarget(id);
        let watcher = match (host.create)(id, target, aborted) {
            Ok(watcher) => watcher,
            Err(message) => return invalid_state(bindings, &message),
        };
        bindings.StoreAt(id, watcher.clone());
        if !aborted {
            if let Some(signal) = signal {
                let algorithm = Rc::new(DestroyOnAbortAlgorithm {
                    watcher: watcher.clone(),
                    host: host.clone(),
                });
                *watcher.abort_handle.borrow_mut() = signal.AddScopedAlgorithm(algorithm);
            }
            bindings.PublishChange(HostObjectTraceChange::Root {
                id,
                reason: CLOSE_WATCHER_ROOT_REASON,
                rooted: true,
            });
            *watcher.did_destroy.borrow_mut() =
                Some(bindings.UnrootOnDestroy(id, Rc::downgrade(&watcher)));
        }
        bindings.Trace(watcher.clone());
        return HostResult {
            value: HostValue::Object(HostObjectRef { id }),
            ..Default::default()
        };
    }
    let Some(watcher) = bindings.CloseWatcher(receiver) else {
        return type_error("Illegal CloseWatcher invocation");
    };
    let result = match member {
        "__closeWatcherDestroy" => {
            (host.destroy)(watcher.watcher);
            Ok(())
        }
        "__closeWatcherRequestClose" => (host.invoke)(watcher.watcher, true, runtime),
        "__closeWatcherClose" => (host.invoke)(watcher.watcher, false, runtime),
        _ => return type_error("Illegal CloseWatcher invocation"),
    };
    bindings.Trace(watcher.clone());
    match result {
        Ok(()) => HostResult::default(),
        Err(message) => invalid_state(bindings, &message),
    }
}

/// The unroot half of [`CloseWatcherBindings::UnrootOnDestroy`]: the trace
/// change the store publishes when the watcher `id` is destroyed.
pub fn UnrootChange(id: u64) -> HostObjectTraceChange {
    HostObjectTraceChange::Root {
        id,
        reason: CLOSE_WATCHER_ROOT_REASON,
        rooted: false,
    }
}
