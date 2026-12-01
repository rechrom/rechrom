//! The Window's GPU (Chromium modules/webgpu/gpu.cc at 6c1d401f) in the
//! Window's wrapper store: GPU::gpu's Navigator supplement, created on the
//! first `navigator.gpu` read and answered with the same wrapper
//! afterwards ([SameObject]), and the generated GPU members.

use crate::bindings::{DeclaresMember, DispatchGPU, GPUBinding};
use crate::GPU;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectTraceChange as C, HostResult, HostValue,
    JavaScriptExceptionKind, JavaScriptHostRuntime,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use webapi_bindings::idl::IDLOperation;
use webapi_bindings::wrapper_store::{GeneratedCall, NativeObjectStore};

/// The host graph root reason of a Window-owned wrapper (the History's).
const WINDOW_OWNED_ROOT: u64 = 9;

/// The Window's GPU, created on the first navigator.gpu read.
#[derive(Default)]
pub struct WindowGPUState {
    gpu: RefCell<Option<Rc<GPU>>>,
}

/// The Window's wrapper store as the GPU members borrow it.
pub trait GPUStore: NativeObjectStore<Native = dyn ScriptNativeObject> {
    /// The GPU state of this Window.
    fn GPUState(&self) -> &WindowGPUState;
}

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

/// The GPU members, for every Window store.
pub trait WindowGPU: GPUStore + Sized {
    /// NavigatorGPU::gpu -> GPU::gpu (gpu.cc:136-143): the Window's one GPU
    /// wrapper. `None` until the store's namespace exists and after
    /// teardown.
    fn GPUWrapper(&self) -> Option<HostValue> {
        if self.IsContextDestroyed() || !self.HasNamespace() {
            return None;
        }
        let slot = &self.GPUState().gpu;
        let created = slot.borrow().is_none();
        let gpu = slot.borrow_mut().get_or_insert_with(|| Rc::new(GPU)).clone();
        let id = self.EnsureObject(gpu);
        if created {
            // The Navigator supplement is traced by the Navigator, which
            // lives as long as the Window: root its wrapper for the
            // context's lifetime (as the Window's History).
            self.Publish(vec![C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: true,
            }]);
        }
        Some(self.NativeValue(id))
    }

    /// ExecutionContext teardown releases the GPU wrapper's root.
    fn GPUContextDestroyed(&self) {
        let Some(gpu) = self.GPUState().gpu.borrow().clone() else {
            return;
        };
        if let Some(id) = self.WrapperId(gpu.ScriptIdentity()) {
            self.Publish(vec![C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: false,
            }]);
        }
    }

    /// The GPU bound to wrapper `id`.
    fn GPUOf(&self, id: u64) -> Option<Rc<GPU>> {
        let object: Rc<dyn Any> = self.ScriptObject(id)?;
        object.downcast().ok()
    }

    /// One generated GPU member on wrapper `receiver`, with the realm
    /// runtime (requestAdapter's promise).
    fn DispatchGPUGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if self.GPUOf(receiver).is_none() {
            return IllegalInvocation();
        }
        let mut binding = GPUBinding { runtime };
        DispatchGPU(&mut binding, operation, member, args)
            .filter(|result| result.handled)
            .unwrap_or_else(IllegalInvocation)
    }
}

impl<S: GPUStore> WindowGPU for S {}

/// The generated GPU operations (gpu.idl) on the Window store's GPU,
/// prepared as a continuation with the realm runtime (requestAdapter
/// returns a promise). `local` resolves a receiver to its wrapper id in
/// the store's namespace.
pub fn PrepareGPUMember<S: WindowGPU>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    if call.member != "__domInvoke" {
        return None;
    }
    let Some(GeneratedCall::Operation {
        receiver,
        member,
        arguments,
    }) = GeneratedCall::Read(call)
    else {
        return None;
    };
    if member.starts_with("__") || !DeclaresMember(member) {
        return None;
    }
    let id = local(receiver)?;
    store.GPUOf(id)?;
    let owner = store.clone();
    let member = member.to_owned();
    let arguments = arguments.to_vec();
    Some(Box::new(move |runtime| {
        owner.DispatchGPUGenerated(id, IDLOperation::Call, &member, &arguments, runtime)
    }))
}
