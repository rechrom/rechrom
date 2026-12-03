//! The frame resources the embedding moves between the impl half and Viz:
//! the transferable resources of a submitted frame (with their raster read
//! leases) and the returned resources of `CompositorMutation::ReclaimResources`.

pub use crate::{RasterResourceLease, TransferableResource};
// components/viz/common/resources/transferable_resource.h and
// returned_resource.h.
pub use viz_common::returned_resource::RasterReturnedResource;
pub use viz_common::transferable_resource::RasterTransferableResource;
