//! A frame sink offers its capabilities to the selected tile manager.
//! Only the default manager binds Chromium raster resources to the live host.
use super::super::{
    services::{HostImplFServices, HostImplImageDecodeCache, HostImplTaskRunnerProviderId},
    TaskRunnerForHost,
};
use super::Runtime;
use compositor_raster::task_graph_runner::TaskGraphRunner;
use compositor_tile::{
    tile_manager::{RasterCompletion, TileManager},
    tile_manager_services::{RasterBufferProviderId, RasterQueryQueueId},
};
use std::sync::Arc;

/// Describes the current frame sink. Passing it to a manager allocates no
/// task graph, raster buffer provider or query queue.
pub struct TileResources {
    pub(crate) use_gpu: bool,
    pub(crate) task_runner_provider: HostImplTaskRunnerProviderId,
}

impl TileResources {
    pub fn use_gpu_rasterization(&self) -> bool {
        self.use_gpu
    }

    // Source: cc/trees/layer_tree_host_impl.cc:4351-4382. These slots belong
    // to the sink and remain valid until FinishTasksAndCleanUp returns.
    pub(super) fn Bind(self, manager: &mut TileManager, runtime: &mut Runtime<'_>) {
        debug_assert!(runtime.raster_provider.is_none());
        debug_assert!(runtime.raster_queries.is_none());
        if self.use_gpu {
            let worker = runtime
                .services
                .FrameSinkWorkerContextProvider(runtime.sink.unwrap())
                .unwrap();
            *runtime.raster_queries = Some(runtime.services.CreateRasterQueryQueue(worker));
        }
        let provider = self.CreateRasterBufferProvider(runtime);
        let provider_id = RasterBufferProviderId(&*provider as *const _ as usize as u64);
        *runtime.raster_provider = Some(provider);
        let queries = runtime
            .raster_queries
            .as_deref()
            .map(|queue| RasterQueryQueueId(queue as *const _ as usize as u64));
        let cache = runtime
            .image_cache
            .as_ref()
            .map(|holder| holder.image_decode_cache().ImageDecodeCacheIdentity());
        let runner: Arc<dyn TaskGraphRunner<RasterCompletion>> =
            if let Some(slot) = runtime.synchronous_runner.as_deref_mut() {
                debug_assert!(slot.is_none());
                slot.insert(runtime.services.CreateSynchronousTaskGraphRunner())
                    .as_ref()
                    .clone()
            } else {
                runtime.execution.TaskGraph()
            };
        manager.SetResources(
            cache,
            runner,
            Some(provider_id),
            self.use_gpu,
            queries,
            runtime,
        );
    }

    // Source: cc/trees/layer_tree_host_impl.cc:4384-4430.
    fn CreateRasterBufferProvider(
        &self,
        runtime: &mut Runtime<'_>,
    ) -> Box<crate::runtime::host_owners::RasterBufferProvider> {
        debug_assert!(!runtime.settings.trees_in_viz_in_viz_process);
        #[cfg(debug_assertions)]
        debug_assert_ne!(
            TaskRunnerForHost(self.task_runner_provider, runtime.services).0,
            0
        );
        let sink = runtime.sink.unwrap();
        let compositor = runtime.services.FrameSinkContextProvider(sink);
        let Some(compositor) = compositor else {
            let interface = runtime.services.FrameSinkSharedImageInterface(sink);
            return runtime.services.CreateZeroCopyRasterBufferProvider(
                interface,
                true,
                runtime.execution.SharedImages(),
            );
        };
        let worker = runtime.services.FrameSinkWorkerContextProvider(sink);
        if self.use_gpu {
            debug_assert!(worker.is_some());
            let worker = worker.unwrap();
            let interface = runtime.services.ContextProviderSharedImageInterface(worker);
            return runtime.services.CreateGpuRasterBufferProvider(
                interface,
                compositor,
                worker,
                runtime.caps.tile_overlay_candidate,
                runtime.settings.max_gpu_raster_tile_size,
                runtime.raster_queries.as_deref(),
            );
        }
        let mut use_zero_copy = runtime.settings.use_zero_copy;
        if !use_zero_copy && worker.is_none() {
            runtime.services.MissingWorkerContextForcingZeroCopy();
            use_zero_copy = true;
        }
        if use_zero_copy {
            let interface = runtime
                .services
                .ContextProviderSharedImageInterface(compositor);
            return runtime.services.CreateZeroCopyRasterBufferProvider(
                interface,
                false,
                runtime.execution.SharedImages(),
            );
        }
        let worker = worker.unwrap();
        let interface = runtime.services.ContextProviderSharedImageInterface(worker);
        let task_runner = TaskRunnerForHost(self.task_runner_provider, runtime.services);
        runtime.services.CreateOneCopyRasterBufferProvider(
            interface,
            task_runner,
            compositor,
            worker,
            runtime.settings.use_partial_raster,
            runtime.settings.max_staging_buffer_usage_in_bytes,
            runtime.caps.tile_overlay_candidate,
        )
    }
}
