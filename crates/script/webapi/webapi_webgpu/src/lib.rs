//! WebAPI WebGPU area (Blink third_party/blink/renderer/modules/webgpu):
//! the WebGPU script surface over the WebGPU engine in `crates/graphics/gpu/webgpu`.
//!
//! Wave B2: the NotSupported surface. At the pinned revision NavigatorGPU
//! has no RuntimeEnabled flag, so Blink exposes `navigator.gpu`
//! ([SameObject]; GPU::gpu creates the Navigator supplement, gpu.cc:136-143)
//! whether or not a GPU exists, and without a usable Dawn control client
//! GPU::RequestAdapterImpl resolves `requestAdapter()` with null and never
//! rejects (gpu.cc:250-290, OnRequestAdapterCallback gpu.cc:183-221).
//! `crates/graphics/gpu/webgpu` has no adapter, so this area binds exactly that:
//!
//! - `idl/`: Chromium's gpu.idl (wgslLanguageFeatures commented out: a
//!   setlike), gpu_request_adapter_options.idl and the GPUTextureFormat
//!   enum of gpu_texture_descriptor.idl; build.rs binds GPU's
//!   requestAdapter and getPreferredCanvasFormat natively.
//! - [`GPU`]: the Window's one GPU, a native object of the facade's Window
//!   store; NavigatorGPU.gpu (webapi_window's navigator_gpu.idl, a host
//!   member of Navigator) is answered by the facade with its wrapper.
//! - GPUAdapter / GPUDevice and the rest of the API are not exposed until
//!   the engine has an adapter.
//!
//! Dependencies: `webapi_bindings`, `javascript`, `interaction` (the
//! ScriptNativeObject trait of the Window store) only; never `webapi` or
//! another `webapi_*` area (crates/script/webapi/README.md, `tools/crate_ladder`).
#![allow(non_snake_case)]

mod idl;
pub mod bindings;
pub mod window_gpu;

pub use bindings::GPU;
