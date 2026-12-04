#![allow(non_snake_case)]

use super::super::layout_object::LayoutObject;

pub mod anchor_map_internal {
    use super::*;

    // cpp: layoutng/internal/anchor_map_services.h:12-12
    // cpp: layoutng/internal/anchor_map_services.cc:18-28
    // Source: core/layout/anchor_map.cc:16-34. Blink asks the element's
    // ElementAnimations EffectStack whether a transform, translate, rotate
    // or scale animation runs on the compositor; ElementAnimations::
    // UpdateAnimationFlags records exactly those facts on the element's
    // ComputedStyle (IsRunning*AnimationOnCompositor), which the
    // LayoutObject shares, so they are read there.
    pub fn HasRunningTransformAnimation(layout_object: &LayoutObject) -> bool {
        if layout_object
            .GetNode()
            .is_none_or(|node| !node.IsElementNode())
        {
            return false;
        }
        let style = layout_object.StyleRef();
        style.IsRunningTransformAnimationOnCompositor()
            || style.IsRunningTranslateAnimationOnCompositor()
            || style.IsRunningRotateAnimationOnCompositor()
            || style.IsRunningScaleAnimationOnCompositor()
    }
}
