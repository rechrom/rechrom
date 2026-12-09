#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

//! The drawing half of Blink's PaintChunksToCcLayer
//! (platform/graphics/compositing/paint_chunks_to_cc_layer.cc:41-1247) and
//! the paint property node reads it runs on.
//!
//! Chromium's PaintArtifact::GetPaintRecord (paint_artifact.cc) and
//! PaintChunksToCcLayer::ConvertInto both live in Blink platform and both
//! convert a PaintChunkSubset in its chunk property states into a target
//! PropertyTreeState through ConversionContext. This package holds that
//! conversion so Paint (document images, S7) and Layerize (its cc layers,
//! drag images) call one implementation, with Paint naming no Layerize
//! package:
//!
//! - [`paint_chunks_to_cc_layer`]: ConversionContext and its two results
//!   (cc::DisplayItemList, cc::PaintOpBuffer), `Convert`,
//!   `ConvertIntoDisplayItemList`, `ConvertIntoPaintOpBuffer`, the chunk and
//!   display-item accessors and [`paint_chunks_to_cc_layer::ConversionServices`];
//! - [`chunk_to_layer_mapper`]: ChunkToLayerMapper
//!   (chunk_to_layer_mapper.cc);
//! - [`property_nodes`]: the live `const XPaintPropertyNode*` handles,
//!   PropertyTreeState, PaintChunkSubset and the GeometryMapper context;
//! - [`artifact_record`]: PaintArtifact::GetPaintRecord's result, the same
//!   conversion written in the artifact's own op vocabulary (Paint's
//!   whole-artifact records for document images).
//!
//! Layerize keeps the cc-layer half: LayerPropertiesUpdater
//! (UpdateLayerProperties) and ConvertInto's raster under-invalidation check.
//! A value root: it names only paint_artifact, cc_paint and the cc / gfx
//! value roots.

pub mod artifact_record;
pub mod chunk_to_layer_mapper;
pub mod paint_chunks_to_cc_layer;
pub mod property_nodes;

pub use paint_chunks_to_cc_layer::PaintRecordForItem;
