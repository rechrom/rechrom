//! NavigatorGPU is a supplement of the Window's Navigator.
use super::*;
use webapi_webgpu::window_gpu::{GPUStore, PrepareGPUMember, WindowGPU, WindowGPUState};

pub struct WebGPU;
impl WebApiFeature for WebGPU {
    fn install(self, registry: &mut WebApiRegistry) {
        use webapi_webgpu::bindings::*;
        registry.bindings(INTERFACES, BOOTSTRAP_SOURCE);
        registry.readonly("Navigator", "gpu");
        registry.window(|store| {
            Rc::new(NavigatorGPU {
                store,
                state: Default::default(),
            })
        });
    }
}
struct NavigatorGPU {
    store: Rc<WindowWrapperStore>,
    state: WindowGPUState,
}
impl NativeObjectStore for NavigatorGPU {
    type Native = dyn ScriptNativeObject;
    fn Wrappers(&self) -> &WrapperStore<Self::Native> {
        self.store.Wrappers()
    }
}
impl GPUStore for NavigatorGPU {
    fn PreferRgba8Canvas(&self) -> bool {
        self.store.PreferRgba8Canvas()
    }
    fn GPUState(&self) -> &WindowGPUState {
        &self.state
    }
}
impl WindowSupplement for NavigatorGPU {
    fn prepare(
        self: Rc<Self>,
        call: &HostCall<'_>,
        local: &LocalObject<'_>,
    ) -> Option<HostContinuation> {
        if attribute(call, "Navigator", "gpu")
            && webapi_window::window_calls::WindowObjectReceiver(call)
                == Some(webapi_window::window_objects::NAVIGATOR)
        {
            return Some(Box::new(move |_| {
                webapi_bindings::host_result::value(self.GPUWrapper().unwrap_or(HostValue::Null(
                    javascript::javascript_runtime::JavaScriptNull,
                )))
            }));
        }
        PrepareGPUMember(&self, call, local)
    }
    fn implements(&self, receiver: u64, interface: &str) -> Option<bool> {
        (interface == "GPU").then(|| self.GPUOf(receiver).is_some())
    }
    fn context_destroyed(&self) {
        self.GPUContextDestroyed();
    }
}
