//! The generated GPU interface (idl/gpu.idl) over the Window's [`GPU`]
//! (Chromium modules/webgpu/gpu.cc at 6c1d401f), and the area's
//! registration entries and bootstrap installation.
//!
//! The facade keeps the Window's one GPU in its wrapper store
//! (GPU::gpu's Navigator supplement), answers Navigator.gpu with its
//! wrapper and dispatches the generated members here with the realm
//! runtime (requestAdapter's promise is created and settled in the call).

use crate::idl;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptHostRuntime, JavaScriptNull};
use std::any::Any;
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult, ScriptException};

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// GPU (gpu.h): the Window's WebGPU entry point. Rechrom has no Dawn
/// control client (`dawn_control_client_` is never created), so it holds
/// no state.
#[derive(Default)]
pub struct GPU;

impl ScriptNativeObject for GPU {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "GPU"
    }
}

/// Whether the native object of a Window store wrapper implements the
/// generated interface `interface`.
pub fn Implements(object: &dyn ScriptNativeObject, interface: &str) -> bool {
    interface == "GPU" && object.AsAny().is::<GPU>()
}

/// The receiver of one generated GPU member: the realm runtime (promises).
pub struct GPUBinding<'a> {
    pub runtime: &'a mut dyn JavaScriptHostRuntime,
}

impl GPUBinding<'_> {
    /// ScriptPromiseResolver::Resolve on a new resolver (Promise.resolve in
    /// the current realm).
    fn Resolved(&mut self, value: HostValue) -> IDLResult<HostValue> {
        let result = self.runtime.PromiseResolve(&value);
        if result.thrown.is_some() || result.exception.is_some() {
            return Err(IDLException::Script(ScriptException {
                thrown: result.thrown,
                exception: result.exception,
            }));
        }
        Ok(result.value)
    }
}

// cpp: third_party/blink/renderer/modules/webgpu/gpu.cc
impl idl::GPUImpl for GPUBinding<'_> {
    /// GPU::requestAdapter (gpu.cc:378-397) -> RequestAdapterImpl
    /// (gpu.cc:250-290): an unknown featureLevel resolves null ("Unknown
    /// feature level"); any other request finds no Dawn control client,
    /// so OnRequestAdapterCallback (gpu.cc:183-221) resolves null ("Failed
    /// to create WebGPU Context Provider"). Both paths resolve null and
    /// requestAdapter never rejects; the console warnings are not
    /// reported.
    fn requestAdapter(&mut self, _options: idl::GPURequestAdapterOptions) -> IDLResult<HostValue> {
        self.Resolved(HostValue::Null(JavaScriptNull))
    }
    /// GPU::getPreferredCanvasFormat (gpu.cc:399-411): RGBA8Unorm on
    /// Android and Linux (mesa BGRA interop bugs), BGRA8Unorm elsewhere.
    fn getPreferredCanvasFormat(&mut self) -> IDLResult<idl::GPUTextureFormat> {
        if cfg!(any(target_os = "android", target_os = "linux")) {
            Ok(idl::GPUTextureFormat::Rgba8unorm)
        } else {
            Ok(idl::GPUTextureFormat::Bgra8unorm)
        }
    }
}

/// Dispatch `member` of the generated GPU interface; `None` when GPU binds
/// no such member natively.
pub fn DispatchGPU(
    binding: &mut GPUBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    idl::DispatchGPU(binding, operation, member, arguments)
}

/// Whether GPU declares member `member` (an inherited or unknown member
/// belongs to another binding).
pub fn DeclaresMember(member: &str) -> bool {
    idl::GPU_INTERFACE.Member(member).is_some()
}
