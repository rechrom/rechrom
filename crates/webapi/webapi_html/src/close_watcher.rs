//! CloseWatcher bindings (Blink core/html/closewatcher/close_watcher.cc:
//! 28-40,187-240), moved from
//! crates/webapi/webapi/src/dom_bindings/window_store/close_watcher.rs.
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
use webapi_bindings::idl::{IDLException, IDLResult};
use webapi_bindings::wrapper_store::NativeObjectStore;

pub use crate::doors::CloseWatcherHost;

/// The host-graph root reason of a live CloseWatcher wrapper.
const CLOSE_WATCHER_ROOT_REASON: u64 = 13;

/// The facade's native wrapper store as the CloseWatcher bindings see it
/// (DOMDataStore, the ScriptWrappable trace graph and the Window
/// ExecutionContext): the store itself, the AbortSignal of the fetch
/// area, the events area's EventTarget and the Page's stack door.
pub trait CloseWatcherBindings: NativeObjectStore<Native = dyn ScriptNativeObject> {
    /// The AbortSignal a script value wraps.
    fn SignalFromValue(&self, value: &HostValue) -> Option<Rc<AbortSignal>>;
    /// The native EventTarget of the CloseWatcher wrapper `id`.
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget>;
    /// The `did_destroy` hook of the watcher wrapped by `id`: unroot the
    /// wrapper and retrace `native`, holding the store weakly.
    fn UnrootOnDestroy(&self, id: u64, native: Weak<NativeCloseWatcher>) -> Rc<dyn Fn()>;
    /// The document's CloseWatcher stack door, once the Page bound it.
    fn Host(&self) -> Option<CloseWatcherHost>;
    /// Publish one trace-graph change.
    fn PublishChange(&self, change: HostObjectTraceChange) {
        self.Publish(vec![change]);
    }
    /// The native CloseWatcher bound to the wrapper `id`.
    fn CloseWatcher(&self, id: u64) -> Option<Rc<NativeCloseWatcher>> {
        let object: Rc<dyn std::any::Any> = self.ScriptObject(id)?;
        object.downcast().ok()
    }
}

/// ExecutionContext teardown destroys the registered watchers among
/// `objects` without firing close, releasing their AbortSignal and traced
/// wrapper roots.
pub fn ContextDestroyed(host: &CloseWatcherHost, objects: &[Rc<dyn ScriptNativeObject>]) {
    let watchers: Vec<_> = objects
        .iter()
        .filter_map(|object| {
            object
                .AsAny()
                .downcast_ref::<NativeCloseWatcher>()
                .map(|watcher| watcher.watcher)
        })
        .collect();
    for watcher in watchers {
        (host.destroy)(watcher);
    }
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

/// close_watcher.cc:28-40 CloseWatcher::Create(script_state, options):
/// the native watcher bound to a new wrapper, destroyed by `signal`'s
/// abort, rooted until destroyed. `Err` is an InvalidStateError message.
fn CreateWatcher(
    bindings: &dyn CloseWatcherBindings,
    host: &CloseWatcherHost,
    signal: Option<Rc<AbortSignal>>,
) -> Result<u64, String> {
    let aborted = signal.as_ref().is_some_and(|signal| signal.Aborted());
    let id = bindings.Allocate();
    let target = bindings.CreateEventTarget(id);
    let watcher = (host.create)(id, target, aborted)?;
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
    Ok(id)
}

#[derive(Clone, Copy)]
enum WatcherOperation {
    RequestClose,
    Close,
    Destroy,
}

/// close_watcher.cc requestCloseForBinding / close / destroy over the
/// document's CloseWatcher stack. `Err` is an InvalidStateError message.
fn RunOperation(
    bindings: &dyn CloseWatcherBindings,
    host: &CloseWatcherHost,
    watcher: &Rc<NativeCloseWatcher>,
    operation: WatcherOperation,
    runtime: &mut dyn JavaScriptHostRuntime,
) -> Result<(), String> {
    let result = match operation {
        WatcherOperation::Destroy => {
            (host.destroy)(watcher.watcher);
            Ok(())
        }
        WatcherOperation::RequestClose => (host.invoke)(watcher.watcher, true, runtime),
        WatcherOperation::Close => (host.invoke)(watcher.watcher, false, runtime),
    };
    bindings.Trace(watcher.clone());
    result
}

/// The receiver of one generated CloseWatcher member (idl/close_watcher.idl):
/// wrapper `receiver` of the Window's store (0 for the constructor), the
/// document's CloseWatcher stack door (`None` in a detached Window) and the
/// current runtime (cancel / close listeners run inside requestClose and
/// close).
pub struct CloseWatcherBinding<'a, 'r> {
    pub bindings: &'a dyn CloseWatcherBindings,
    pub host: Option<CloseWatcherHost>,
    pub receiver: u64,
    pub runtime: &'a mut (dyn JavaScriptHostRuntime + 'r),
}

fn InvalidState(message: String) -> IDLException {
    IDLException::DOMException {
        name: "InvalidStateError".into(),
        message,
    }
}

impl CloseWatcherBinding<'_, '_> {
    fn Host(&self) -> IDLResult<CloseWatcherHost> {
        self.host
            .clone()
            .ok_or_else(|| InvalidState("CloseWatchers cannot be created in detached Windows".into()))
    }
    fn Run(&mut self, operation: WatcherOperation) -> IDLResult<()> {
        let host = self.Host()?;
        let watcher = self
            .bindings
            .CloseWatcher(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        RunOperation(self.bindings, &host, &watcher, operation, &mut *self.runtime)
            .map_err(InvalidState)
    }
}

// cpp: third_party/blink/renderer/core/html/closewatcher/close_watcher.cc
impl crate::idl::CloseWatcherImpl for CloseWatcherBinding<'_, '_> {
    /// close_watcher.cc:28-40: InvalidStateError in a detached Window; the
    /// options' signal is the AbortSignal its wrapper names.
    fn Constructor(&mut self, options: crate::idl::CloseWatcherOptions) -> IDLResult<HostObjectRef> {
        let host = self.Host()?;
        if self.bindings.IsContextDestroyed() {
            return Err(InvalidState("CloseWatchers cannot be created in detached Windows".into()));
        }
        let signal = match options.signal {
            None => None,
            Some(object) => Some(
                self.bindings
                    .SignalFromValue(&HostValue::Object(object))
                    .ok_or_else(|| IDLException::TypeError("signal is not an AbortSignal".into()))?,
            ),
        };
        CreateWatcher(self.bindings, &host, signal)
            .map(|id| HostObjectRef { id })
            .map_err(InvalidState)
    }
    fn requestCloseForBinding(&mut self) -> IDLResult<()> {
        self.Run(WatcherOperation::RequestClose)
    }
    fn close(&mut self) -> IDLResult<()> {
        self.Run(WatcherOperation::Close)
    }
    fn destroy(&mut self) -> IDLResult<()> {
        self.Run(WatcherOperation::Destroy)
    }
}

/// Dispatch one generated CloseWatcher member. `None` when CloseWatcher
/// binds no such member for `operation`.
pub fn DispatchCloseWatcher(
    binding: &mut CloseWatcherBinding<'_, '_>,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchCloseWatcher(binding, operation, member, arguments)
}

/// One generated CloseWatcher member on wrapper `receiver` (0 for the
/// constructor), with the document's CloseWatcher stack door and the
/// current runtime.
pub fn DispatchCloseWatcherGenerated(
    bindings: &dyn CloseWatcherBindings,
    receiver: u64,
    operation: webapi_bindings::idl::IDLOperation,
    member: &str,
    args: &[HostValue],
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let host = bindings.Host();
    let mut binding = CloseWatcherBinding {
        bindings,
        host,
        receiver,
        runtime,
    };
    DispatchCloseWatcher(&mut binding, operation, member, args)
        .filter(|result| result.handled)
        .unwrap_or_else(|| {
            HostResult::Failure(
                javascript::javascript_runtime::JavaScriptExceptionKind::kTypeError,
                "Illegal invocation",
            )
        })
}

/// The generated CloseWatcher (close_watcher.idl): its constructor
/// (`__idlConstruct`) and operations on a CloseWatcher wrapper of the
/// store, prepared as a continuation (requestClose and close run the
/// cancel / close listeners). `local` resolves a receiver to its wrapper
/// id in the store's namespace.
pub fn PrepareCloseWatcherMember<S: CloseWatcherBindings + 'static>(
    store: &Rc<S>,
    call: &javascript::javascript_runtime::HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<javascript::javascript_runtime::HostContinuation> {
    use webapi_bindings::idl::IDLOperation;
    use webapi_bindings::wrapper_store::GeneratedCall;
    let (receiver, operation, member, arguments): (u64, IDLOperation, &str, &[HostValue]) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Construct {
                interface,
                arguments,
            } if interface == "CloseWatcher" => {
                (0, IDLOperation::Construct, "constructor", arguments)
            }
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if matches!(member, "requestClose" | "close" | "destroy") => {
                let id = local(receiver)?;
                store.CloseWatcher(id)?;
                (id, IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
    let owner = store.clone();
    let member = member.to_owned();
    let arguments = arguments.to_vec();
    Some(Box::new(move |runtime| {
        DispatchCloseWatcherGenerated(&*owner, receiver, operation, &member, &arguments, runtime)
    }))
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
