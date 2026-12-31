//! Host values of the production CPU compositor and the resident TileManager
//! operations LayerTreeHostImpl calls (cc/trees/layer_tree_host_impl.cc
//! reaches `tile_manager_` directly; the image and checker trackers live with
//! the injected tile execution capabilities, borrowed for the call).
use super::{frame, metadata};
use crate::cc::trees::layer_tree_host_impl::tile_engine::{
    TileDrawContext, TileImages, TileManagerContext, TilePrepareContext, TileStore,
};
use crate::cc::trees::layer_tree_host_impl::services::HostImplContext;
use crate::cc::trees::layer_tree_host_impl::LayerTreeHostImpl;


/// This source client's address is represented by a stable owner-scoped id.
/// It does not contain a callable Host/Page pointer and cannot own their state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnboundedClientIdentity(pub u64);
pub type CpuFrame = frame::CompositorFrame<
    metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
    frame::CompositorRenderPass<super::types::CpuFrameValues>,
    super::resources::RasterTransferableResource,
>;

pub fn TracePrioritizedTile(
    tile: &crate::cc::tiles::prioritized_tile::PrioritizedTile,
    trees: [Option<&crate::cc::trees::layer_tree_impl::LayerTreeImpl>; 3],
    value: &mut super::host::TraceValue,
    trace: &dyn crate::cc::trees::layer_tree_host_impl::services::HostImplHServices,
) {
    crate::cc::trees::layer_tree_host_impl::TraceCpuPrioritizedTile(tile, trees, value, trace);
}

pub fn DestroyResidentTileManager(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| {
            manager.Destroy(TileManagerContext(runtime));
            manager.store_mut().SetResourcePool(None);
        },
    );
}

fn LockTileExecution<'a>(
    context: &'a HostImplContext<'_>,
) -> std::sync::MutexGuard<'a, super::tile_execution::TileExecution> {
    context.services.tile_execution.lock().expect("independent native tile image capabilities")
}

pub fn QueueResidentImageDecode(
    request: Option<(&TileImages, layerize_commit::paint::DrawImage)>,
    callback: crate::cc::trees::layer_tree_host_impl::services::HostImageDecodeCallback,
    speculative: bool,
    context: &mut HostImplContext<'_>,
) {
    let mut execution = LockTileExecution(context);
    let commands = execution.commands.clone();
    let finish = move |succeeded| {
        commands.Push(super::execution::EngineTask::ImageDecoded { callback, succeeded });
    };
    let Some((images, image)) = request else {
        // Complete through the weak host route even when no decoder is installed.
        finish(false);
        return;
    };
    images.decoded_image_tracker(&mut *execution)
        .QueueImageDecode(&image, Box::new(finish), speculative);
    images.checker_image_tracker(&mut *execution)
        .DisallowCheckeringForImage(&image.image);
}

pub fn TakeResidentImagesToInvalidate(
    images: Option<&TileImages>,
    context: &mut HostImplContext<'_>,
) -> compositor_layers::cc::trees::image_animation_controller::image_animation::PaintImageIdFlatSet {
    let Some(images) = images else { return Default::default() };
    images.TakeImagesToInvalidateOnSyncTree(&mut *LockTileExecution(context))
        .iter()
        .copied()
        .collect()
}

pub fn ResidentTileDidActivate(images: Option<&TileImages>, context: &mut HostImplContext<'_>) {
    if let Some(images) = images {
        images.DidActivateSyncTree(&mut *LockTileExecution(context));
    }
}
pub fn ClearResidentCheckerImages(
    checker: Option<compositor_tile::tile_manager_services::CheckerImageTrackerId>,
    can_clear: bool,
    context: &mut HostImplContext<'_>,
) {
    if let Some(checker) = checker {
        TileImages::ClearCheckerImageTracking(checker, can_clear, &mut *LockTileExecution(context));
    }
}
pub fn SetResidentCheckerDisabled(
    images: Option<&TileImages>,
    disabled: bool,
    context: &mut HostImplContext<'_>,
) {
    if let Some(images) = images {
        images.SetCheckerImagingForceDisabled(disabled, &mut *LockTileExecution(context));
    }
}
pub fn UnlockResidentTileImages(images: Option<&TileImages>, context: &mut HostImplContext<'_>) {
    if let Some(images) = images {
        images.decoded_image_tracker(&mut *LockTileExecution(context)).UnlockAllImages();
    }
}
pub fn SetResidentTileSyncFrame(
    images: Option<&TileImages>,
    frame: i32,
    context: &mut HostImplContext<'_>,
) {
    if let Some(images) = images {
        images.decoded_image_tracker(&mut *LockTileExecution(context)).SetSyncTreeFrameNumber(frame);
    }
}
pub fn FlushResidentTileImageTasks(images: Option<&TileImages>, context: &mut HostImplContext<'_>) {
    if let Some(images) = images {
        images.FlushImageControllerTasksForTesting(&mut *LockTileExecution(context));
    }
}
pub fn ResidentTilePrioritiesModified(store: &mut TileStore) {
    store.DidModifyTilePriorities()
}
pub fn PrepareResidentTiles(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) -> bool {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| TilePrepareContext::Prepare(manager, runtime),
    )
}
pub fn PrepareResidentTilesToDraw(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) -> bool {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| TileDrawContext::Prepare(manager, runtime),
    )
}
pub fn FinishResidentTileTasks(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| {
            manager.FinishTasksAndCleanUp(TileManagerContext(runtime));
            manager.store_mut().SetResourcePool(None);
        },
    )
}

/// This is a real canonical constructor call, compiled for the same owners as
/// the output frame/input/layer owners; all external capabilities are injected.
pub fn CreateCpuHost(
    init: super::host_services::HostInit,
    services: &mut super::host_services::CpuHostServices,
) -> LayerTreeHostImpl {
    services.CreateHost(init)
}

/// Actual client-only owner factory for the default pending-tree pipeline.
pub fn CreateCpuClientHost(
    init: super::host_services::HostInit,
    services: &mut super::host_services::CpuHostServices,
) -> crate::cc::trees::client_layer_tree_host_impl::ClientLayerTreeHostImpl {
    services.CreateClientHost(init)
}
