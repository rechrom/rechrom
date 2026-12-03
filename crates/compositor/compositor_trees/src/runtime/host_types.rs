//! Host values of the production CPU compositor and the resident TileManager
//! operations LayerTreeHostImpl calls (cc/trees/layer_tree_host_impl.cc
//! reaches `tile_manager_` directly; the image and checker trackers live with
//! the injected tile execution capabilities, borrowed for the call).
use crate::runtime::skia::SkRegion;
use super::{frame, frame_sink, metadata, types::CpuCompositorTypes};
use crate::cc::trees::layer_tree_host_impl::services::HostHitTestRegionList;
use crate::cc::trees::layer_tree_host_impl::services::HostImplContext;
use compositor_draw::unbounded::UnboundedTypes;
use crate::cc::trees::layer_tree_host_impl::LayerTreeHostImpl;


/// This source client's address is represented by a stable owner-scoped id.
/// It does not contain a callable Host/Page pointer and cannot own their state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnboundedClientIdentity(pub u64);
pub type CpuFrame = frame::CompositorFrame<
    metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>,
    frame::CompositorRenderPass<super::types::CpuFrameValues<SkRegion>>,
    super::resources::RasterTransferableResource,
>;
/// The host-side marker of the viz frame values: UnboundedFrameSinkHandler and
/// RenderFrameMetadata name these. The tile/layer family (`CompositorTypes`)
/// lives in compositor_layers.
pub struct CpuHostTypes;
// Kept: compositor_draw's UnboundedFrameSinkHandler (an impl package below
// this one) is generic over these values.
impl UnboundedTypes for CpuHostTypes {
    type LocalSurfaceId = super::types::LocalSurfaceId;
    type ClientIdentity = UnboundedClientIdentity;
    type Frame = CpuFrame;
    type FrameSink = frame_sink::FrameSink;
    type ReturnedResource = super::resources::RasterReturnedResource;
    type HitTestRegionList = HostHitTestRegionList;
    type BeginFrameSource = std::sync::Arc<dyn compositor_scheduler::scheduler_host::BeginFrameSource>;
    type RepeatingClosure = compositor_values::task_runner::RepeatingClosure;
    type FrameTimingDetails = metadata::FrameTimingDetails;
    type Transform = super::geometry::Transform<SkRegion>;
}

pub fn TracePrioritizedTile(
    tile: &crate::cc::tiles::prioritized_tile::PrioritizedTile,
    trees: [Option<&crate::cc::trees::layer_tree_impl::LayerTreeImpl>; 3],
    value: &mut super::host::TraceValue,
    trace: &dyn crate::cc::trees::layer_tree_host_impl::services::HostImplHServices,
) {
    crate::cc::trees::layer_tree_host_impl::TraceCpuPrioritizedTile(tile, trees, value, trace);
}

// Source: cc/trees/layer_tree_host_impl.cc:4115-4128 (CreateTileManager).
pub fn CreateResidentTileManager(
    execution: &mut super::tile_execution::TileExecution,
    owner: crate::cc::trees::layer_tree_impl::services::LayerTreeHostId,
    origin: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
    worker: std::sync::Arc<dyn compositor_values::task_runner::SequencedTaskRunner>,
    task_limit: usize,
    running_on_renderer: bool,
    settings: crate::cc::tiles::tile_manager_settings::TileManagerSettings,
) -> crate::cc::tiles::tile_manager::TileManager {
    execution.CreateManager(
        compositor_tile::tile_types::TileManagerId(owner.0),
        compositor_tile::tile_manager_services::TileManagerClientId(owner.0),
        origin,
        worker,
        task_limit,
        running_on_renderer,
        settings,
    )
}
pub fn DestroyResidentTileManager(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| manager.Destroy(runtime),
    );
}
pub fn QueueResidentImageDecode(
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    image: &layerize_commit::paint::DrawImage,
    callback: crate::cc::trees::layer_tree_host_impl::services::HostImageDecodeCallback,
    speculative: bool,
    context: &mut HostImplContext<'_>,
) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native image capabilities");
    let commands = execution.commands.clone();
    manager
        .decoded_image_tracker(&mut *execution)
        .QueueImageDecode(
            image,
            Box::new(move |succeeded| {
                commands.Push(super::execution::EngineTask::ImageDecoded {
                    callback,
                    succeeded,
                });
            }),
            speculative,
        );
}
pub fn DisallowResidentImageCheckering(
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    image: &super::paint::CpuPaintImage,
    context: &mut HostImplContext<'_>,
) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native image capabilities");
    manager
        .checker_image_tracker(&mut *execution)
        .DisallowCheckeringForImage(image);
}
pub fn ResidentTileDidActivate(manager: &mut crate::cc::tiles::tile_manager::TileManager, context: &mut HostImplContext<'_>) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native tile image capabilities");
    manager.DidActivateSyncTree(&mut *execution);
}
pub fn ClearResidentCheckerImages(
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    can_clear: bool,
    context: &mut HostImplContext<'_>,
) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native tile image capabilities");
    manager.ClearCheckerImageTracking(can_clear, &mut *execution);
}
pub fn SetResidentCheckerDisabled(
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    disabled: bool,
    context: &mut HostImplContext<'_>,
) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native tile image capabilities");
    manager.SetCheckerImagingForceDisabled(disabled, &mut *execution);
}
pub fn UnlockResidentTileImages(manager: &mut crate::cc::tiles::tile_manager::TileManager, context: &mut HostImplContext<'_>) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native tile image capabilities");
    manager
        .decoded_image_tracker(&mut *execution)
        .UnlockAllImages();
}
pub fn SetResidentTileSyncFrame(
    manager: &mut crate::cc::tiles::tile_manager::TileManager,
    frame: i32,
    context: &mut HostImplContext<'_>,
) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native tile image capabilities");
    manager
        .decoded_image_tracker(&mut *execution)
        .SetSyncTreeFrameNumber(frame);
}
pub fn FlushResidentTileImageTasks(manager: &mut crate::cc::tiles::tile_manager::TileManager, context: &mut HostImplContext<'_>) {
    let external = context.services.TileExecution();
    let mut execution = external
        .lock()
        .expect("independent native tile image capabilities");
    manager.FlushImageControllerTasksForTesting(&mut *execution);
}
pub fn ResidentTilePrioritiesModified(manager: &mut crate::cc::tiles::tile_manager::TileManager) {
    manager.DidModifyTilePriorities()
}
pub fn PrepareResidentTiles(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) -> bool {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| manager.PrepareTiles(runtime.global, runtime),
    )
}
pub fn PrepareResidentTilesToDraw(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) -> bool {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| manager.PrepareToDraw(runtime),
    )
}
pub fn FinishResidentTileTasks(host: &mut LayerTreeHostImpl, context: &mut HostImplContext<'_>) {
    crate::cc::trees::layer_tree_host_impl::WithCpuTileManagerContext(
        host,
        context,
        |manager, runtime| manager.FinishTasksAndCleanUp(runtime),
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
