//! AbortController / AbortSignal behind their generated `*Impl` traits
//! (idl/abort_controller.idl, idl/abort_signal.idl).
//! Chromium core/dom/abort_controller.cc:16-56; abort_signal.cc:45-443.
//! All abort state and algorithms stay in `interaction`'s AbortSignal; this
//! module only binds wrappers and converts values.

use crate::idl::{AbortControllerImpl, AbortSignalImpl};
use crate::script_value::{host, value};
use crate::wrapper_store::FetchBindingsHost;
use interaction::abort::{AbortController, AbortSignal, AbortSignalInvocation};
#[allow(unused_imports)]
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostValue, JavaScriptException, JavaScriptExceptionKind,
};
use std::{any::Any, rc::Rc};
use webapi_bindings::idl::{IDLException, IDLResult, ScriptException};

/// The AbortSignal bound to the wrapper `id`.
pub fn Signal(host: &dyn FetchBindingsHost, id: u64) -> Option<Rc<AbortSignal>> {
    let object: Rc<dyn Any> = host.ScriptObject(id)?;
    // A TaskSignal (DOMTaskSignal : AbortSignal) answers its AbortSignal
    // half.
    match object.downcast::<AbortSignal>() {
        Ok(signal) => Some(signal),
        Err(object) => object
            .downcast::<crate::scheduler::DOMTaskSignal>()
            .ok()
            .map(|signal| signal.AbortSignal().clone()),
    }
}

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// The receiver of one generated AbortController / AbortSignal member:
/// wrapper `receiver` (0 for the constructor and the static operations)
/// of the Window's store, with the current script invocation the abort
/// algorithms dispatch through.
pub struct AbortBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub invoker: &'a dyn AbortSignalInvocation,
    pub receiver: u64,
}

impl AbortBinding<'_> {
    fn WithController<T>(&self, f: impl FnOnce(&AbortController) -> T) -> IDLResult<T> {
        let object = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        let controller = object
            .AsAny()
            .downcast_ref::<AbortController>()
            .ok_or_else(Illegal)?;
        Ok(f(controller))
    }
    fn Signal(&self) -> IDLResult<Rc<AbortSignal>> {
        Signal(self.store, self.receiver).ok_or_else(Illegal)
    }
    /// Bind a new signal at the already allocated wrapper `id`.
    fn Bind(&self, id: u64, signal: Rc<AbortSignal>) -> HostObjectRef {
        self.store.StoreAt(id, signal.clone());
        self.store.Trace(signal);
        HostObjectRef { id }
    }
}

impl AbortControllerImpl for AbortBinding<'_> {
    /// AbortController::Create (abort_controller.cc:16-25).
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        let store = self.store;
        let signal_id = store.Allocate();
        let controller = AbortController::new(store.AbortSignalContext(signal_id));
        let id = store.Allocate();
        store.StoreAt(signal_id, controller.Signal().clone());
        store.StoreAt(id, controller.clone());
        store.Trace(controller);
        Ok(HostObjectRef { id })
    }
    fn signal(&self) -> IDLResult<HostObjectRef> {
        let signal = self.WithController(|controller| controller.Signal().clone())?;
        Ok(HostObjectRef {
            id: self.store.EnsureObject(signal),
        })
    }
    /// AbortController::abort (abort_controller.cc:37-46).
    fn abort(&mut self, reason: Option<HostValue>) -> IDLResult<()> {
        let signal = self.WithController(|controller| controller.Signal().clone())?;
        signal.SignalAbort(self.invoker, value(reason.unwrap_or_default()));
        Ok(())
    }
}

impl AbortSignalImpl for AbortBinding<'_> {
    /// AbortSignal::abort (abort_signal.cc:94-109).
    fn abort(&mut self, reason: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let id = self.store.Allocate();
        let reason = value(reason.unwrap_or_default());
        let signal = if self.invoker.IsUndefined(&reason) {
            AbortSignal::StaticAbortWithoutReason(self.store.AbortSignalContext(id), self.invoker)
        } else {
            AbortSignal::StaticAbort(self.store.AbortSignalContext(id), reason)
        };
        Ok(self.Bind(id, signal))
    }
    /// AbortSignal::timeout (abort_signal.cc:118-140).
    fn timeout(&mut self, milliseconds: u64) -> IDLResult<HostObjectRef> {
        if !self.store.HasTimeoutScheduler() {
            return Err(IDLException::Script(ScriptException {
                thrown: None,
                exception: Some(JavaScriptException {
                    kind: JavaScriptExceptionKind::kRuntimeError,
                    message: "native AbortSignal timer runner is unavailable".into(),
                    ..Default::default()
                }),
            }));
        }
        let id = self.store.Allocate();
        let signal = AbortSignal::Timeout(self.store.AbortSignalContext(id), milliseconds);
        Ok(self.Bind(id, signal))
    }
    /// AbortSignal::any (abort_signal.cc:111-116).
    fn any(&mut self, signals: Vec<HostObjectRef>) -> IDLResult<HostObjectRef> {
        let sources = signals
            .into_iter()
            .map(|signal| self.store.SignalFromValue(&HostValue::Object(signal)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(Illegal)?;
        let id = self.store.Allocate();
        let signal = AbortSignal::Composite(self.store.AbortSignalContext(id), &sources);
        Ok(self.Bind(id, signal))
    }
    fn aborted(&self) -> IDLResult<bool> {
        Ok(self.Signal()?.Aborted())
    }
    fn reason(&self) -> IDLResult<HostValue> {
        Ok(host(&self.Signal()?.Reason(self.invoker)))
    }
    /// AbortSignal::throwIfAborted (abort_signal.cc:149-155): the reason
    /// itself is thrown.
    fn throwIfAborted(&mut self) -> IDLResult<()> {
        self.Signal()?.ThrowIfAborted().map_err(|reason| {
            IDLException::Script(ScriptException {
                thrown: Some(host(&reason)),
                exception: None,
            })
        })
    }
}
