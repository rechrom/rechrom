//! Exact native Paint/Picture/Tile owners for the production CPU family.
//! Registered jointly with owner_types; this file contains no service owner.
//! The main-half traits (PAC, PaintChunksToCcLayer, PendingLayer, the main
//! layers) are blanket impls over LayerizeFamily in layerize
//! (runtime/main_family.rs).
use crate::runtime::skia::SkRegion;
use super::types::CpuCompositorTypes;
use layerize_commit::paint;
use crate::adapter::{
    paint_worklet::PaintWorkletTypes,
};
impl PaintWorkletTypes for CpuCompositorTypes<SkRegion> {
    type PropertyKey = paint::WorkletPropertyKey;
    type PropertyValue = paint::WorkletPropertyValue;
    type Input = paint::CpuWorkletInput;
    type PaintImageId = crate::adapter::image_animation::PaintImageId;
}
