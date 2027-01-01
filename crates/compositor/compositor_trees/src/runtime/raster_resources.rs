//! Injected resource bridge for the canonical ResourcePool/RasterBufferProvider.
//! Only native allocation/replay capabilities live here. The source pool owns
//! lease state and budgets; TileManager owns scheduling and completion order.
use crate::cc::resources::resource_pool::IResourcePool;
use crate::cc::resources::resource_pool::InUsePoolResource;
use crate::cc::trees::layer_tree_host_impl::services::{
    HostImplContextProviderId, HostImplTaskRunnerId, HostSharedImageInterfaceId,
};
use crate::cc::trees::layer_tree_impl::services::ResourceId;
use crate::runtime::execution::EngineTask;
use crate::runtime::execution::EngineTaskQueue;
use crate::runtime::paint::TileRasterBuffer;
use crate::runtime::resources::RasterBufferUsage;
use crate::runtime::resources::RasterColorSpace;
use crate::runtime::resources::RasterSharedImage;
use compositor_resource::resource_pool_boundary::{
    PoolSharedImageInterface, SharedImageDescriptor, SharedImageTestDescriptor,
};
use compositor_tile::tile_manager::{TileManagerRasterFlush, TileManagerRasterQueryQueue};
use compositor_tile::tile_manager_services::RasterBufferProvider;
use raster_contracts::{IRasterEngine, RasterOutput, RasterRequest};
use std::{
    io,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
};

/// Allocation identity belongs to the impl host and survives sink replacement.
pub struct SharedImageInit<'a> {
    pub raster: &'a Arc<TileRasterContext>,
}

// Kept: gpu::SharedImageInterface (gpu/command_buffer/client/shared_image_interface.h).
pub trait ISharedImageEngine {
    fn CreateSharedImages(&self, init: SharedImageInit<'_>) -> Arc<dyn PoolSharedImageInterface>;
}

pub struct SharedImageEngine;

impl ISharedImageEngine for SharedImageEngine {
    fn CreateSharedImages(&self, init: SharedImageInit<'_>) -> Arc<dyn PoolSharedImageInterface> {
        Arc::new(RasterPoolImages {
            raster: init.raster.clone(),
            ids: RasterAllocationIds::new(),
        })
    }
}

/// The host selects the cc raster path using the live sink's contexts.
pub enum RasterBufferMode<'a> {
    Software,
    ZeroCopy,
    OneCopy {
        runner: HostImplTaskRunnerId,
        compositor: HostImplContextProviderId,
        worker: HostImplContextProviderId,
        use_partial_raster: bool,
        max_staging_bytes: i32,
        overlay_candidate: bool,
    },
    Gpu {
        compositor: HostImplContextProviderId,
        worker: HostImplContextProviderId,
        overlay_candidate: bool,
        max_tile_size: layerize_commit::geometry::Size,
        queries: Option<&'a Arc<TileManagerRasterQueryQueue>>,
    },
}

/// Sink-scoped access to the shared allocator and the actual playback backend.
pub struct RasterBufferProviderInit<'a> {
    pub mode: RasterBufferMode<'a>,
    pub interface: HostSharedImageInterfaceId,
    pub images: &'a Arc<dyn PoolSharedImageInterface>,
    pub raster: &'a Arc<TileRasterContext>,
}

// Kept: cc::LayerTreeHostImpl::CreateRasterBufferProvider (cc/trees/layer_tree_host_impl.cc:4384-4430).
pub trait IRasterBufferProviderEngine {
    fn CreateProvider(&self, init: RasterBufferProviderInit<'_>) -> Box<dyn RasterBufferProvider>;
}

pub struct RasterBufferProviderEngine;

impl IRasterBufferProviderEngine for RasterBufferProviderEngine {
    fn CreateProvider(&self, init: RasterBufferProviderInit<'_>) -> Box<dyn RasterBufferProvider> {
        assert!(
            matches!(init.mode, RasterBufferMode::Software),
            "software frame sink required"
        );
        Box::new(ZeroCopyRasterBufferProvider {
            images: init.images.clone(),
            raster: init.raster.clone(),
        })
    }
}

/// Native allocation identities are independent of Viz's imported-resource
/// identities. This allocator owns no pool, backing, pixel or exported frame.
struct RasterAllocationIds(AtomicU32);
impl RasterAllocationIds {
    pub fn new() -> Self {
        Self(AtomicU32::new(1))
    }
    fn Next(&self) -> ResourceId {
        let id = self
            .0
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .expect("raster allocation identity exhausted");
        ResourceId(id)
    }
}

/// One handle per worker task. The decode cache retains only the failure
/// queue and its scaler, so it cannot extend the lifetime of the engine.
pub struct TileRasterContext {
    pub engine: Arc<dyn IRasterEngine>,
    pub failure: EngineRasterFailure,
}

#[derive(Clone)]
pub struct EngineRasterFailure(EngineTaskQueue);
impl EngineRasterFailure {
    pub fn new(commands: EngineTaskQueue) -> Self {
        Self(commands)
    }
    pub fn OnRasterFailure(&self, error: io::Error) {
        self.0.Push(EngineTask::RasterFailure(error));
    }
}

/// Source shared-image calls retain the actual native image returned by the
/// pixel backend. Neither service nor allocator stores a pool/owner backpointer.
struct RasterPoolImages {
    raster: Arc<TileRasterContext>,
    ids: RasterAllocationIds,
}
impl RasterPoolImages {
    fn Allocate(
        &self,
        size: layerize_commit::geometry::Size,
        format: &compositor_resource::resource_types::SharedImageFormat,
        color_space: &RasterColorSpace,
    ) -> Option<RasterSharedImage> {
        match self
            .raster
            .engine
            .Raster(RasterRequest::AllocateTile {
                resource: self.ids.Next(),
                size,
                format,
                color: color_space,
            })
            .and_then(RasterOutput::IntoSharedImage)
        {
            Ok(image) => Some(image),
            Err(error) => {
                self.raster.failure.OnRasterFailure(error);
                None
            }
        }
    }
}
impl PoolSharedImageInterface for RasterPoolImages {
    fn CreateSharedImage(
        &self,
        descriptor: SharedImageDescriptor<'_, RasterColorSpace>,
        _buffer_usage: Option<RasterBufferUsage>,
    ) -> Option<RasterSharedImage> {
        self.Allocate(*descriptor.size, descriptor.format, descriptor.color_space)
    }
    fn CreateSharedImageForSoftwareCompositor(
        &self,
        descriptor: SharedImageDescriptor<'_, RasterColorSpace>,
    ) -> Option<RasterSharedImage> {
        self.Allocate(*descriptor.size, descriptor.format, descriptor.color_space)
    }
    fn CreateSharedImageForTesting(
        &self,
        descriptor: SharedImageTestDescriptor<'_, RasterColorSpace>,
        _texture_target: u32,
    ) -> Option<RasterSharedImage> {
        self.Allocate(*descriptor.size, descriptor.format, descriptor.color_space)
    }
}

struct ZeroCopyRasterBufferProvider {
    images: Arc<dyn PoolSharedImageInterface>,
    raster: Arc<TileRasterContext>,
}
impl RasterBufferProvider for ZeroCopyRasterBufferProvider {
    // cc/raster/zero_copy_raster_buffer_provider.cc:190,203-209. Playback
    // publishes synchronously and leaves no commands to flush on a worker.
    fn RasterFlushCapability(&self) -> Option<Arc<dyn TileManagerRasterFlush>> {
        None
    }
    fn SetReadyToDrawCallback(
        &self,
        _resources: &mut dyn Iterator<Item = &InUsePoolResource>,
        _callback: compositor_values::task_runner::OnceClosure,
        _previous: u64,
    ) -> u64 {
        0
    }
    fn Shutdown(&mut self) {
        if let Err(error) = self
            .raster
            .engine
            .Raster(RasterRequest::Shutdown)
            .and_then(RasterOutput::Finish)
        {
            self.raster.failure.OnRasterFailure(error);
        }
    }
    fn NotifyWorkSubmitted(&mut self) {
        if let Err(error) = self
            .raster
            .engine
            .Raster(RasterRequest::WorkSubmitted)
            .and_then(RasterOutput::Finish)
        {
            self.raster.failure.OnRasterFailure(error);
        }
    }
    // Source: cc/raster/zero_copy_raster_buffer_provider.cc:197-201.
    // Playback publishes the raster resource before the worker task completes;
    // completed zero-copy resources have no deferred GPU work to wait for.
    fn IsResourceReadyToDraw(&self, _resource: &InUsePoolResource) -> bool {
        true
    }

    fn CanPartialRasterIntoProvidedResource(&self) -> bool {
        self.raster
            .engine
            .Query()
            .CanPartialRasterIntoProvidedResource()
    }
    fn AcquireBufferForRaster(
        &mut self,
        resource: &InUsePoolResource,
        pool: &mut dyn IResourcePool,
        resource_content_id: u64,
        previous_content_id: u64,
    ) -> Option<compositor_tile::tile_types::RasterBuffer> {
        // Source boundary: cc/raster/zero_copy_raster_buffer_provider.cc:38-55.
        // The current host-readable branch installs the real backing before playback,
        // then records that same image's creation sync token. Installation
        // calls canonical ResourcePool::OnBackingAllocated on the live pool.
        if resource.WithBacking(|backing| backing.is_none()) {
            resource.InstallSoftwareBacking(
                self.images.as_ref(),
                "ZeroCopyRasterBufferProviderSoftware",
                pool,
            );
            resource.WithBacking(|backing| {
                let backing = backing.expect("source installed backing");
                let image = backing
                    .shared_image()
                    .expect("source software shared image");
                backing.set_mailbox_sync_token(image.creation_sync_token());
            });
        }
        let id = resource.WithBacking(|backing| {
            backing
                .expect("source backing")
                .shared_image()
                .expect("source software shared image")
                .RasterAllocationId()
        });
        let buffer = self
            .raster
            .engine
            .Raster(RasterRequest::AcquireTile {
                resource: id,
                size: *resource.size(),
                format: resource.format(),
                resource_content_id,
                previous_content_id,
            })
            .and_then(RasterOutput::IntoTileBuffer);
        match buffer {
            Ok(buffer) => Some(Box::new(TileRasterBuffer::new(self.raster.clone(), buffer))),
            Err(error) => {
                self.raster.failure.OnRasterFailure(error);
                None
            }
        }
    }
}
