//! Independent platform capabilities for the canonical resource-pool owner.
//! These interfaces neither own nor query Page/Host/Layer/Tile/ResourcePool.
//! Callback/task registration carries weak identity and payload only; the root
//! routes them to the current live canonical owner on its sequence.
use crate::{resource_pool::IResourcePool, resource_types::SharedImageFormat, ResourceId};
use scroll_animation::{TimeDelta, TimeTicks};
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
    lifetime: Weak<()>,
}
impl WeakResourcePoolId {
    pub fn new(id: ResourcePoolId, lifetime: &std::sync::Arc<()>) -> Self {
        Self { id, lifetime: std::sync::Arc::downgrade(lifetime) }
    }
    pub fn Matches(&self, lifetime: &std::sync::Arc<()>) -> bool {
        self.lifetime.ptr_eq(&std::sync::Arc::downgrade(lifetime))
    }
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
// base::trace_event::ProcessMemoryDump and gpu::TracingImportance, named by
// the shared-image values (viz_common::shared_image).
pub use viz_common::shared_image::{ResourcePoolMemoryDump, SharedImageTracingImportance};
// Source: gpu/command_buffer/client/shared_image_interface.h (the calls made by
// cc/resources/resource_pool.cc:64-109).
// The injected raster service allocates the images.
// Kept: embedder service gpu::SharedImageInterface, impl in compositor_trees
pub trait PoolSharedImageInterface: Send + Sync {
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
// viz::ClientResourceProvider is the concrete components/viz/client class
// LayerTreeHostImpl owns; its translation (runtime/client_resources.rs) lives
// in the facade, above this crate. Reported: the provider belongs in a crate
// below compositor_resource, after which ResourcePool names it directly.
// Kept: viz::ClientResourceProvider as ResourcePool calls it, impl in compositor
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
    fn RemoveImportedResource(&self, id: ResourceId, pool: &mut dyn IResourcePool);
    fn FlushPendingWork(&self);
}
// base::TickClock (base/time/tick_clock.h) and base::SequencedTaskRunner
// (base/task/sequenced_task_runner.h), the virtual clock and task runner
// ResourcePool is constructed with (cc/resources/resource_pool.h:234-246);
// the embedding supplies both.
// Kept: base::TickClock and base::SequencedTaskRunner virtuals, impl in compositor
pub trait ResourcePoolTiming {
    fn DefaultTickClock(&self) -> PoolClockId;
    fn NowTicks(&self, clock: PoolClockId) -> TimeTicks;
    /// Enqueue-only; execute canonical EvictExpiredResources on the live owner.
    fn PostDelayedEviction(&self, owner: WeakResourcePoolId, delay: TimeDelta);
}
#[derive(Clone, Copy)]
pub enum ResourcePoolTraceEvent {
    OnResourceReleased,
    NotifyOfViewportSizeChange { old_size: Size, new_size: Size },
    InvalidateResources,
}
// The TRACE_EVENTs opening ResourcePool::OnResourceReleased,
// NotifyOfViewportSizeChange and InvalidateResources
// (cc/resources/resource_pool.cc:445,507-508,521), as this package's
// browser_tracing spans.
pub fn TraceResourcePool(event: ResourcePoolTraceEvent) -> browser_tracing::Span {
    match event {
        ResourcePoolTraceEvent::OnResourceReleased => {
            browser_tracing::span("compositor.resource", "ResourcePool::OnResourceReleased")
        }
        ResourcePoolTraceEvent::NotifyOfViewportSizeChange { old_size, new_size } => {
            let mut span = browser_tracing::span(
                "compositor.resource",
                "ResourcePool::NotifyOfViewportSizeChange",
            );
            span.set("old_width", old_size.width() as f64);
            span.set("old_height", old_size.height() as f64);
            span.set("new_width", new_size.width() as f64);
            span.set("new_height", new_size.height() as f64);
            span
        }
        ResourcePoolTraceEvent::InvalidateResources => {
            browser_tracing::span("compositor.resource", "ResourcePool::InvalidateResources")
        }
    }
}
// base::trace_event::GetNextGlobalTraceId (base/trace_event/trace_id_helper.h),
// a process-wide counter.
pub fn GetNextGlobalTraceId() -> u64 {
    static NEXT_POOL_TRACE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_POOL_TRACE_ID
        .fetch_update(
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
            |id| id.checked_add(1),
        )
        .expect("native trace ID exhausted")
}
// The UMA histograms, MemoryDumpManager registration, TRACE_COUNTER sink and
// base::Feature values ResourcePool reads
// (cc/resources/resource_pool.cc:198,206-215,242,436-439,509).
// Kept: embedder diagnostics service of ResourcePool, impl in compositor
pub trait ResourcePoolDiagnostics {
    fn RegisterDumpProvider(&self, owner: WeakResourcePoolId, name: &str);
    fn UnregisterDumpProvider(&self, owner: ResourcePoolId);
    fn HistogramMemoryMediumMb(&self, name: &str, value: usize);
    fn HistogramCounts10000(&self, name: &str, value: usize);
    fn TraceCounter(&self, tracing_id: i32, name: &str, value: usize);
    fn ResourcePoolPreferExactSizeReuse(&self) -> bool;
    fn InvalidateResourcesOnSizeChange(&self) -> bool;
}
// Kept: the bundle of the three kept services above, one Arc on the pool.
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
