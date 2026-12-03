//! Injected resource bridge for the canonical ResourcePool/RasterBufferProvider.
//! Only native allocation/replay capabilities live here. The source pool owns
//! lease state and budgets; TileManager owns scheduling and completion order.
use crate::cc::trees::layer_tree_impl::services::ResourceId;
use crate::cc::resources::resource_pool::InUsePoolResource;
use crate::cc::resources::resource_pool::ResourcePool;
use crate::CompositorRasterProvider;
use crate::runtime::types::CpuCompositorTypes;
use crate::runtime::types::CpuSkiaBackend;
use crate::runtime::execution::EngineTask;
use crate::runtime::execution::EngineTaskQueue;
use crate::runtime::paint::TileRasterBuffer;
use crate::runtime::resources::RasterBufferUsage;
use crate::runtime::resources::RasterColorSpace;
use crate::runtime::resources::RasterSharedImage;
use crate::runtime::skia::SkRegion;
use compositor_tile::tile_manager_services::RasterBufferProvider;
use compositor_resource::resource_pool_boundary::{
    PoolSharedImageInterface, SharedImageDescriptor, SharedImageTestDescriptor,
};
use std::{
    io,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
};

/// Native allocation identities are independent of Viz's imported-resource
/// identities. This allocator owns no pool, backing, pixel or exported frame.
pub struct RasterAllocationIds(AtomicU32);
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

pub struct EngineRasterFailure(pub EngineTaskQueue);
impl EngineRasterFailure {
    pub fn OnRasterFailure(&self, error: io::Error) {
        self.0.Push(EngineTask::RasterFailure(error));
    }
}

/// Source shared-image calls retain the actual native image returned by the
/// pixel backend. Neither service nor allocator stores a pool/owner backpointer.
pub struct RasterPoolImages {
    provider: Arc<dyn CompositorRasterProvider>,
    ids: Arc<RasterAllocationIds>,
    failure: Arc<EngineRasterFailure>,
}
impl RasterPoolImages {
    pub fn new(
        provider: Arc<dyn CompositorRasterProvider>,
        ids: Arc<RasterAllocationIds>,
        failure: Arc<EngineRasterFailure>,
    ) -> Self {
        Self {
            provider,
            ids,
            failure,
        }
    }
    fn Allocate(
        &self,
        size: layerize_commit::geometry::Size,
        format: &compositor_resource::resource_types::SharedImageFormat,
        color_space: &RasterColorSpace,
    ) -> Option<RasterSharedImage> {
        match self
            .provider
            .CreateSharedImage(self.ids.Next(), size, format, color_space)
        {
            Ok(image) => Some(image),
            Err(error) => {
                self.failure.OnRasterFailure(error);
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

pub struct ExternalRasterBufferProvider {
    provider: Arc<dyn CompositorRasterProvider>,
    images: RasterPoolImages,
    failure: Arc<EngineRasterFailure>,
}
impl ExternalRasterBufferProvider {
    pub fn new(
        provider: Arc<dyn CompositorRasterProvider>,
        ids: Arc<RasterAllocationIds>,
        failure: Arc<EngineRasterFailure>,
    ) -> Self {
        Self {
            images: RasterPoolImages::new(provider.clone(), ids, failure.clone()),
            provider,
            failure,
        }
    }
}
impl RasterBufferProvider for ExternalRasterBufferProvider {
    fn Shutdown(&mut self) {
        if let Err(error) = self.provider.Shutdown() {
            self.failure.OnRasterFailure(error);
        }
    }
    fn NotifyWorkSubmitted(&mut self) {
        self.provider.NotifyWorkSubmitted();
    }
    // Source: cc/raster/zero_copy_raster_buffer_provider.cc:197-201.
    // Playback publishes the raster resource before the worker task completes;
    // completed zero-copy resources have no deferred GPU work to wait for.
    fn IsResourceReadyToDraw(
        &self,
        _resource: &InUsePoolResource,
    ) -> bool {
        true
    }

    fn CanPartialRasterIntoProvidedResource(&self) -> bool {
        self.provider.CanPartialRasterIntoProvidedResource()
    }
    fn AcquireBufferForRaster(
        &mut self,
        resource: &InUsePoolResource,
        pool: &mut ResourcePool,
        resource_content_id: u64,
        previous_content_id: u64,
    ) -> Option<compositor_tile::tile_types::RasterBuffer> {
        // Source boundary: cc/raster/zero_copy_raster_buffer_provider.cc:38-55.
        // The current host-readable branch installs the real backing before playback,
        // then records that same image's creation sync token. Installation
        // calls canonical ResourcePool::OnBackingAllocated on the live pool.
        if resource.WithBacking(|backing| backing.is_none()) {
            resource.InstallSoftwareBacking(
                &self.images,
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
        match self.provider.AcquireBufferForRaster(
            id,
            *resource.size(),
            resource.format(),
            resource_content_id,
            previous_content_id,
        ) {
            Ok(buffer) => Some(Box::new(TileRasterBuffer::FromBoxed(buffer, self.failure.clone()))),
            Err(error) => {
                self.failure.OnRasterFailure(error);
                None
            }
        }
    }
}

impl ExternalRasterBufferProvider {
    pub fn shared_images(&self) -> &RasterPoolImages {
        &self.images
    }
    // Source: cc/raster/zero_copy_raster_buffer_provider.cc:203-209.
    pub fn SetReadyToDrawCallback(
        &self,
        _resources: &[&InUsePoolResource],
        _callback: compositor_values::task_runner::OnceClosure,
        _previous: u64,
    ) -> u64 {
        0
    }
}
