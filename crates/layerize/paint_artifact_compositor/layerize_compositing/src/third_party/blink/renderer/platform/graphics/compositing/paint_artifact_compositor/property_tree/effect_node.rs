//! Conversion of individual Blink properties into the main cc trees.
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc.
use super::*;
// Kept: blink::PropertyTreeManager::PopulateCcEffectNode, property_tree_manager.cc:1367-1401.
pub trait IEffectNodeEngine {
    fn Populate(&self, source: &EffectPaintPropertyNode, target: &mut CcEffectNode);
    fn UpdateOpacity(&self, source: &EffectPaintPropertyNode, target: &mut CcEffectNode);
}

pub struct EffectNodeEngine;
impl IEffectNodeEngine for EffectNodeEngine {
    fn UpdateOpacity(&self, source: &EffectPaintPropertyNode, target: &mut CcEffectNode) {
        target.opacity = source.Opacity();
    }

    fn Populate(&self, effect: &EffectPaintPropertyNode, effect_node: &mut CcEffectNode) {
        let may_have_backdrop_effect = effect.MayHaveBackdropEffect();
        let filter = effect.FilterOperations();
        let backdrop_filter = effect.BackdropFilterOperations();
        if may_have_backdrop_effect {
            debug_assert!(filter.is_none());
        }
        effect_node.needs_effect_for_2d_scale_transform = effect.NeedsEffectFor2DScaleTransform();
        if may_have_backdrop_effect {
            effect_node.may_have_backdrop_effect = true;
            if let Some(backdrop_filter) = backdrop_filter {
                effect_node.backdrop_filters = backdrop_filter;
                effect_node.backdrop_filter_bounds = effect.PropertyTreeBackdropFilterBounds();
                effect_node.backdrop_mask_element_id = effect.BackdropMaskElementId();
            }
            effect_node.blend_mode = effect.BlendMode();
        } else if let Some(filter) = filter {
            effect_node.filters = filter;
        }
        effect_node.effect_changed = effect.NodeChanged() != PaintPropertyChange::Unchanged;
        effect_node.view_transition_element_resource_id = effect.ViewTransitionElementResourceId();
        effect_node.subtree_capture_id = effect.SubtreeCaptureId();
    }
}
