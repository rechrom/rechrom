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
