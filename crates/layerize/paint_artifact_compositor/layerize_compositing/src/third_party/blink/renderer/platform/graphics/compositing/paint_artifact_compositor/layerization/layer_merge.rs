//! Merge one candidate and guest in the current paint walk.
use super::*;

/// The walk owns search order, overlap barriers and the removal of a merged
/// guest. A rejected merge must leave the candidate unchanged.
// Kept: blink::PendingLayer::Merge, pending_layer.cc:204-442.
pub trait ILayerMergeEngine {
    fn CanMergeWithDecompositedBlendMode(
        &self,
        candidate: &PendingLayer,
        guest: &PendingLayer,
        upcast_state: &PropertyTreeState,
        context: &LayerMergeContext<'_>,
    ) -> bool;

    fn Merge(
        &self,
        candidate: &mut PendingLayer,
        guest: &PendingLayer,
        context: &LayerMergeContext<'_>,
    ) -> MergeResult;
}

pub struct LayerMergeEngine;

impl ILayerMergeEngine for LayerMergeEngine {
    fn CanMergeWithDecompositedBlendMode(
        &self,
        candidate: &PendingLayer,
        guest: &PendingLayer,
        upcast_state: &PropertyTreeState,
        context: &LayerMergeContext<'_>,
    ) -> bool {
        candidate.CanMergeWithDecompositedBlendMode(
            guest,
            upcast_state,
            context.services.features.merge_fixed_layers,
            context.services.features.merge_sticky_layers,
            &mut |t| context.NeedsCompositedScrolling(t),
            context.services,
        )
    }

    fn Merge(
        &self,
        candidate: &mut PendingLayer,
        guest: &PendingLayer,
        context: &LayerMergeContext<'_>,
    ) -> MergeResult {
        candidate.Merge(
            guest,
            context.lcd_text_preference,
            context.device_pixel_ratio,
            &mut |t| context.NeedsCompositedScrolling(t),
            context.services,
        )
    }
}

pub struct LayerMergeContext<'a> {
    pub lcd_text_preference: LcdTextPreference,
    pub device_pixel_ratio: f32,
    pub services: &'a MainPaintServices,
    pub(super) scroll: CompositingScrollState<'a>,
}

impl LayerMergeContext<'_> {
    pub fn NeedsCompositedScrolling(&self, node: &TransformPaintPropertyNode) -> bool {
        self.scroll.NeedsCompositedScrolling(node)
    }
}
