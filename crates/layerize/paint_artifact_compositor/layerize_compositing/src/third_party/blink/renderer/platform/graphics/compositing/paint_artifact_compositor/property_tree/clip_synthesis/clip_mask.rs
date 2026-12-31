//! Clip-space mask selection.
use super::*;
use crate::commit::skia_region::{MakeSkRoundedRect, SkRoundedRectValue};

// Kept: blink::PropertyTreeManager::ShaderBasedRRect, property_tree_manager.cc:984-1036.
pub trait IClipMaskEngine {
    fn Select(&self, clip: &ClipPaintPropertyNode, uniform_corner_radii_only: bool) -> ClipMask;
}

pub struct ClipMaskEngine;
impl IClipMaskEngine for ClipMaskEngine {
    fn Select(&self, clip: &ClipPaintPropertyNode, uniform_corner_radii_only: bool) -> ClipMask {
        if clip.HasClipPath() {
            return ClipMask::Picture;
        }
        let Some(rect) = clip.PaintClipRRect() else {
            return ClipMask::Picture;
        };
        let radii = &rect.corner_radii;
        if radii.iter().any(|r| r.x() != r.y())
            || (uniform_corner_radii_only && radii[1..].iter().any(|r| *r != radii[0]))
        {
            return ClipMask::Picture;
        }

        // The source calls ShaderBasedRRect in the clip's local transform
        // space (property_tree_manager.cc:1109-1117,1156-1160). SkRRect
        // normalizes overlapping radii before they reach the compositor.
        let rounded = MakeSkRoundedRect(&rect);
        if !rounded.isValid() {
            return ClipMask::Picture;
        }
        ClipMask::Rounded(SkRoundedRectValue(&rounded))
    }
}
