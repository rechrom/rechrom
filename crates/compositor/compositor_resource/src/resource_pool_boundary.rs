//! Independent platform capabilities for the canonical resource-pool owner.
//! These interfaces neither own nor query Page/Host/Layer/Tile/ResourcePool.
//! Callback/task registration carries weak identity and payload only; the root
//! routes them to the current live canonical owner on its sequence.
use crate::{resource_pool::ResourcePool, resource_types::SharedImageFormat, ResourceId};
use compositor_scheduler::{TimeDelta, TimeTicks};
use compositor_tree::geometry::Size;
use compositor_values::color_space::RasterColorSpace;
use std::sync::Weak;
use viz_common::returned_resource::RasterSyncToken;
use viz_common::shared_image::{RasterBufferUsage, RasterSharedImage};
use viz_common::transferable_resource::{RasterResourceSource, RasterTransferableResource};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourcePoolId(pub u64);
#[derive(Clone)]
pub struct WeakResourcePoolId {
    pub id: ResourcePoolId,
    pub(crate) lifetime: Weak<()>,
}
impl WeakResourcePoolId {
    pub fn IsValid(&self) -> bool {
        self.lifetime.strong_count() != 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolClockId(pub u64);
#[derive(Clone)]
pub struct ResourcePoolReleaseCallback {
    pub owner: WeakResourcePoolId,
    pub unique_id: usize,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
// Native value vocabulary: gpu/command_buffer/common/shared_image_usage.h:19-72.
pub struct SharedImageUsageSet(pub u32);
impl SharedImageUsageSet {
    pub const DISPLAY_READ: Self = Self(1 << 2);
    pub const RASTER_WRITE: Self = Self(1 << 18);
    pub const SCANOUT: Self = Self(1 << 4);
    pub const CPU_WRITE_ONLY: Self = Self(1 << 11);
}
impl std::ops::BitOr for SharedImageUsageSet {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}
impl std::ops::BitOrAssign for SharedImageUsageSet {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}
pub struct SharedImageDescriptor<'a, C> {
    pub format: &'a SharedImageFormat,
    pub size: &'a Size,
    pub color_space: &'a C,
    pub usage: SharedImageUsageSet,
    pub debug_label: &'a str,
}
#[derive(Clone, Copy)]
pub enum TestSurfaceOrigin {
    TopLeft,
}
#[derive(Clone, Copy)]
pub enum TestAlphaType {
    Opaque,
}
pub struct SharedImageTestDescriptor<'a, C> {
    pub format: &'a SharedImageFormat,
    pub size: &'a Size,
    pub color_space: &'a C,
    pub surface_origin: TestSurfaceOrigin,
    pub alpha_type: TestAlphaType,
    pub usage: SharedImageUsageSet,
}
// The client-resource lifecycle (client_resource_lifecycle.rs) is still generic
// over the imported record the facade's ClientResourceProvider owns.
// C2: moves with ClientResourceProvider (runtime/client_resources.rs).
pub trait ResourceSyncToken: Clone + Default + Send + Sync {
    fn HasData(&self) -> bool;
}
// base::trace_event::ProcessMemoryDump and gpu::TracingImportance, named by
// the shared-image values (viz_common::shared_image).
pub use viz_common::shared_image::{ResourcePoolMemoryDump, SharedImageTracingImportance};
// Source: gpu/command_buffer/client/shared_image_interface.h (the calls made by
// cc/resources/resource_pool.cc:64-109).
// Kept: embedder service (gpu::SharedImageInterface; the injected raster
// service allocates the images).
pub trait PoolSharedImageInterface {
    fn CreateSharedImage(
        &self,
        descriptor: SharedImageDescriptor<'_, RasterColorSpace>,
        buffer_usage: Option<RasterBufferUsage>,
    ) -> Option<RasterSharedImage>;
    fn CreateSharedImageForSoftwareCompositor(
        &self,
        descriptor: SharedImageDescriptor<'_, RasterColorSpace>,
    ) -> Option<RasterSharedImage>;
    fn CreateSharedImageForTesting(
        &self,
        descriptor: SharedImageTestDescriptor<'_, RasterColorSpace>,
        texture_target: u32,
    ) -> Option<RasterSharedImage>;
}
// Source: components/viz/client/client_resource_provider.h (ImportResource,
// RemoveImportedResource) as called by cc/resources/resource_pool.cc:477-503.
// C2: moves with ResourcePool's services (the only impl is the facade's
// RasterPoolServices over the facade ClientResourceProvider).
pub trait ResourcePoolPlatform {
    fn MakeTransferableResource(
        &self,
        image: RasterSharedImage,
        source: RasterResourceSource,
        sync_token: RasterSyncToken,
    ) -> RasterTransferableResource;
    fn ImportResource(
        &self,
        resource: RasterTransferableResource,
        callback: ResourcePoolReleaseCallback,
    ) -> ResourceId;
    /// May synchronously run the release callback on `pool` (the source's
    /// weak-bound ResourcePool::OnResourceReleased); must not retain it.
    fn RemoveImportedResource(&self, id: ResourceId, pool: &mut ResourcePool);
    fn FlushPendingWork(&self);
}
// C2: moves with ResourcePool's services (base::TickClock and the injected
// SequencedTaskRunner).
pub trait ResourcePoolTiming {
    fn DefaultTickClock(&self) -> PoolClockId;
    fn NowTicks(&self, clock: PoolClockId) -> TimeTicks;
    /// Enqueue-only; execute canonical EvictExpiredResources on the live owner.
    fn PostDelayedEviction(&self, owner: WeakResourcePoolId, delay: TimeDelta);
}
// C2: the trace guards move with RasterPoolServices (their only impls).
pub trait PoolTraceScope {}
pub trait PoolTracingTrack {}
#[derive(Clone, Copy)]
pub enum ResourcePoolTraceEvent {
    OnResourceReleased,
    NotifyOfViewportSizeChange { old_size: Size, new_size: Size },
    InvalidateResources,
}
// C2: moves with ResourcePool's services (tracing, dump registration,
// histograms and feature queries the embedding injects).
pub trait ResourcePoolDiagnostics {
    fn GetNextGlobalTraceId(&self) -> u64;
    fn RegisterTracingTrack(
        &self,
        name: &str,
        tracing_id: i32,
        disable_sibling_merge: bool,
    ) -> Box<dyn PoolTracingTrack>;
    fn RegisterDumpProvider(&self, owner: WeakResourcePoolId, name: &str);
    fn UnregisterDumpProvider(&self, owner: ResourcePoolId);
    fn HistogramMemoryMediumMb(&self, name: &str, value: usize);
    fn HistogramCounts10000(&self, name: &str, value: usize);
    fn TraceCounter(&self, tracing_id: i32, name: &str, value: usize);
    fn Trace(&self, event: ResourcePoolTraceEvent) -> Box<dyn PoolTraceScope + '_>;
    fn ResourcePoolPreferExactSizeReuse(&self) -> bool;
    fn InvalidateResourcesOnSizeChange(&self) -> bool;
}
pub trait ResourcePoolServices:
    ResourcePoolPlatform + ResourcePoolTiming + ResourcePoolDiagnostics
{
}
impl<T: ResourcePoolPlatform + ResourcePoolTiming + ResourcePoolDiagnostics> ResourcePoolServices
    for T
{
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MemoryDumpLevelOfDetail {
    Background,
    Detailed,
}
