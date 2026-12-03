//! Concrete external resource values used by the native compositor family.
//!
//! The cc resource pool owns reuse, accounting and release policy. The
//! transferable, returned and shared-image values are components/viz/common
//! (`viz_common`); the actual shared image remains an injected platform object
//! behind `SharedImageBackend`. This module does not allocate pixels or
//! implement a second resource pool.

use crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage;
use crate::cc::trees::layer_tree_host_impl::services::HostDisplayColorSpaces;

// Source vocabulary: ui/gfx/color_space.h:50-153,413-429.
pub use layerize_commit::color_space::{
    ColorMatrixId, ColorPrimaryId, ColorRangeId, ColorTransferId, RasterColorSpace,
};
// ui/gfx/display_color_spaces.h (a cc/viz shared value).
pub use compositor_values::display_color_spaces::RasterDisplayColorSpaces;

impl HostDisplayColorSpaces<RasterColorSpace> for RasterDisplayColorSpaces {
    fn GetRasterAndCompositeColorSpace(&self, usage: ContentColorUsage) -> RasterColorSpace {
        RasterDisplayColorSpaces::GetRasterAndCompositeColorSpace(self, usage)
    }
    fn GetHdrHeadroom(&self) -> f32 {
        RasterDisplayColorSpaces::GetHdrHeadroom(self)
    }
}

// Sync-token, returned-resource, shared-image and transferable values are viz
// values; their resource-pool facets live in compositor_resource.
pub use viz_common::returned_resource::{
    CommandBufferNamespace, RasterReturnedResource, RasterSyncToken,
};
pub use viz_common::shared_image::{
    RasterBufferUsage, RasterDumpGuid, RasterSharedImage, RasterWriteMapping, SharedImageBackend,
};
pub use viz_common::transferable_resource::{
    RasterResourceSource, RasterSynchronizationType, RasterTransferableResource,
};

impl crate::cc::trees::layer_tree_host_impl::services::HostUISharedImage<RasterSyncToken>
    for RasterSharedImage
{
    fn creation_sync_token(&self) -> RasterSyncToken {
        RasterSharedImage::creation_sync_token(self)
    }
    fn UpdateDestructionSyncToken(&mut self, token: &RasterSyncToken) {
        RasterSharedImage::UpdateDestructionSyncToken(self, token);
    }
}

