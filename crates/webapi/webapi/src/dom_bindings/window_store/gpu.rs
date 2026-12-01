//! The Window's GPU (`webapi_webgpu`, Chromium modules/webgpu/gpu.cc at
//! 6c1d401f) in its wrapper store: GPU::gpu's Navigator supplement, created
//! on the first `navigator.gpu` read and answered with the same wrapper
//! afterwards ([SameObject]), and the generated GPU members.
use super::*;
use webapi_bindings::idl::IDLOperation;
use webapi_webgpu::bindings::{DispatchGPU, GPUBinding};
use webapi_webgpu::GPU;

/// The host graph root reason of a Window-owned wrapper (the History's).
const WINDOW_OWNED_ROOT: u64 = 9;

impl WindowWrapperStore {
    /// NavigatorGPU::gpu -> GPU::gpu (gpu.cc:136-143): the Window's one GPU
    /// wrapper. `None` until the store's namespace exists and after
    /// teardown.
    pub(in crate::dom_bindings) fn GPUWrapper(&self) -> Option<HostValue> {
        if self.destroyed.get() || self.namespace.borrow().Upgrade().is_none() {
            return None;
        }
        let created = self.gpu.borrow().is_none();
        let gpu = self.gpu.borrow_mut().get_or_insert_with(|| Rc::new(GPU)).clone();
        let id = self.EnsureObject(gpu);
        if created {
            // The Navigator supplement is traced by the Navigator, which
            // lives as long as the Window: root its wrapper for the
            // context's lifetime (as the Window's History).
            self.Publish([C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: true,
            }]);
        }
        Some(self.NativeValue(id))
    }

    /// ExecutionContext teardown releases the GPU wrapper's root.
    pub(super) fn GPUContextDestroyed(&self) {
        let Some(gpu) = self.gpu.borrow().clone() else {
            return;
        };
        if let Some(&id) = self.identities.borrow().get(&gpu.ScriptIdentity()) {
            self.Publish([C::Root {
                id,
                reason: WINDOW_OWNED_ROOT,
                rooted: false,
            }]);
        }
    }

    /// The GPU bound to wrapper `id`.
    pub(in crate::dom_bindings) fn GPUOf(&self, id: u64) -> Option<Rc<GPU>> {
        self.NativeObject(id)?.downcast().ok()
    }

    /// One generated GPU member on wrapper `receiver`, with the realm
    /// runtime (requestAdapter's promise).
    pub(in crate::dom_bindings) fn DispatchGPUGenerated(
        &self,
        receiver: u64,
        operation: IDLOperation,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        if self.GPUOf(receiver).is_none() {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        }
        let mut binding = GPUBinding { runtime };
        DispatchGPU(&mut binding, operation, member, args)
            .filter(|result| result.handled)
            .unwrap_or_else(|| {
                HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
            })
    }
}
