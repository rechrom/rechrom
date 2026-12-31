//! Selection and emission of synthetic clips in Blink property tree conversion.
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:756-806,945-1213.
use super::*;
mod clip_mask;
pub use clip_mask::{ClipMaskEngine, IClipMaskEngine};

/// The manager walks the clip chain before it pushes any of these effects.
/// Axis alignment and a non-trivial mask can both be required.
pub enum SyntheticClip {
    AxisAlignment,
    AxisAlignmentWithMask,
    Mask(ClipMask),
}

impl SyntheticClip {
    /// The outermost synthetic effect can take over a backdrop filter. Its
    /// output must then be masked even for an axis-only rectangular clip.
    pub(super) fn Resolve(self, backdrop: bool) -> (CcEffectType, Option<ClipMask>) {
        let axis = CcEffectType::kSyntheticFor2dAxisAlignment;
        let masked = CcEffectType::kSyntheticForNonTrivialClip;
        match self {
            Self::AxisAlignment if !backdrop => (axis, None),
            Self::AxisAlignment | Self::AxisAlignmentWithMask => {
                (axis | masked, Some(ClipMask::Picture))
            }
            Self::Mask(mask) => (masked, Some(mask)),
        }
    }
}

pub enum ClipMask {
    Rounded(RRectF),
    Picture,
}

pub struct ClipSynthesisInput<'a> {
    pub clip: &'a ClipPaintPropertyNode,
    pub effect_transform: &'a TransformPaintPropertyNode,
    pub surface_misaligned: bool,
    pub uniform_corner_radii_only: bool,
}

/// The clip and transform are borrowed from the effect that is closing.
/// The client owns the persistent cache. The manager owns layer publication.
pub struct ClipMaskContext<'a, 'context, 'client> {
    pub clip: &'a ClipPaintPropertyNode,
    pub transform: &'a TransformPaintPropertyNode,
    pub isolation_id: i32,
    pub draws_content: bool,
    pub client: &'a mut PropertyTreeManagerClientFacade<'client>,
    pub host: MainLayerHostId,
    pub layer: &'a mut LayerContext<'context>,
}

pub struct ClipMaskLayer {
    pub layer: LayerRef,
    pub clip_id: i32,
    pub effect_id: i32,
    pub element_id: ElementId,
}

// Kept: blink::PropertyTreeManager::SynthesizeCcEffectsForClipsIfNeeded, property_tree_manager.cc:1038-1213.
pub trait IClipSynthesisEngine {
    fn Synthesize(&self, input: ClipSynthesisInput<'_>) -> Option<SyntheticClip>;
    fn EmitMask(&self, context: ClipMaskContext<'_, '_, '_>) -> Option<ClipMaskLayer>;
}

pub struct ClipSynthesisEngine {
    masks: Box<dyn IClipMaskEngine>,
}

impl Default for ClipSynthesisEngine {
    fn default() -> Self {
        Self::new(Box::new(ClipMaskEngine))
    }
}

impl ClipSynthesisEngine {
    pub fn new(masks: Box<dyn IClipMaskEngine>) -> Self {
        Self { masks }
    }
}

impl IClipSynthesisEngine for ClipSynthesisEngine {
    // Source: property_tree_manager.cc:945-964,1118-1194.
    fn Synthesize(&self, input: ClipSynthesisInput<'_>) -> Option<SyntheticClip> {
        let clip = input.clip;
        let axis_alignment = input.surface_misaligned
            || TransformsMayBe2dAxisMisaligned(
                &clip.LocalTransformSpaceUnalias(),
                input.effect_transform,
            );
        match (
            axis_alignment,
            clip.PaintClipRectIsRounded() || clip.HasClipPath(),
        ) {
            (false, false) => None,
            (true, false) => Some(SyntheticClip::AxisAlignment),
            (true, true) => Some(SyntheticClip::AxisAlignmentWithMask),
            (false, true) => Some(SyntheticClip::Mask(
                self.masks.Select(clip, input.uniform_corner_radii_only),
            )),
        }
    }

    // Source: property_tree_manager.cc:756-806. Even a shader clip or an empty
    // group needs its persistent isolation ID. Only a drawn picture mask gets
    // the destination-in child effect.
    fn EmitMask(&self, context: ClipMaskContext<'_, '_, '_>) -> Option<ClipMaskLayer> {
        let ClipMaskContext {
            clip,
            transform,
            isolation_id,
            draws_content,
            client,
            host,
            layer,
        } = context;
        let needs_layer = draws_content
            && layer
                .Host(host)
                .property_trees()
                .effect_tree()
                .Node(isolation_id)
                .mask_filter_info
                .IsEmpty();
        let mut isolation_element = ElementId::default();
        let mut element_id = ElementId::default();
        let cached = client.CreateOrReuseSynthesizedClipLayer(
            clip,
            transform,
            needs_layer,
            &mut isolation_element,
            &mut element_id,
            layer,
        );
        let tree = layer
            .HostMut(host)
            .property_trees_mut()
            .effect_tree_mutable();
        let isolation = tree.MutableNode(isolation_id);
        isolation.element_id = isolation_element;
        if !needs_layer {
            return None;
        }
        let clip_id = isolation.clip_id;
        let effect_id = tree.Insert(&EffectNode::default(), isolation_id);
        let effect = tree.MutableNode(effect_id);
        effect.element_id = element_id;
        effect.clip_id = clip_id;
        effect.blend_mode = BlendMode::kDstIn;
        Some(ClipMaskLayer {
            layer: cached.LayerRef().expect("synthesized mask picture layer"),
            clip_id,
            effect_id,
            element_id,
        })
    }
}
