//! Sample one leased video texture at the resolution selected by the display.
//! The lease stays with Viz. The caller owns the resulting pixels.
#![allow(non_snake_case)]

mod conversion;
mod transfer;

use gfx::geometry::Size;
use std::io;
use viz_common::raster_resource_lease::RasterResourceLease;

/// Borrow the original resource for this call and return tightly packed
/// premultiplied sRGB RGBA8 pixels in row order. Unsupported content uses
/// the display's unsupported-quad policy. Other errors abort the frame.
// Source: components/viz/service/display/skia_renderer.cc:2713-2741.
// Kept: embedder service for TextureDrawQuad YUV sampling, impl in video_sampling.
pub trait IVideoSamplingEngine {
    fn Sample(&mut self, lease: &dyn RasterResourceLease, output: Size) -> io::Result<Vec<u8>>;
}

/// CPU counterpart of Skia's multiplanar YUVA sampling for NV12 leases.
#[derive(Default)]
pub struct VideoSamplingEngine;

impl IVideoSamplingEngine for VideoSamplingEngine {
    fn Sample(&mut self, lease: &dyn RasterResourceLease, output: Size) -> io::Result<Vec<u8>> {
        conversion::sample(raster::MapVideoResourceForRead(lease)?, output)
    }
}
