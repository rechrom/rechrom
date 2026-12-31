//! Skia execution backend for the source-mapped Renderer management core.
//! The current implementation uses host-readable surfaces. Allocation, Canvas playback
//! and output pixels stay here; traversal and damage decisions stay in Renderer.
mod adapter;
mod filters;
mod software;
mod surface;
mod target;
mod video;

pub use software::TranslatedSoftwareRenderer as RendererSkiaBackend;
#[cfg(all(target_vendor = "apple", feature = "metal_surface"))]
pub use surface::MetalSurface;
pub use surface::{BackendCapabilities, BackendPreference, RenderSurface, RenderSurfaceDescriptor};
pub use target::{swizzle_bgra_to_rgba, HostPixelStorage, PixelFormat, PixelStorage, RenderTarget};
