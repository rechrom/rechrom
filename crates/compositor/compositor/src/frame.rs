//! The frame values of boundary 7 and of the frame door: the moved
//! `CompositorFrameSubmission` (components/viz/common CompositorFrame with
//! its LocalSurfaceId), the quad materials the embedding inspects, the
//! viz::BeginFrameArgs of `CompositorEngine::BeginFrame` and the cc time
//! values they carry.

pub mod assembly;

/// One cache per image-capable frame sink. Raster workers hold independent
/// references to the same cache until their playback tasks finish.
pub mod image_decode {
    pub use cc_raster::raster_buffer_provider::IImageScaler;
    pub use compositor_resource::resource_types::SharedImageFormat;
    pub use layerize_commit::geometry::{Size, SizeF, Vector2dF};
    pub use crate::cc::raster::tile_task::TileTaskRef;
    pub use crate::cc::trees::raster_capabilities::RasterCapabilities;
    pub use crate::runtime::paint::{
        CpuDecodedImageLease, CpuDrawImage, CpuFilterQuality, CpuPaintRecord, CpuPaintValueServices,
        CpuScopedRasterResult, EngineRasterFailure,
    };
    pub use compositor_tile::{
        image_decode_cache::{IImageDecodeCache, ImageDecodeCache, ImageDecodeResult, ImageTaskResult},
        tile_manager_completion::RasterCompletion,
        tile_manager_services::ImageTracingInfo,
    };
    use std::sync::Arc;

    pub struct ImageDecodeCacheInit<'a> {
        pub caps: &'a RasterCapabilities,
        pub scaler: Arc<dyn IImageScaler>,
        pub budget_bytes: usize,
        pub discardable_memory: Option<discardable_memory::DiscardableMemoryAllocator>,
        pub failure: EngineRasterFailure,
        pub values: Arc<dyn CpuPaintValueServices>,
    }

    // Kept: cc::LayerTreeHostImpl::ImageDecodeCacheHolder (cc/trees/layer_tree_host_impl.cc:426-470).
    pub trait IImageDecodeCacheEngine {
        fn CreateCache(&self, init: ImageDecodeCacheInit<'_>) -> ImageDecodeCache;
    }
}
pub use crate::runtime::software_image_decode_cache::ImageDecodeCacheEngine;
pub use image_decode::{IImageDecodeCache, IImageDecodeCacheEngine, ImageDecodeCacheInit};

/// Manager-scoped controllers and trackers share a request endpoint.
pub mod image_tracking {
    pub use super::image_decode::{
        ImageDecodeCache, ImageDecodeResult, ImageTracingInfo, RasterCompletion, TileTaskRef,
    };
    pub use compositor_tile::{
        tile_manager::{
            CheckerImageClient, ICheckerImageTrackerEngine, IDecodedImageTrackerEngine,
            IImageControllerEngine, IImageDecodeRequests, ImageControllerInit, ImageTracking,
        },
        tile_manager_services::{
            CheckerImageTracker as ICheckerImageTracker, DecodeQueueItem, DecodeType,
            DecodedImageTracker as IDecodedImageTracker, ImageController as IImageController,
            ImageDecodeQueue,
        },
        tile_types::{DrawImage, PaintImage, PaintImageId, TileManagerId},
        WhichTree,
    };
    pub use compositor_trees::runtime::images::{
        CheckerImageTrackerEngine, DecodedImageTrackerEngine, ImageControllerEngine,
    };
    pub use compositor_values::{color_space::HostImageDecodingMode, task_runner::SequencedTaskRunner};
}
pub use image_tracking::{
    CheckerImageTrackerEngine, DecodedImageTrackerEngine, ICheckerImageTrackerEngine,
    IDecodedImageTrackerEngine, IImageControllerEngine, ImageControllerEngine, ImageControllerInit,
    ImageTracking,
};

/// The frame sink owns the pool. Only move-only leases leave the pool
/// for raster and export. Returns carry the original weak identity.
pub mod resource_pool {
    pub use compositor_resource::{
        resource_pool::{
            Backing, IResourcePool, IResourcePoolEngine, InUsePoolResource, PoolResource,
            ResourcePool, ResourcePoolEngine, ResourcePoolInit,
        },
        resource_pool_boundary::{
            ResourcePoolId, ResourcePoolReleaseCallback, ResourcePoolServices, WeakResourcePoolId,
        },
        resource_types::SharedImageFormat,
        ResourceId,
    };
    pub use compositor_tree::geometry::{Rect, Size};
    pub use compositor_values::color_space::RasterColorSpace;
    pub use viz_common::{
        returned_resource::RasterSyncToken, transferable_resource::RasterResourceSource,
    };
}
pub use resource_pool::{IResourcePool, IResourcePoolEngine, ResourcePoolEngine, ResourcePoolInit};

/// Tile backing allocation is shared across sinks. Each binding owns its
/// buffer provider until the manager drains all raster tasks.
pub mod raster_buffer {
    pub use super::resource_pool::{
        IResourcePool, InUsePoolResource, RasterColorSpace, ResourceId, SharedImageFormat, Size,
    };
    pub use raster_contracts::IRasterEngine;
    pub use compositor_resource::resource_pool_boundary::{
        PoolSharedImageInterface as ISharedImageInterface, SharedImageDescriptor,
        SharedImageTestDescriptor, SharedImageUsageSet,
    };
    pub use compositor_tile::{
        tile_manager::{TileManagerRasterFlush as IRasterCommandFlush, TileManagerRasterQueryQueue},
        tile_manager_services::{
            RasterBufferProvider as IRasterBufferProvider, RasterPlaybackRequest,
            TileManagerRasterBuffer as IRasterBuffer,
        },
        tile_types::RasterBuffer,
    };
    pub use compositor_trees::{
        cc::trees::layer_tree_host_impl::services::{
            HostImplContextProviderId, HostImplTaskRunnerId, HostSharedImageInterfaceId,
        },
        runtime::{
            paint::TileRasterBuffer,
            raster_resources::{
                EngineRasterFailure, IRasterBufferProviderEngine, ISharedImageEngine,
                RasterBufferMode, RasterBufferProviderEngine, RasterBufferProviderInit,
                SharedImageEngine, SharedImageInit, TileRasterContext,
            },
        },
    };
    pub use compositor_values::task_runner::OnceClosure;
    pub use viz_common::shared_image::{RasterBufferUsage, RasterSharedImage};
}
pub use raster_buffer::{
    IRasterBufferProvider, IRasterBufferProviderEngine, ISharedImageEngine, ISharedImageInterface,
    RasterBufferProviderEngine, RasterBufferProviderInit, SharedImageEngine, SharedImageInit, TileRasterContext,
};

/// Picture tiling on the impl sequence. The set retains history while each
/// resolution reads the same frame geometry and keeps its own live tiles.
pub mod tiling {
    pub use compositor_layers::cc::layers::{
        picture_layer_impl::{
            raster_scale::{
                IRasterScaleEngine, RasterScaleContext, RasterScaleEngine, RasterScaleSelection,
                RasterScales,
            },
            PictureLayerEngines,
        },
        tile_size_calculator::{ITileSizeEngine, TileSizeEngine, TileSizeParams},
    };
    pub use layerize_commit::geometry::{Size, Vector2dF};
    pub use compositor_tile::{
        picture_layer_tiling::{PictureLayerTiling, PictureLayerTilingState, PriorityRectType},
        picture_layer_tiling_set::PictureLayerTilingSet,
        picture_layer_tiling_types::PictureLayerTilingClientId,
        occlusion::Occlusion,
        tile::CreateInfo as TileCreateInfo,
        tile_priority::{PriorityBin, TilePriority, TileResolution},
        tile_index::TileIndex,
        tile_types::{PictureLayerTilingId, RasterSource, RasterTransform},
        tiling_engine::{
            FrameVisibleRect, IPictureLayerTilingEngine, IPictureLayerTilingSetEngine,
            ITileInvalidationEngine, ITileReuseEngine, InvalidatedTiles, TileInvalidation,
            TileInvalidationEngine, TileReuseContext, TileReuseEngine, TilingPolicies,
            ITileOcclusionEngine, ITileRequirementEngine, TileActivationContext,
            TileOcclusionContext, TileOcclusionEngine, TileRequirementEngine, TileTwin,
            TileVisibility, ITilePredecodeEngine, ITileRankingEngine, TilePredecodeEngine,
            TileRankingContext, TileRankingEngine,
            ITilingPriorityGeometryEngine, PictureLayerTilingEngine, PictureLayerTilingInit,
            PictureLayerTilingSetEngine, PictureLayerTilingSetInit, TilingPriorityGeometryEngine,
            TilingPriorityInput, TilingPriorityRects,
        },
        PictureLayerTilingSetId, TileMemoryLimitPolicy, WhichTree,
    };
    pub use compositor_tree::{geometry::Rect, region::Region};
}
pub use tiling::{
    IPictureLayerTilingEngine, IPictureLayerTilingSetEngine, ITilingPriorityGeometryEngine,
    PictureLayerTilingEngine, PictureLayerTilingSetEngine, TilingPriorityGeometryEngine,
    IRasterScaleEngine, ITileSizeEngine, PictureLayerEngines, RasterScaleEngine, TileSizeEngine,
    ITileInvalidationEngine, ITileReuseEngine, TileInvalidationEngine, TileReuseEngine,
    ITileOcclusionEngine, ITileRequirementEngine, TileOcclusionEngine, TileRequirementEngine,
    ITilePredecodeEngine, ITileRankingEngine, TilePredecodeEngine, TileRankingEngine,
};

/// Tile policy and borrowed operations. The host keeps the resident trees,
/// resource pool, task graph and worker callbacks.
pub use compositor_trees::cc::trees::layer_tree_host_impl::tile_engine::{
    EvictionTilePriorityQueue, ITileAssignmentEngine, ITileEngine, ITilePriorityEngine,
    ITileManager, TileEvent, TileEventResult, TileImages, TileManagerCommand, TileManagerContext,
    TileManagerId, TileManagerInit, TileResources, ITileStore, ITileStoreEngine, ResidentTiles,
    TileStore, TileStoreEngine,
    RasterQueueType, RasterTilePriorityQueue, TileAssignmentConfig, TileAssignmentContext,
    TileAssignmentEngine, TileAssignmentOutcome, TileAssignmentQueue, TileDrawContext, TileEngine,
    TilePrepareContext, TilePriorityContext, TilePriorityEngine, TreePriority,
};
pub use compositor_tile::{
    tile::Id as TileKey,
    tile_index::TileIndex,
    tile_types::{PictureLayerTilingId, TileId},
    tile_manager_policy::{MemoryUsage as TileMemoryUsage, TileSchedulingStats, TileSchedulingStopReason},
    tile_priority::{PriorityBin, TilePriority, TileResolution},
    tile_task_engine::{
        ITileTaskEngine, ScheduledDecodeTasks, ScheduledRasterTasks, TileDecodeTasks,
        TileRasterTasks, TileTaskEngine, TileTaskMembership,
    },
    TileMemoryLimitPolicy,
};

/// The same viewport receives gesture, scrollbar and animation operations.
pub mod viewport {
    pub use super::TimeDelta;
    pub use compositor_input::{
        input_types::{ElementId, InputLayerId, InputScrollNodeId},
        scroll_snap_data::SnapPositionData,
        scroll_state::ScrollState,
        scrollbar::ScrollbarOrientation,
        viewport::{
            IViewportEngine, Viewport as ViewportEngine, ViewportContext, ViewportMetrics,
            ViewportRuntime, ViewportScrollNode, ViewportScrollResult,
        },
    };
    pub use compositor_tree::{input_geometry::{Point, PointF, Size, SizeF, Vector2dF}, LayerTreeId};
}
pub mod page_scale {
    pub use super::{TimeDelta, TimeTicks};
    pub use compositor_input::{
        page_scale_animation::{PageScaleRequest, PageScaleSample},
        page_scale_engine::{IPageScaleAnimationEngine, PageScaleAnimationEngine},
    };
    pub use compositor_tree::input_geometry::{PointF, SizeF};
}
pub use page_scale::{IPageScaleAnimationEngine, PageScaleAnimationEngine};
pub use viewport::{IViewportEngine, ViewportEngine};

/// Browser controls and overlay scrollbars have independent per-host lifetimes.
pub mod browser_controls {
    pub use super::{TimeDelta, TimeTicks};
    pub use compositor_input::{
        browser_controls::{BrowserControlsDiagnostic, BrowserControlsEnvironment,
            BrowserControlsFeature, BrowserControlsReadEnvironment},
        browser_controls_offset_manager::{BrowserControlsFrame, BrowserControlsInit,
            BrowserControlsOffsetManager as BrowserControlsEngine, IBrowserControlsEngine},
        browser_controls_offset_manager_client::{BrowserControlsOffsetManagerClient,
            BrowserControlsOffsetManagerQueries},
        browser_controls_params::BrowserControlsParams,
        browser_controls_state::BrowserControlsState,
        offset_tag::{BrowserControlsOffsetTagModifications, BrowserControlsOffsetTags, OffsetTag},
    };
    pub use compositor_tree::input_geometry::{PointF, Vector2dF};
}
pub mod scrollbar_animation {
    pub use super::{TimeDelta, TimeTicks};
    pub use compositor_input::{
        input_types::{ElementId, InputLayerId},
        scrollbar_animation::ScrollbarAnimationTask,
        scrollbar_animation_controller::{IScrollbarAnimationController, IScrollbarAnimationEngine,
            ScrollbarAnimationControllerClient, ScrollbarAnimationEngine, ScrollbarInit, ScrollbarStyle},
        scrollbar_controller_boundary::{ScrollbarInitializationClient, ScrollbarLayerAccess},
    };
    pub use compositor_tree::geometry::PointF;
}
pub use browser_controls::{BrowserControlsEngine, IBrowserControlsEngine};
pub use scrollbar_animation::{IScrollbarAnimationEngine, ScrollbarAnimationEngine};

/// cc::ImageAnimationController uses its own begin-frame and activation
/// callbacks, independently of property and scroll timelines.
pub mod image_animation {
    pub use super::{BeginFrameArgs, TimeDelta, TimeTicks};
    pub use compositor_input::input_types::ElementId;
    pub use compositor_layers::cc::trees::image_animation_controller::{
        image_animation::{
            AnimatedImageDriverMap, AnimatedImageDriverState, AnimatedImageFrameIndexMap,
            AnimatedImageMetadata, CompletionState, FrameMetadata,
            ImageAnimationClient, ImageAnimationControllerId, ImageAnimationTask,
            ImageAnimationTaskRunner, ImageAnimationTraceValue, PaintImageId, PaintImageIdFlatSet,
            WhichTree, kDefaultFrameIndex,
        },
        ConsistentFrameDuration, IImageAnimationEngine, IImageAnimationFrames,
        ImageAnimationController as ImageAnimationEngine, ImageAnimationInit,
    };
}
pub use image_animation::{IImageAnimationEngine, ImageAnimationEngine, ImageAnimationInit};

/// Types used when supplying a custom impl-side cc::MutatorHost.
pub mod animation {
    pub use compositor_values::layer_tree_mutator::LayerTreeMutator;
    pub use layerize_commit::{
        animation_host::{AnimationHostOwner, CompositorAnimationInit},
        geometry::{PointF, Vector2dF},
        input_types::ElementId,
        mutator_host::{
            AnimationCommit, AnimationMutationTarget, CompositorAnimationEngine, ElementListType,
            HostAnimationTickResult, ICompositorAnimationEngine, LayerTreeHostId, MutatorEvents,
            TrackedAnimationSequenceInfo,
        },
        target_property::Type as TargetProperty,
    };
    pub use super::{TimeDelta, TimeTicks};
}
pub use animation::{CompositorAnimationEngine, CompositorAnimationInit, ICompositorAnimationEngine};

pub use compositor_scheduler::{
    scheduler_engine::{ISchedulerEngine, SchedulerContext, SchedulerEngine},
    scheduler_state_machine::{Action as SchedulerAction, BeginImplFrameDeadlineMode, BeginImplFrameState},
};
pub use compositor_trees::tree_sync::{
    ActivationContext, CommitContext, ITreeSyncEngine, TreeSyncEngine,
};

/// Impl-side drawing components. The contexts lend only the current phase's
/// operations. The cc host, trees, scheduler and frame sink remain private.
pub use compositor_trees::cc::trees::draw_property_utils::engines as drawing;
pub use drawing::{
    DamageTrackingContext, DamageTrackingEngine, DrawPropertiesContext, DrawPropertiesEngine,
    IDamageTrackingEngine, IDrawPropertiesEngine, IOcclusionEngine, IRenderSurfaceEngine,
    InitialRenderSurfaces, OcclusionContext, OcclusionEngine, RenderSurfaceContext,
    RenderSurfaceEngine, TreeDrawEngines,
};
pub use compositor_trees::cc::trees::layer_tree_host_impl::passes;
pub use passes::{
    IQuadEngine, IRenderPassPruningEngine, ISurfacePassEngine, QuadContext, QuadEngine,
    RenderPassPruningContext, RenderPassPruningEngine, SurfacePassContext, SurfacePassEngine,
};
pub use compositor_trees::cc::trees::layer_tree_host_impl::{
    DrawContext, DrawEngine, FrameContext, FrameEngine, FrameSubmissionContext, IDrawEngine,
    IFrameEngine, IRenderPassEngine, RenderPassContentResult, RenderPassContext, RenderPassEngine,
    SubmitInfo,
};
pub use compositor_values::draw_result::DrawResult;
pub use compositor_trees::runtime::metadata::SelectionBound;
pub use compositor_values::layer_selection_bound::{Selection, SelectionBoundType};
pub use compositor_trees::cc::trees::render_frame_metadata::RenderFrameMetadata;

pub use crate::{
    CompositorFrame, CompositorFrameMetadata, CompositorFrameSubmission, CompositorRenderPass,
};
// components/viz/common/quads/draw_quad.h material.
pub use viz_common::draw_quad::QuadMaterial;
// components/viz/common/surfaces/local_surface_id.h.
pub use compositor_values::surface_id::LocalSurfaceId;
// gfx::Rect (damage and output rects).
pub use compositor_tree::geometry::Rect;
// components/viz/common/frame_sinks/begin_frame_args.h.
pub use compositor_values::begin_frame::{BeginFrameArgs, BeginFrameArgsType, BeginFrameId};
// base::TimeDelta / base::TimeTicks of the cc clock.
pub use compositor_scheduler::{TimeDelta, TimeTicks};
