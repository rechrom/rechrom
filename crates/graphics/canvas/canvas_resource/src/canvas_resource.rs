//! Immutable canvas frames published to Paint/Raster. Split out of
//! `canvas_rendering_context.rs` (Blink's `core/html/canvas/
//! canvas_rendering_context.{h,cc}` boundary); the role corresponds to
//! Blink's `platform/graphics/canvas_resource*` / StaticBitmapImage frames.

#![allow(non_snake_case)]

use std::sync::Arc;

/// Immutable premultiplied canvas output consumed by paint/raster. A context
/// may keep its GPU resource internally; this snapshot is the explicit CPU
/// crossing used until compositor shared-image support is installed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CanvasPixelSnapshot {
    pub width: u32,
    pub height: u32,
    pub row_bytes: usize,
    pub pixels: Vec<u8>,
}

impl CanvasPixelSnapshot {
    /// Validate and pack a backend row-strided RGBA8 snapshot into the tight
    /// storage consumed by PaintImage/SkImage. Chromium's StaticBitmapImage
    /// boundary similarly owns a complete immutable frame rather than a live
    /// rendering-context pointer.
    pub fn IntoTightlyPackedPixels(self) -> Option<Arc<image_resource::PixelBuffer>> {
        let tight_row_bytes = usize::try_from(self.width).ok()?.checked_mul(4)?;
        let rows = usize::try_from(self.height).ok()?;
        let required = self.row_bytes.checked_mul(rows)?;
        if self.row_bytes < tight_row_bytes || self.pixels.len() < required {
            return None;
        }
        if self.row_bytes == tight_row_bytes && self.pixels.len() == required {
            return Some(Arc::new(self.pixels.into()));
        }
        let mut packed = Vec::with_capacity(tight_row_bytes.checked_mul(rows)?);
        for row in self.pixels[..required].chunks_exact(self.row_bytes) {
            packed.extend_from_slice(&row[..tight_row_bytes]);
        }
        Some(Arc::new(packed.into()))
    }
}

/// Immutable canvas frame crossing the Canvas -> Layout/Paint boundary.
/// `dom_node_id` selects the owning LayoutHTMLCanvas while `resource_id` is
/// the stable image identity used by Paint/Raster caching.
#[derive(Clone, Debug)]
pub struct CanvasPaintResource {
    pub dom_node_id: u64,
    pub resource_id: u64,
    pub revision: u64,
    pub width: u32,
    pub height: u32,
    pub origin_clean: bool,
    pub is_clear: bool,
    pub pixels: Arc<image_resource::PixelBuffer>,
}

impl PartialEq for CanvasPaintResource {
    fn eq(&self, other: &Self) -> bool {
        self.dom_node_id == other.dom_node_id
            && self.resource_id == other.resource_id
            && self.revision == other.revision
            && self.width == other.width
            && self.height == other.height
            && self.origin_clean == other.origin_clean
            && self.is_clear == other.is_clear
    }
}

impl Eq for CanvasPaintResource {}
