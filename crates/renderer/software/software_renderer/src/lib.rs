//! CPU renderer for Viz display passes using Skia Canvas.
//! The current implementation uses host-readable surfaces. Allocation, Canvas playback
//! and output pixels stay here; traversal and damage decisions stay in Renderer.
mod adapter;
mod engine;
mod filters;
mod surface;
mod target;

pub use engine::SoftwareRenderer;
#[cfg(all(target_vendor = "apple", feature = "metal_surface"))]
pub use surface::MetalSurface;
pub use surface::{BackendCapabilities, BackendPreference, RenderSurface, RenderSurfaceDescriptor};
pub use target::{swizzle_bgra_to_rgba, HostPixelStorage, PixelFormat, PixelStorage, RenderTarget};
pub use video_sampling::{IVideoSamplingEngine, VideoSamplingEngine};
