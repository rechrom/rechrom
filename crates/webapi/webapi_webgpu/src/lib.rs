//! WebAPI WebGPU area (Blink third_party/blink/renderer/modules/webgpu):
//! the future WebGPU script surface (navigator.gpu, GPUAdapter, GPUDevice,
//! GPUCanvasContext, ...) over the WebGPU engine in `crates/gpu/webgpu`.
//!
//! Empty on purpose. No interface is exposed yet: installing
//! `navigator.gpu` would make WebGPU feature detection succeed, which is a
//! behaviour change, so it waits until the engine translates the API.
//!
//! Dependencies (once it has code): `webapi_bindings`, `javascript`, the
//! `webgpu` engine facade and value roots only; never `webapi` or another
//! `webapi_*` area (crates/webapi/README.md, `tools/crate_ladder`).
