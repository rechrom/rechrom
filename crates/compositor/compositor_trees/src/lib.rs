#![allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code,
    unused_assignments,
    unused_mut,
    unused_parens
)]

//! cc's impl-side trees: LayerTreeHostImpl, LayerTreeImpl, tree
//! synchronization and activation (`tree_sync`), the draw-property walk of
//! draw_property_utils, and for now the classes that still reach them
//! directly (TileManager, InputHandler and the cc::Scheduler client), with
//! the concrete owner glue they run on (`runtime`). The LayerImpl classes
//! live in compositor_layers below; this package implements the tree facets
//! they call and re-exports their modules at their source-relative paths.
//!
//! The `compositor` facade above owns CompositorEngine, ProxyImpl and the
//! engine/host lifecycle; nothing here names it. Source translations live
//! under source-relative `cc/` and `ui/`; `adapter/` holds the remaining
//! per-class facets. Trace categories stay `compositor.<package>`
//! (`performance`).

pub mod adapter;
pub mod cc;
pub mod performance;
pub mod runtime;
pub mod tree_sync;
pub mod ui;

/// The concrete CPU/Skia compositor family the not-yet-concrete tile and
/// host families are implemented on.
pub type CompositorTypes = runtime::types::CpuCompositorTypes<runtime::skia::SkRegion>;
/// The host-side marker of the viz frame values LayerTreeHostImpl submits
/// (UnboundedFrameSinkHandler, RenderFrameMetadata).
pub type CompositorHostTypes = runtime::host_types::CpuHostTypes;
/// components/viz/common CompositorFrame (`viz_common`).
pub type CompositorFrame = viz_common::CompositorFrame;
/// The value submitted through LayerTreeFrameSink: the CompositorFrame with
/// its LocalSurfaceId.
pub type CompositorFrameSubmission =
    compositor_draw::CompositorFrameSubmission<runtime::types::LocalSurfaceId, CompositorFrame>;

/// Independent sequenced execution capability (an embedder service; cc's
/// base::SequencedTaskRunner). The embedding may execute directly or enqueue
/// on its own thread; the compositor creates no OS thread. Tasks capture
/// independent work or typed completions, never a Host/Page.
pub trait CompositorExecutor: Send + Sync {
    fn Now(&self) -> adapter::time::TimeTicks;
    fn Execute(&self, task: Box<dyn FnOnce() + Send>);
    fn ExecuteAfter(&self, delay: adapter::time::TimeDelta, task: Box<dyn FnOnce() + Send>);
    fn RunsTasksInCurrentSequence(&self) -> bool;
}

/// Resource allocation and replay primitives, implemented by the raster
/// package (an embedder service).
pub use cc_raster::raster_buffer_provider::CompositorRasterProvider;
