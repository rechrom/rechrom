#![allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code,
    unused_assignments,
    unused_mut,
    unused_parens
)]

//! Source-aligned Chromium impl-compositor core.
//!
//! The Page-facing facade of cc's impl side. Outside code names only the
//! `CompositorEngine` doors and their construction values (this root) and
//! the topics `mutation`, `input`, `output`, `frame` and `resources`:
//!
//! - `new` / `Shutdown`: ProxyImpl construction and destruction.
//! - `RunMainThreadTask(MainToImplTask)`: the ProxyMain -> ProxyImpl tasks
//!   (boundary 6).
//! - `BeginFrame(BeginFrameArgs)`: the frame door.
//! - `Apply(CompositorMutation)`: every other outside input (impl input,
//!   frame ack, presentation feedback, returned resources, redraw).
//! - `Poll()`: one owner turn of the work cc posted to its task runner.
//!
//! Source translations live under source-relative `cc/`, `third_party/`,
//! and `ui/` and contain no window, graphics-context, platform-surface,
//! OS-thread, or presentation implementation; they stay crate-private.

// The cc classes live in `compositor_trees`; the facade runs them under the
// same module paths.
pub(crate) use compositor_trees::{adapter, cc};
// Package attribution of compositor performance traces.
pub use compositor_trees::performance;
pub(crate) mod runtime;

pub mod frame;
pub mod input;
pub mod mutation;
pub mod output;
pub mod resources;

/// The default software compositor family used by the Page assembly. These
/// aliases expose only the immutable native frame/resource output; translated
/// layer, tiling, scheduler and host owners remain private to CompositorEngine.
pub type CompositorTypes = compositor_trees::CompositorTypes;
/// The host-side marker of the viz frame values (UnboundedFrameSinkHandler,
/// RenderFrameMetadata).
pub type CompositorHostTypes = compositor_trees::CompositorHostTypes;
/// The frame values are components/viz/common (`viz_common`); the family's
/// passes and metadata are exactly viz_common's software frame instance.
pub type CompositorFrame = viz_common::CompositorFrame;
pub type CompositorRenderPass = viz_common::CompositorRenderPass;
pub type CompositorFrameMetadata = viz_common::CompositorFrameMetadata;
pub type TransferableResource = viz_common::TransferableResource;
pub type RasterResourceLease = dyn runtime::raster_execution::RasterResourceLease;
/// The value submitted through LayerTreeFrameSink. Chromium carries the
/// LocalSurfaceId beside each CompositorFrame; keeping that pair intact lets
/// Viz reject an older resize generation instead of guessing from dimensions.
pub type CompositorFrameSubmission =
    compositor_trees::CompositorFrameSubmission;

pub(crate) mod engine;
/// The engine and its construction values; the Proxy task values of
/// boundary 6 (`layerize::commit::proxy`) under the impl side's names.
pub use engine::{
    BeginMainFrameState, CompositorConfig, CompositorEngine, CompositorExecutor,
    CompositorRasterProvider, CompositorServices, CompositorViewportState, ImplToMainTask,
    MainToImplTask, ProxyImplInit,
};
