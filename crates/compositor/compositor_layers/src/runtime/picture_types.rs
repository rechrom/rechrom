//! Exact native Paint/Picture/Tile owners for the production CPU family.
//! This file contains no service owner.
//! The main-half traits (PAC, PaintChunksToCcLayer, PendingLayer, the main
//! layers) are blanket impls over LayerizeFamily in layerize
//! (runtime/main_family.rs).
use crate::runtime::skia::SkRegion;
use super::types::CpuCompositorTypes;
use layerize_commit::paint;
use compositor_animation::paint_worklet::PaintWorkletTypes;
impl PaintWorkletTypes for CpuCompositorTypes<SkRegion> {
    type PropertyKey = paint::WorkletPropertyKey;
    type PropertyValue = paint::WorkletPropertyValue;
    type Input = paint::CpuWorkletInput;
    type PaintImageId = crate::cc::trees::image_animation_controller::image_animation::PaintImageId;
}
