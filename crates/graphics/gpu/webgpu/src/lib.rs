//! WebGPU engine (placeholder).
//!
//! This package is the future home of the WebGPU engine: the translation of
//! Blink `third_party/blink/renderer/modules/webgpu` (GPUDevice, GPUQueue,
//! GPUBuffer, GPUTexture, GPUCanvasContext state and validation) over the
//! Dawn wire client (`third_party/dawn/src/dawn/wire/client`) and a GPU
//! service backend. Like `webgl`, it will own context state, validation and
//! backend selection, and publish canvas frames and shared images as values;
//! JavaScript bindings and IDL projections stay in `webapi`
//! (crates/graphics/gpu/README.md).
//!
//! Nothing is translated yet; the placeholder type only reserves the facade.

/// Placeholder for the future WebGPU engine facade. Carries no state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WebGpuEngine;
