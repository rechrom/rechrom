//! Conversion of individual Blink properties into the main cc trees.
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc.
use super::*;
/// A filter can be encountered before its effect has a cc ID. The manager
/// binds that ID after closing the effect stack.
pub struct ClipNodeData {
    pub clip: RectF,
    pub pixel_moving_filter: Option<EffectPaintPropertyNode>,
}

// Kept: blink::PropertyTreeManager::EnsureCompositorClipNode, property_tree_manager.cc:651-676.
pub trait IClipNodeEngine {
    fn Convert(&self, source: &ClipPaintPropertyNode) -> ClipNodeData;
}

pub struct ClipNodeEngine;
impl IClipNodeEngine for ClipNodeEngine {
    fn Convert(&self, source: &ClipPaintPropertyNode) -> ClipNodeData {
        ClipNodeData {
            clip: source.PaintClipRectRect(),
            pixel_moving_filter: source.PixelMovingFilter(),
        }
    }
}
