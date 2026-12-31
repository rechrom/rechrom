//! Conversion of individual Blink properties into the main cc trees.
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc.
use super::*;
/// Counts for the current effect after its descendants have been visited.
/// A child surface contributes one layer regardless of its own layer count.
#[derive(Clone, Copy, Default)]
pub struct EffectContributions {
    pub layers: i32,
    pub has_text: bool,
    pub has_video: bool,
    pub has_child_surface: bool,
}

// Kept: blink::PropertyTreeManager::UpdateConditionalRenderSurfaceReasons, property_tree_manager.cc:1311-1365,1403-1471.
pub trait IRenderSurfaceReasonEngine {
    fn ForEffect(&self, effect: &EffectPaintPropertyNode) -> RenderSurfaceReason;
    fn IsConditional(&self, reason: RenderSurfaceReason) -> bool;
    fn Resolve(
        &self,
        node: &CcEffectNode,
        contributions: &EffectContributions,
    ) -> RenderSurfaceReason;
}

pub struct RenderSurfaceReasonEngine;
fn ConditionalRenderSurfaceReason(effect: &EffectPaintPropertyNode) -> RenderSurfaceReason {
    if effect.BlendMode() == BlendMode::kDstIn {
        return RenderSurfaceReason::kBlendModeDstIn;
    }
    if effect.Opacity() != 1.0 {
        return RenderSurfaceReason::kOpacity;
    }
    if effect.HasActiveOpacityAnimation() {
        return RenderSurfaceReason::kOpacityAnimation;
    }
    RenderSurfaceReason::kNone
}

impl IRenderSurfaceReasonEngine for RenderSurfaceReasonEngine {
    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1311-1324.
    fn IsConditional(&self, reason: RenderSurfaceReason) -> bool {
        matches!(
            reason,
            RenderSurfaceReason::kBlendModeDstIn
                | RenderSurfaceReason::kOpacity
                | RenderSurfaceReason::kOpacityAnimation
        )
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1326-1365.
    // Returns the first source-ordered reason that requires a render surface.
    fn ForEffect(&self, effect: &EffectPaintPropertyNode) -> RenderSurfaceReason {
        if effect.HasFilter() || effect.RequiresCompositingForWillChangeFilter() {
            return RenderSurfaceReason::kFilter;
        }
        if effect.HasActiveFilterAnimation() {
            return RenderSurfaceReason::kFilterAnimation;
        }
        if effect.HasBackdropFilter() || effect.RequiresCompositingForWillChangeBackdropFilter() {
            return RenderSurfaceReason::kBackdropFilter;
        }
        if effect.HasActiveBackdropFilterAnimation() {
            return RenderSurfaceReason::kBackdropFilterAnimation;
        }
        if !matches!(effect.BlendMode(), BlendMode::kSrcOver | BlendMode::kDstIn) {
            return RenderSurfaceReason::kBlendMode;
        }
        if effect.HasValidViewTransitionElementResourceId() {
            return RenderSurfaceReason::kViewTransitionParticipant;
        }
        if effect.RequiresCompositingForUnboundedElement() {
            return RenderSurfaceReason::kUnboundedElement;
        }
        if effect.FlattensAtLeafOf3DScene() {
            return RenderSurfaceReason::k3dTransformFlattening;
        }
        if effect.HasElementCaptureId() {
            return RenderSurfaceReason::kSubtreeIsBeingCaptured;
        }
        ConditionalRenderSurfaceReason(effect)
    }

    // Source: property_tree_manager.cc:1403-1471.
    fn Resolve(&self, node: &CcEffectNode, counts: &EffectContributions) -> RenderSurfaceReason {
        let reason = node.render_surface_reason;
        if reason == RenderSurfaceReason::kNone
            && node.needs_effect_for_2d_scale_transform
            && counts.layers >= 2
            && !counts.has_text
            && !counts.has_video
        {
            return RenderSurfaceReason::k2DScaleTransformWithCompositedDescendants;
        }
        if counts.layers < 2
            && self.IsConditional(reason)
            && (reason != RenderSurfaceReason::kBlendModeDstIn
                || !(counts.has_child_surface || node.is_fast_rounded_corner))
        {
            return RenderSurfaceReason::kNone;
        }
        reason
    }
}
