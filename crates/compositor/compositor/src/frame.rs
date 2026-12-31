//! The frame values of boundary 7 and of the frame door: the moved
//! `CompositorFrameSubmission` (components/viz/common CompositorFrame with
//! its LocalSurfaceId), the quad materials the embedding inspects, the
//! viz::BeginFrameArgs of `CompositorEngine::BeginFrame` and the cc time
//! values they carry.

/// Tile policy and borrowed operations. The host keeps the resident trees,
/// resource pool, task graph and worker callbacks.
pub use compositor_trees::cc::trees::layer_tree_host_impl::tile_engine::{
    EvictionTilePriorityQueue, ITileAssignmentEngine, ITileEngine, ITilePriorityEngine,
    ITileManager, TileEvent, TileEventResult, TileImages, TileManagerCommand, TileManagerContext,
    TileManagerId, TileManagerInit, TileResources, TileStore,
    RasterQueueType, RasterTilePriorityQueue, TileAssignmentConfig, TileAssignmentContext,
    TileAssignmentEngine, TileAssignmentOutcome, TileAssignmentQueue, TileDrawContext, TileEngine,
    TilePrepareContext, TilePriorityContext, TilePriorityEngine, TreePriority,
};
pub use compositor_tile::{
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
pub use compositor_trees::cc::trees::layer_tree_host_impl::{
    DrawContext, DrawEngine, FrameContext, FrameEngine, IDrawEngine, IFrameEngine,
    IRenderPassEngine, RenderPassContentResult, RenderPassContext, RenderPassEngine,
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
