//! Native UI/resource owners for HostImpl. Pixel storage and Skia surface
//! operations are provided by the external raster backend, never reimplemented
//! in the compositor. Each wrapper retains exactly the supplied native owner.
use crate::cc::trees::layer_tree_host_impl::services::HostUIResourceImageInfo;
use crate::cc::trees::layer_tree_host_impl::services::HostUISharedMapping;

/// A default native WritableSharedMemoryMapping is invalid. The CPU embedding
/// never maps a UIResourceData's shared memory (UI pixels go through the
/// raster write mapping below), so only the invalid default exists here.
#[derive(Default)]
pub struct SharedMemoryMapping;
// cc::UIResourceBitmap is a shared cc value (cc/resources/ui_resource_bitmap.h).
pub use layerize_commit::ui_resource::{RawUIBitmap, UIBitmap};
// The UI-resource raster values the injected raster service produces
// (cc_raster::ui_resource); the image-info facet is LayerTreeHostImpl's.
pub use cc_raster::ui_resource::{SourceBitmap, UICanvas, UIImage, UIImageInfo, UISurface, UiImage};
impl HostUIResourceImageInfo for UIImageInfo {
    fn minRowBytes(&self) -> usize {
        self.min_row_bytes
    }
}
/// Native UI plane projection of the same exclusively mapped raster backing.
/// This adapter owns only the external write lease; dropping it publishes the
/// pixels through that lease's allocation owner, without a compositor cache.
struct RasterSharedWriteMapping(Box<dyn super::resources::RasterWriteMapping>);
impl HostUISharedMapping for RasterSharedWriteMapping {
    fn GetMemoryForPlane(&mut self, plane: usize) -> &mut [u8] {
        assert_eq!(
            plane, 0,
            "native N32 UI shared images have exactly one plane"
        );
        self.0.bytes_mut()
    }
}
pub struct SharedMapping(pub Box<dyn HostUISharedMapping>);
impl SharedMapping {
    pub fn FromRasterWriteMapping(mapping: Box<dyn super::resources::RasterWriteMapping>) -> Self {
        Self(Box::new(RasterSharedWriteMapping(mapping)))
    }
}
impl HostUISharedMapping for SharedMapping {
    fn GetMemoryForPlane(&mut self, plane: usize) -> &mut [u8] {
        self.0.GetMemoryForPlane(plane)
    }
}
