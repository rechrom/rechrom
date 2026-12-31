#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! Blink platform/graphics/compositing and the paint raster invalidation of
//! the main half: PaintArtifactCompositor, PendingLayer, PropertyTreeManager,
//! PaintChunksToCcLayer, ContentLayerClientImpl, LayersAsJSON,
//! RasterInvalidator, DisplayItemRasterInvalidator and
//! RasterInvalidationTracking and canvas publication. It borrows the
//! main paint services of `layerize_paint`. Chromium runs them on the main thread from
//! LocalFrameView::PushPaintArtifactToCompositor (local_frame_view.cc:3348).
//!
//! Blink depends on cc, never the reverse: this crate names the cc main
//! layer tree (`layerize_layer_tree`) through the commit vocabulary
//! (`layerize_commit`), which re-exports it; nothing below it
//! names this crate. The `layerize` facade drives it through LayerizeEngine.

/// The cc commit vocabulary and main layer tree, under the module paths the
/// translated files name.
pub(crate) use layerize_commit as commit;
pub(crate) use layerize_commit::cc;

pub mod artifact;
pub mod third_party;
/// Paint-value bindings and the main paint services.
pub mod runtime;

/// Fixtures of the unit tests: hand-built Paint property nodes and a
/// PaintArtifact builder (Blink's paint_property_test_helpers.h and
/// test_paint_artifact.h). Also used by the facade's PaintArtifactCompositor
/// tests, so it is compiled outside `cfg(test)`.
#[doc(hidden)]
pub mod testing;
