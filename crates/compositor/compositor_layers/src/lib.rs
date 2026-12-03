#![allow(
    non_snake_case,
    non_camel_case_types,
    non_upper_case_globals,
    dead_code,
    unused_assignments,
    unused_mut,
    unused_parens
)]

//! cc/layers: the impl-side LayerImpl classes (LayerImpl, PictureLayerImpl,
//! TileBasedLayerImpl, the scrollbar, solid-color and surface LayerImpls),
//! RenderSurfaceImpl, the `CompositorLayer` most-derived dispatch and the
//! boundary-6 push targets main layers push into, with the per-layer
//! draw_property_utils queries, ImageAnimationController and
//! AnimatedPaintWorkletTracker they call.
//!
//! A LayerImpl reaches its owning LayerTreeImpl (Chromium's
//! `LayerImpl::layer_tree_impl()`) only through the small facet traits in
//! `adapter::layer_tree_impl` marked `// Kept: LayerImpl::layer_tree_impl()
//! upward call`; compositor_trees implements them. Source translations live
//! under source-relative `cc/`; `adapter/` holds the per-class facets and
//! `runtime/` the concrete CPU/Skia owners. Trace categories stay
//! `compositor.<package>`.

pub mod adapter;
pub mod cc;
pub mod runtime;
pub mod traits;

/// The concrete CPU/Skia tile and layer family the not-yet-concrete tile
/// packages are implemented on.
pub type CompositorTypes = runtime::types::CpuCompositorTypes<runtime::skia::SkRegion>;
