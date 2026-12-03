//! The cc resource facets of the viz sync-token and returned-resource values
//! (`viz_common::returned_resource`).
pub use viz_common::returned_resource::{
    CommandBufferNamespace, RasterReturnedResource, RasterSyncToken,
};


use crate::client_resource_lifecycle::ReturnedClientResource;
use crate::resource_pool_boundary::ResourceSyncToken;
use crate::ResourceId;

impl ResourceSyncToken for RasterSyncToken {
    // Source: gpu/command_buffer/common/sync_token.h:66-68.
    fn HasData(&self) -> bool {
        RasterSyncToken::HasData(self)
    }
}

impl ReturnedClientResource<RasterSyncToken> for RasterReturnedResource {
    fn Id(&self) -> ResourceId {
        self.id
    }
    fn Count(&self) -> i32 {
        self.count
    }
    fn Lost(&self) -> bool {
        self.lost
    }
    fn SyncToken(&self) -> &RasterSyncToken {
        &self.sync_token
    }
}

// ResourcePool names the viz shared-image and transferable values directly
// (resource_pool.rs); they need no resource-pool facet.
