//! WebAPI WebGPU area (Blink third_party/blink/renderer/modules/webgpu):
//! the future WebGPU script surface (navigator.gpu, GPUAdapter, GPUDevice,
//! GPUCanvasContext, ...) over the WebGPU engine in `crates/gpu/webgpu`.
//!
//! Empty on purpose. No interface is exposed yet: installing
//! `navigator.gpu` would make WebGPU feature detection succeed, which is a
//! behaviour change, so it waits until the engine translates the API.
//!
//! `idl/` holds Chromium's navigator_gpu.idl (the NavigatorGPU mixin that
//! adds `Navigator.gpu` / `WorkerNavigator.gpu`) and gpu.idl (the GPU
//! interface: requestAdapter, getPreferredCanvasFormat,
//! wgslLanguageFeatures) at the pinned revision, as documentation of the
//! entry point this area will bind. They are not generated or installed:
//! this crate has no build.rs and no `webidl_codegen` dependency. When the
//! area is bound, a build.rs calls `webidl_codegen::GenerateBindings` over
//! them (plus the GPUAdapter / GPUDevice / GPURequestAdapterOptions files
//! they name), NavigatorGPU becomes a mixin of the window area's Navigator
//! through the facade, and phase B2's NotSupported surface decides what
//! `requestAdapter()` resolves to.
//!
//! Dependencies (once it has code): `webapi_bindings`, `javascript`, the
//! `webgpu` engine facade and value roots only; never `webapi` or another
//! `webapi_*` area (crates/webapi/README.md, `tools/crate_ladder`).
