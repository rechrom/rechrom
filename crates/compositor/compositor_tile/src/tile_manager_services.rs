//! The services TileManager is constructed with and calls (cc/tiles/
//! tile_manager.h: TileManagerClient, ImageController, CheckerImageTracker,
//! DecodedImageTracker, RasterBufferProvider, RasterBuffer, ImageProvider).
//! These interfaces implement no tile policy, scheduling, partitioning or
//! accounting. Owner references are lent per call; independent
//! executor/diagnostic services may be shared, but never retain
//! Page/Host/TileManager/Layer state.
use crate::{
    picture_layer_tiling_types::TilingRasterSource,
    tile_manager_completion::RasterCompletion,
    tile_priority::{PriorityBin, TileResolution},
    tile_types::{SkRegion, TileTraceId},
    WhichTree,
};
use compositor_raster::tile_task::TileTaskRef;
use compositor_resource::resource_pool::InUsePoolResource;
use compositor_tree::geometry::Rect;
use compositor_values::{color4f::Color4f, color_space::RasterColorSpace};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::Hash,
};

macro_rules! identity {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name(pub u64);
    )+};
}
identity!(
    ImageControllerId,
    DecodedImageTrackerId,
    CheckerImageTrackerId,
    RasterBufferProviderId,
    RasterQueryQueueId,
    TileManagerClientId,
    ImageDecodeCacheId
);

// Kept: facet of the cc/paint value (cc::PaintImage) TileManager reads; the
// value lives in cc_paint, so its one impl lives below with the trait.
pub trait TileManagerPaintImage: Clone {
    type Id: Clone + Eq + Ord + Hash;
    fn stable_id(&self) -> Self::Id;
    fn ShouldAnimate(&self) -> bool;
    fn IsLazyGenerated(&self) -> bool;
    fn IsComplete(&self) -> bool;
    fn IsMultipart(&self) -> bool;
    type WorkletInput: ?Sized;
    fn IsPaintWorklet(&self) -> bool;
    fn GetPaintWorkletInput(&self) -> &Self::WorkletInput;
}
// Kept: facet of the cc/paint value (cc::TargetColorParams); one impl below.
pub trait TileManagerTargetColorParams<C> {
    fn color_space(&self) -> &C;
    fn GetHdrHeadroom(&self) -> f32;
}
// Kept: facet of the cc/paint value (cc::DrawImage); one impl below.
pub trait TileManagerDrawImage: Clone {
    fn paint_image(&self) -> &crate::tile_types::PaintImage;
    // Exact source DrawImage constructor; no partition/decode decision.
    fn WithRasterParameters(
        &self,
        contents_scale: f32,
        frame_index: usize,
        target: &crate::tile_types::TargetColorParams,
    ) -> Self;
    fn EstimatedDecodedBytes(&self) -> usize;
}
// Kept: facet of the cc/raster value (cc::RasterSource); one impl below.
pub trait TileManagerRasterSource: TilingRasterSource {
    type DisplayItemList: ?Sized;
    fn content_color_usage(&self) -> crate::tile_types::ContentColorUsage;
    fn GetDisplayItemList(&self) -> &Self::DisplayItemList;
    fn PerformSolidColorAnalysis(&self, rect: &Rect, color: &mut Color4f, max_ops: i32) -> bool;
    type DebugName<'a>: std::ops::Deref<Target = str>
    where
        Self: 'a;
    fn debug_name(&self) -> Self::DebugName<'_>;
}
// Value vocabulary of the external image-checkering API, not its policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeType {
    kRaster,
    kPreDecode,
}
pub struct DecodeQueueItem<P> {
    pub image: P,
    pub decode_type: DecodeType,
}
pub type ImageDecodeQueue = Vec<DecodeQueueItem<crate::tile_types::PaintImage>>;
pub type AnimatedImageFrameIndexMap =
    BTreeMap<crate::tile_types::PaintImageId, usize>;
#[derive(Clone, Copy)]
pub struct ImageTracingInfo {
    pub prepare_tiles_id: u64,
    pub priority_bin: PriorityBin,
}

// Kept: embedder service (CompositorServices): cc::ImageController.
/// External image decode/cache lifetime service. All task ordering and queue
/// selection is performed by TileManager before these calls.
pub trait ImageController {
    fn SetImageDecodeCache(&mut self, cache: Option<ImageDecodeCacheId>);
    fn ExternalDependencyCompletedForTask(&mut self, dependent: TileTaskRef<RasterCompletion>);
    fn SetPredecodeImages(
        &mut self,
        images: &[crate::tile_types::DrawImage],
        tracing: ImageTracingInfo,
    ) -> Vec<TileTaskRef<RasterCompletion>>;
    fn ReduceMemoryUsage(&mut self);
    fn ConvertImagesToTasks(
        &mut self,
        images: &mut Vec<crate::tile_types::DrawImage>,
        tasks: &mut Vec<TileTaskRef<RasterCompletion>>,
        has_at_raster_images: &mut bool,
        tracing: ImageTracingInfo,
    );
    fn UnrefImages(&mut self, images: &[crate::tile_types::DrawImage]);
    fn FlushDecodeTasksForTesting(&mut self);
    fn cache(&self) -> Option<ImageDecodeCacheId>;
    fn RecordCacheStats(&self);
}
// Kept: embedder service (CompositorServices): cc::DecodedImageTracker.
pub trait DecodedImageTracker {
    fn QueueImageDecode(
        &mut self,
        image: &crate::tile_types::DrawImage,
        callback: Box<dyn FnOnce(bool) + Send>,
        speculative: bool,
    );
    fn UnlockAllImages(&mut self);
    fn SetSyncTreeFrameNumber(&mut self, frame: i32);
    fn OnImagesUsedInDraw(&mut self, images: &[crate::tile_types::DrawImage]);
}
// Kept: embedder service (CompositorServices): cc::CheckerImageTracker.
pub trait CheckerImageTracker {
    fn ClearTracker(&mut self, can_clear_decode_policy_tracking: bool);
    fn SetNoDecodesAllowed(&mut self);
    fn ShouldCheckerImage(&mut self, image: &crate::tile_types::DrawImage, tree: WhichTree) -> bool;
    fn ScheduleImageDecodeQueue(&mut self, queue: ImageDecodeQueue);
    fn SetMaxDecodePriorityAllowed(&mut self, decode_type: DecodeType);
    fn TakeImagesToInvalidateOnSyncTree(&mut self) -> &BTreeSet<crate::tile_types::PaintImageId>;
    fn DidActivateSyncTree(&mut self);
    fn DisallowCheckeringForImage(&mut self, image: &crate::tile_types::PaintImage);
    fn set_force_disabled(&mut self, force_disable: bool);
}

use crate::{
    eviction_tile_priority_queue::EvictionTilePriorityQueue,
    raster_tile_priority_queue::{RasterQueueContext, RasterTilePriorityQueue, Type},
    tile::Tile,
    tile_manager::TileManagerCommand,
    tile_types::{TileId, TileManagerId, TileTraceContext},
    TreePriority,
};
use compositor_resource::{
    resource_pool::ResourcePool,
    resource_pool_boundary::{PoolClockId, ResourcePoolId},
};
use compositor_values::task_runner::{OnceClosure, RepeatingClosure, SequencedTaskRunner};
use scroll_animation::{TimeDelta, TimeTicks};
use std::sync::{Arc, Weak};

// Kept: embedder service (CompositorServices). The raster worker's trace
// scopes and origin-sequence checks (cc/tiles/tile_manager.cc:140-180: the
// RasterTaskImpl TRACE_EVENTs and DCHECK(origin_thread_checker_)). Bound once
// at construction, as TileManager receives its origin task runner and client
// (cc/tiles/tile_manager.h:150-155, TileManager::TileManager), and shared by
// every raster task it creates.
pub trait TileRasterDiagnostics:
    compositor_raster::completion_task::RasterWorkerTaskDiagnostics
    + compositor_raster::raster_task::TraceTaskIdProvider
    + Send
    + Sync
{
    fn CalledOnOriginThread(&self) -> bool;
    fn TraceRasterWorker(&self, source_prepare_tiles_id: u64) -> Box<dyn TileManagerTraceScope>;
    fn ScopedRasterTask(
        &self,
        tile: TileTraceId,
        resolution: TileResolution,
        source_frame_number: i32,
        layer_id: i32,
    ) -> Box<dyn TileManagerTraceScope>;
}

pub trait TileManagerTraceScope {}
/// Source image classes remain external image services. Construction preserves
/// source order and arguments, and binds only a command/effect endpoint named
/// by manager identity; the service cannot dereference/call a compositor owner.
/// Only capabilities actually called by cc/tiles/tile_manager.cc:368-413.
/// Construction has no resident-tree access. Runtime mutation/query methods
/// remain on TileManagerRuntime and are never fabricated to satisfy a ctor.
// Kept: TileManagerClient (cc/tiles/tile_manager_client.h) and the image
// service factories TileManager::TileManager creates (cc/tiles/tile_manager.cc:368-413).
pub trait TileManagerInitialization {
    fn CreateImageController(
        &mut self,
        origin: Arc<dyn SequencedTaskRunner>,
        worker: Arc<dyn SequencedTaskRunner>,
        owner: TileManagerId,
    ) -> ImageControllerId;
    fn CreateDecodedImageTracker(
        &mut self,
        controller: ImageControllerId,
        origin: Arc<dyn SequencedTaskRunner>,
    ) -> DecodedImageTrackerId;
    fn CreateCheckerImageTracker(
        &mut self,
        controller: ImageControllerId,
        owner: TileManagerId,
        enable_checker_imaging: bool,
        min_image_bytes_to_checker: usize,
    ) -> CheckerImageTrackerId;
    fn HasCurrentDefaultTaskRunner(&self) -> bool;
    fn RegisterDumpProvider(&mut self, owner: TileManagerId, name: &str);
    fn RepeatingCommand(
        &self,
        owner: TileManagerId,
        lifetime: Weak<()>,
        command: TileManagerCommand,
    ) -> RepeatingClosure;
}

/// Only the native image owners used by the manager's image-only source
/// accessors. Construction/activation/cache clearing need no tree/pool facade.
// Kept: embedder service (CompositorServices): the image owners TileManager holds.
pub trait TileManagerImages {
    fn ImageController(&mut self, id: ImageControllerId) -> &mut dyn ImageController;
    fn DecodedImageTracker(&mut self, id: DecodedImageTrackerId)
        -> &mut dyn DecodedImageTracker;
    fn CheckerImageTracker(&mut self, id: CheckerImageTrackerId)
        -> &mut dyn CheckerImageTracker;
}

// Kept: TileManagerClient (cc/tiles/tile_manager_client.h): the LTHI callbacks
// and the raster/resource services TileManager calls, lent per call.
pub trait TileManagerRuntime:
    TileManagerInitialization + TileManagerImages + RasterQueueContext + TileTraceContext
{
    fn UnregisterDumpProvider(&mut self, owner: TileManagerId);
    fn OnceCommand(
        &self,
        owner: TileManagerId,
        lifetime: Weak<()>,
        command: TileManagerCommand,
    ) -> OnceClosure;
    fn CheckRasterFinishedQueries(&mut self, id: RasterQueryQueueId) -> bool;
    fn IsResourceReadyToDrawForTile(
        &mut self,
        provider: RasterBufferProviderId,
        tile: TileId,
    ) -> bool;
    // Borrow-only mapping of the source's vector<const InUsePoolResource*>:
    // every identity resolves the current resident tile lease and the actual
    // raster provider receives those references synchronously. No lease or
    // backing is cloned and no readiness/priority algorithm is implemented.
    fn SetReadyToDrawCallbackForTiles(
        &mut self,
        provider: RasterBufferProviderId,
        resources: &[TileId],
        callback: OnceClosure,
        previous_callback_id: u64,
    ) -> u64;
    fn TaskManagerServices(&self) -> Arc<dyn compositor_raster::raster_task::TileTaskManagerServices>;
    fn DestroyCheckerImageTracker(&mut self, id: CheckerImageTrackerId);
    fn DestroyDecodedImageTracker(&mut self, id: DecodedImageTrackerId);
    fn DestroyImageController(&mut self, id: ImageControllerId);
    // These two builders only split the currently resident owner fields and
    // forward the exact native query. They run the supplied canonical body
    // exactly once and never retain a borrow or implement iteration/policy.
    fn ImagePartitionParts(
        &mut self,
        source_tiling: crate::tile_types::PictureLayerTilingId,
        tile: TileId,
        enclosing_rect: Rect,
        client: TileManagerClientId,
        checker: CheckerImageTrackerId,
    ) -> ImagePartitionParts<'_>;
    fn WithTilesWithResourceIterator<R>(
        &mut self,
        client: TileManagerClientId,
        pool: ResourcePoolId,
        body: impl for<'s> FnOnce(ResourceIterationParts<'s>) -> R,
    ) -> R;
    fn GetTargetColorParams(
        &self,
        client: TileManagerClientId,
        usage: crate::tile_types::ContentColorUsage,
    ) -> crate::tile_types::TargetColorParams;
    fn GetTileFormat(
        &self,
        client: TileManagerClientId,
    ) -> compositor_resource::resource_types::SharedImageFormat;
    fn GraphTrace(&self) -> &dyn crate::tile_manager::TileManagerGraphTrace;
    fn ShouldRecordSubsampledMetric(&self, sampling_rate: f32) -> bool;
    fn TraceBeginDefault(&self, event: &'static str);
    fn TraceEndWithState(&self, state: impl FnOnce() -> compositor_tree::property_types::TracedValueJSON);
    fn LogError(&self, message: &'static str);
    fn HistogramBoolean(&self, name: &'static str, value: bool);
    fn HistogramMemoryMB(&self, name: &'static str, value: i64);
    fn TraceBeginOnTrack(&self, event: &'static str, track: TileManagerTraceTrack);
    fn TraceEndOnTrack(&self, track: TileManagerTraceTrack);
    fn TraceInstantOnTrack(
        &self,
        event: &'static str,
        track: TileManagerTraceTrack,
        state: impl FnOnce() -> Option<compositor_tree::property_types::TracedValueJSON>,
    );
    fn TestSharedImageInterface(&self) -> &dyn compositor_resource::resource_pool_boundary::PoolSharedImageInterface;
    fn TraceScopeWithArgs(
        &self,
        event: &'static str,
        arguments: impl FnOnce() -> Vec<TileManagerTraceArgument>,
    ) -> Box<dyn TileManagerTraceScope>;
    fn AllTilesDoneCommand(
        &self,
        owner: TileManagerId,
        lifetime: Weak<()>,
        start_time: TimeTicks,
    ) -> Box<dyn FnOnce(bool) + Send>;
    fn RasterQueryCapability(
        &self,
        id: RasterQueryQueueId,
    ) -> Arc<dyn crate::tile_manager::TileManagerRasterQueryQueue>;
    fn RasterFlushCapability(
        &self,
        id: RasterBufferProviderId,
    ) -> Arc<dyn crate::tile_manager::TileManagerRasterFlush>;
    fn FeatureEnabled(&self, feature: TileManagerFeature) -> bool;
    fn ReclaimDelayInSeconds(&self) -> i64;
    fn Now(&self) -> TimeTicks;
    fn NowWithClock(&self, clock: PoolClockId) -> TimeTicks;
    fn RasterBufferProvider(
        &mut self,
        id: RasterBufferProviderId,
    ) -> &mut dyn RasterBufferProvider;
    /// Borrow-only split of the independent provider and its actual resident
    /// pool. Source acquisition may install a backing on the supplied lease;
    /// the pool receives its original OnBackingAllocated notification.
    fn AcquireRasterBufferForResource(
        &mut self,
        provider: RasterBufferProviderId,
        pool: ResourcePoolId,
        resource: &InUsePoolResource,
        resource_content_id: u64,
        previous_content_id: u64,
    ) -> Option<crate::tile_types::RasterBuffer>;

    fn TileRasterSourceAndPool(
        &mut self,
        tile: TileId,
        source_tiling: crate::tile_types::PictureLayerTilingId,
        pool: ResourcePoolId,
    ) -> (&Tile, &crate::tile_types::RasterSource, &mut ResourcePool);
    fn GetMSAASampleCountForRaster(
        &self,
        client: TileManagerClientId,
        display_list: &<crate::tile_types::RasterSource as TileManagerRasterSource>::DisplayItemList,
    ) -> i32;
    fn CreatePlaybackImageProvider(
        &mut self,
        cache: Option<ImageDecodeCacheId>,
        target: &crate::tile_types::TargetColorParams,
        settings: PlaybackImageProviderSettings,
    ) -> crate::tile_types::PlaybackImageProvider;
    fn CreatePaintWorkletImageProvider(
        &mut self,
        records: crate::tile_types::PaintWorkletRecordMap,
    ) -> crate::tile_types::PaintWorkletImageProvider;
    fn TileAndPool(
        &mut self,
        tile: TileId,
        pool: ResourcePoolId,
    ) -> (&mut Tile, &mut ResourcePool);
    // Source client methods are forwarded synchronously. ById variants only
    // resolve a current resident pointer, retaining source call/read ordering.
    fn NotifyTileStateChanged(
        &mut self,
        client: TileManagerClientId,
        tile: &Tile,
        update_damage: bool,
        set_needs_redraw: bool,
    );
    fn NotifyTileStateChangedById(
        &mut self,
        client: TileManagerClientId,
        tile: TileId,
        update_damage: bool,
        set_needs_redraw: bool,
    );
    fn NotifyReadyToActivate(&mut self, client: TileManagerClientId);
    fn NotifyReadyToDraw(&mut self, client: TileManagerClientId);
    fn NotifyAllTileTasksCompleted(&mut self, client: TileManagerClientId);
    fn HasPendingTree(&mut self, client: TileManagerClientId) -> bool;
    fn SetNeedsRedraw(
        &mut self,
        client: TileManagerClientId,
        animation_only: bool,
        skip_if_inside_draw: bool,
    );
    fn SetIsLikelyToRequireADraw(&mut self, client: TileManagerClientId, value: bool);
    fn RequestImplSideInvalidationForCheckerImagedTiles(&mut self, client: TileManagerClientId);
    fn ResourcePool(&self, id: ResourcePoolId) -> &ResourcePool;
    fn ResourcePoolMutable(&mut self, id: ResourcePoolId) -> &mut ResourcePool;
    fn TileByIdMutable(&mut self, id: TileId) -> &mut Tile;
    // Exact canonical client calls, forwarded synchronously by the live owner.
    fn BuildRasterQueue(
        &mut self,
        client: TileManagerClientId,
        tree_priority: TreePriority,
        kind: Type,
    ) -> Box<dyn RasterTilePriorityQueue>;
    fn BuildEvictionQueue(
        &mut self,
        client: TileManagerClientId,
    ) -> Box<EvictionTilePriorityQueue>;
    fn TraceScope(&self, event: &'static str) -> Box<dyn TileManagerTraceScope>;
    fn TraceInstant(
        &self,
        event: &'static str,
        state: impl FnOnce() -> Option<compositor_tree::property_types::TracedValueJSON>,
    );
    fn HistogramDuration(
        &self,
        name: &'static str,
        value: TimeDelta,
        min: TimeDelta,
        max: TimeDelta,
        buckets: usize,
    );
}

// Raster execution/resource status only: compositor performs all decisions
// around these primitives, including required flags and signal accounting.
// Kept: embedder service (CompositorServices): cc::RasterBufferProvider.
pub trait RasterBufferProvider {
    fn Shutdown(&mut self);
    fn NotifyWorkSubmitted(&mut self);
    fn IsResourceReadyToDraw(&self, resource: &InUsePoolResource) -> bool;
    fn CanPartialRasterIntoProvidedResource(&self) -> bool;
    fn AcquireBufferForRaster(
        &mut self,
        resource: &InUsePoolResource,
        pool: &mut ResourcePool,
        resource_content_id: u64,
        previous_content_id: u64,
    ) -> Option<crate::tile_types::RasterBuffer>;
}

#[derive(Clone, Copy)]
pub enum TileManagerFeature {
    ReclaimPrepaintTilesWhenIdle,
    ReclaimOldPrepaintTiles,
    TileOOMFreezeMitigation,
}

pub trait TileManagerImageFrameClient {
    fn GetFrameIndexForImage(&self, image: &crate::tile_types::PaintImage, tree: WhichTree) -> usize;
}
pub struct ImagePartitionParts<'a> {
    pub tile: &'a Tile,
    pub tile_tiling: &'a crate::picture_layer_tiling::PictureLayerTilingState,
    pub images: Vec<&'a crate::tile_types::DrawImage>,
    pub client: &'a dyn TileManagerImageFrameClient,
    pub checker: &'a mut dyn CheckerImageTracker,
}
/// A synchronous traversal of actual resident tiles. The leaf and its tiling
/// state are disjoint borrows; no cursor or owner state is copied or retained.
pub trait ResourceTileTraversal {
    fn ForEachResourceTile(
        &mut self,
        callback: &mut dyn FnMut(
            &mut Tile,
            &crate::picture_layer_tiling::PictureLayerTilingState,
        ) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()>;
}
pub trait TileStateNotification {
    fn NotifyTileStateChanged(
        &mut self,
        tile: &Tile,
        update_damage: bool,
        set_needs_redraw: bool,
    );
}
/// One source tile, its live occlusion result, and the call-scoped owner
/// continuation travel together. A separate client reference would alias the
/// Picture/Set already lent to the traversal; no owner is recovered by id.
pub trait ResourceTileReleaseTraversal {
    fn ForEachResourceTile(
        &mut self,
        callback: &mut dyn FnMut(
            &mut Tile,
            bool,
            &mut dyn TileStateNotification,
        ) -> std::ops::ControlFlow<()>,
    ) -> std::ops::ControlFlow<()>;
}
pub struct ResourceIterationParts<'a> {
    pub traversal: Box<dyn ResourceTileReleaseTraversal + 'a>,
    pub pool: &'a mut ResourcePool,
}

// Kept: cc::ImageProvider, a virtual interface (the playback provider and
// TileManager's DispatchingImageProvider implement it).
pub trait RasterImageProvider {
    fn GetRasterContent(&mut self, image: &crate::tile_types::DrawImage) -> crate::tile_types::ScopedRasterResult;
}
pub trait WorkletImageProvider {
    fn GetPaintRecordResult(
        &mut self,
        input: &<crate::tile_types::PaintImage as TileManagerPaintImage>::WorkletInput,
    ) -> crate::tile_types::ScopedRasterResult;
}
#[derive(Clone, Copy, Default)]
pub struct RasterPlaybackSettings {
    pub use_lcd_text: bool,
    pub msaa_sample_count: i32,
    pub visible: bool,
    pub hdr_headroom: f32,
}
pub struct RasterPlaybackSettingsView<'a> {
    pub values: &'a RasterPlaybackSettings,
    pub image_provider: &'a mut dyn RasterImageProvider,
    pub raster_inducing_scroll_offsets: &'a crate::prioritized_tile_types::ScrollOffsetMap,
}
pub struct RasterPlaybackRequest<'a> {
    pub source: &'a crate::tile_types::RasterSource,
    pub content_rect: &'a Rect,
    pub invalid_content_rect: &'a Rect,
    pub new_content_id: u64,
    pub raster_transform: &'a crate::tile_types::RasterTransform,
    pub settings: RasterPlaybackSettingsView<'a>,
    pub url: &'a str,
}
// Kept: embedder service (CompositorServices): cc::RasterBuffer.
pub trait TileManagerRasterBuffer: Send {
    fn SupportsBackgroundThreadPriority(&self) -> bool;
    fn Playback(&mut self, request: RasterPlaybackRequest<'_>);
}
pub struct PlaybackImageProviderSettings {
    pub images_to_skip: BTreeSet<crate::tile_types::PaintImageId>,
    pub image_to_current_frame_index: Arc<AnimatedImageFrameIndexMap>,
    pub use_gpu_raster_mode: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct TileManagerTraceTrack {
    pub name: &'static str,
    pub owner: TileManagerId,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MemoryDumpLevel {
    Background,
    Light,
    Detailed,
}
pub trait TileManagerMemoryDump<N> {
    fn CreateAllocatorDump(&mut self, path: &str) -> N;
    fn AddString(&mut self, node: &N, name: &str, units: &str, value: &str);
    fn AddScalar(&mut self, node: &N, name: &str, units: &str, value: u64);
}

// Native TRACE_EVENT evaluates its data only when the category is enabled.
// Every lazy trace factory above must invoke its FnOnce at most once, only for
// an enabled category, synchronously within the current call. It cannot retain
// closures or owner borrows; trace-disabled paths create no trace dictionaries.
pub enum TileManagerTraceArgument {
    Unsigned(&'static str, u64),
    String(&'static str, &'static str),
}

/// Source TileManager::Release only needs these resident/resource callbacks.
/// This call-scoped subset deliberately does not require a raster-queue context
/// or retain any host, tree, tile or pool owner.
// Kept: TileManagerClient (cc/tiles/tile_manager_client.h): the subset
// TileManager::Release calls.
pub trait TileReleaseRuntime: TileTraceContext {
    fn ResourcePoolMutable(&mut self, id: ResourcePoolId) -> &mut ResourcePool;
    fn NotifyTileStateChanged(
        &mut self,
        client: TileManagerClientId,
        tile: &Tile,
        update_damage: bool,
        set_needs_redraw: bool,
    );
}

// --- The facet impls of the cc/paint and cc/raster values (moved from
// compositor_trees runtime/paint with the traits). -------------------------
use cc_paint::{CpuImageProvider as _, CpuPaintImageValue as _, CpuWorkletImageProvider as _};

impl TileManagerPaintImage for cc_paint::CpuPaintImage {
    type Id = crate::tile_types::PaintImageId;
    type WorkletInput = cc_paint::CpuWorkletInput;
    fn stable_id(&self) -> Self::Id {
        self.0.stable_id()
    }
    fn ShouldAnimate(&self) -> bool {
        self.0.ShouldAnimate()
    }
    fn IsLazyGenerated(&self) -> bool {
        self.0.IsLazyGenerated()
    }
    fn IsComplete(&self) -> bool {
        self.0.IsComplete()
    }
    fn IsMultipart(&self) -> bool {
        self.0.IsMultipart()
    }
    fn IsPaintWorklet(&self) -> bool {
        self.0.WorkletInput().is_some()
    }
    fn GetPaintWorkletInput(&self) -> &Self::WorkletInput {
        self.0
            .WorkletInput()
            .expect("source DCHECK(IsPaintWorklet())")
    }
}
impl TileManagerTargetColorParams<RasterColorSpace> for cc_paint::TargetColorParams {
    fn color_space(&self) -> &RasterColorSpace {
        &self.color_space
    }
    fn GetHdrHeadroom(&self) -> f32 {
        Self::GetHdrHeadroom(self)
    }
}
impl TileManagerDrawImage for cc_paint::CpuDrawImage {
    fn paint_image(&self) -> &cc_paint::CpuPaintImage {
        &self.image
    }
    // Source: cc/tiles/checker_image_tracker.cc:80-92. Overflow vetoes
    // checkering as the largest possible decode; negative dimensions cannot
    // convert to size_t and take the same checked-numeric failure branch.
    fn EstimatedDecodedBytes(&self) -> usize {
        usize::try_from(self.source_rect.width)
            .ok()
            .and_then(|w| {
                usize::try_from(self.source_rect.height)
                    .ok()
                    .and_then(|h| 4usize.checked_mul(w)?.checked_mul(h))
            })
            .unwrap_or(usize::MAX)
    }
    fn WithRasterParameters(
        &self,
        scale: f32,
        frame_index: usize,
        target: &cc_paint::TargetColorParams,
    ) -> Self {
        // Source: cc/paint/draw_image.cc:74-87. The external image owner has
        // already decomposed its original matrix; this constructor scales that value.
        let mut target = self.LimitTargetDynamicRange(target.clone());
        // Source: cc/paint/draw_image.cc:105-113.
        if self.image.0.GetReinterpretAsSRGB() {
            target.color_space = Default::default();
        }
        Self {
            image: self.image.clone(),
            source_rect: self.source_rect,
            filter_quality: self.filter_quality,
            use_dark_mode: self.use_dark_mode,
            dynamic_range_limit: self.dynamic_range_limit,
            scale: compositor_tree::geometry::Vector2dF::new(
                self.scale.x() * scale,
                self.scale.y() * scale,
            ),
            matrix_is_decomposable: self.matrix_is_decomposable,
            frame_index,
            target: Some(target),
        }
    }
}
impl TileManagerRasterSource for crate::tile_types::RasterSource {
    type DisplayItemList = crate::tile_types::DisplayItemList;
    type DebugName<'a>
        = cc_raster::raster_source::RasterDebugName<'a>
    where
        Self: 'a;
    fn debug_name(&self) -> Self::DebugName<'_> {
        self.DebugName()
    }
    fn content_color_usage(&self) -> crate::tile_types::ContentColorUsage {
        self.display_list
            .as_ref()
            .expect("source CHECK(display_list_)")
            .content_color_usage()
    }
    fn GetDisplayItemList(&self) -> &Self::DisplayItemList {
        self.display_list
            .as_deref()
            .expect("source CHECK(display_list_)")
    }
    // Source: cc/raster/raster_source.cc:137-145.
    fn PerformSolidColorAnalysis(&self, rect: &Rect, color: &mut Color4f, max_ops: i32) -> bool {
        let mut rect = *rect;
        rect.Intersect(Rect::new(0, 0, self.size.width(), self.size.height()));
        rect = compositor_tree::geometry::ScaleToRoundedRect(rect, self.recording_scale_factor);
        self.display_list
            .as_ref()
            .expect("source CHECK(display_list_)")
            .GetColorIfSolidInRect(rect, color, max_ops)
    }
}
impl RasterImageProvider for cc_paint::CpuPlaybackImageProvider<SkRegion> {
    fn GetRasterContent(
        &mut self,
        image: &cc_paint::CpuDrawImage,
    ) -> cc_paint::CpuScopedRasterResult<SkRegion> {
        self.0.GetRasterContent(image)
    }
}
impl WorkletImageProvider for cc_paint::CpuWorkletProvider<SkRegion> {
    fn GetPaintRecordResult(
        &mut self,
        input: &cc_paint::CpuWorkletInput,
    ) -> cc_paint::CpuScopedRasterResult<SkRegion> {
        self.0.GetPaintRecordResult(input)
    }
}
