#![allow(non_snake_case)]

use layout::result::FragmentKind;
use layout::result::FragmentPaintData;
use foundation::EPosition;
use layout::object::LayoutObject;
use layout::values::NodeKind;
use layout_style::style::computed_style::ComputedStyle;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintLayerClassification {
    pub is_paint_layer: bool,
    pub is_stacking_context: bool,
    pub is_stacked: bool,
    pub stacking_level: i32,
}

/// The style facts that give a box its own PaintLayer and stacking context
/// (layout_box_model_object.cc LayerTypeRequired, computed_style.cc
/// IsStackingContextWithoutContainment): a transform-related property or
/// transform will-change, opacity, filter, backdrop-filter, blending,
/// isolation, clip-path and masks, read from the live `ComputedStyle`.
fn HasLayerGroupingStyle(style: &ComputedStyle) -> bool {
    !style.Translate().is_null()
        || !style.Rotate().is_null()
        || !style.Scale().is_null()
        || style.HasTransformOperations()
        || style.HasOffset()
        || style.HasWillChangeAnyTransformProperty()
        || style.Opacity() != 1.0
        || style.HasFilter()
        || style.HasBoxReflect()
        || style.HasBackdropFilter()
        || style.GetBlendMode() != foundation::BlendMode::kNormal
        || style.Isolation() == foundation::EIsolation::kIsolate
        || style.ClipPath().is_some()
        || style.MaskLayers().AnyLayerHasImage()
        || !style.MaskBoxImage().GetImage().is_null()
}

// Keep the fragment-side projection of Blink's PaintLayer/stacking rules in
// paint. Interaction consumes this result to walk the inverse paint order; it
// must not grow its own, subtly different definition of a paint layer.
pub fn ClassifyFragmentPaintLayer(
    fragment: &FragmentPaintData,
    is_root: bool,
    is_flex_or_grid_item: bool,
) -> PaintLayerClassification {
    // The source Layout owner decides both presence and absence. SVG children
    // deliberately have no CSS PaintLayer; ScopedSVGPaintState owns their
    // transform/effect scope and records masks after their content. Treating a
    // zero client id as unknown would promote transformed or masked SVG
    // siblings above later untransformed ones.
    if fragment.paint.PaintLayerStateIsAuthoritative() {
        let is_paint_layer = fragment.ViewKind() == FragmentKind::kBox
            && fragment.ViewEstablishesPaintState()
            && fragment.paint.PaintLayerClientId() != 0
            && fragment.paint.PaintLayerIsSelfPainting();
        return PaintLayerClassification {
            is_paint_layer,
            is_stacking_context: is_paint_layer
                && (is_root || fragment.paint.PaintLayerIsStackingContext()),
            is_stacked: is_paint_layer && fragment.paint.PaintLayerIsStacked(),
            stacking_level: if is_paint_layer {
                fragment.paint.PaintLayerStackingLevel()
            } else {
                0
            },
        };
    }
    // The object's live ComputedStyle (`object.StyleRef()`), as
    // LayoutBoxModelObject::LayerTypeRequired and
    // ComputedStyle::IsStackingContextWithoutContainment read it.
    let style = if fragment.paint.HasSource() { fragment.Style() } else { None };
    let establishes = fragment.ViewEstablishesPaintState();
    let position = match fragment.GetLayoutObject() {
        Some(object) if fragment.paint.HasSource() => object.StyleRef().GetPosition(),
        _ => EPosition::kStatic,
    };
    let z_index = style.and_then(|style| (!style.HasAutoZIndex()).then(|| style.ZIndex()));
    let positioned_z_index =
        z_index.is_some() && (position != EPosition::kStatic || is_flex_or_grid_item);
    let mut stacking_level = if positioned_z_index { z_index.unwrap() } else { 0 };
    let mut is_paint_layer = is_root
        || fragment.paint.SourceKind() == NodeKind::kSvgRoot
        || (establishes
            && style.is_some_and(|style| {
                position != EPosition::kStatic
                    || positioned_z_index
                    || HasLayerGroupingStyle(style)
            }));
    // A source PaintLayer is authoritative when the bridge exported one.
    // Borrowed line/text fragments never become independent layer owners.
    if fragment.paint.PaintLayerClientId() != 0 {
        is_paint_layer = fragment.ViewKind() == FragmentKind::kBox
            && establishes
            && fragment.paint.PaintLayerIsSelfPainting();
    }
    let mut is_stacking_context = is_root
        || (establishes
            && style.is_some_and(|style| {
                positioned_z_index
                    || position == EPosition::kFixed
                    || position == EPosition::kSticky
                    || HasLayerGroupingStyle(style)
            }));
    if fragment.paint.PaintLayerClientId() != 0 && is_paint_layer {
        is_stacking_context = is_root || fragment.paint.PaintLayerIsStackingContext();
        stacking_level = fragment.paint.PaintLayerStackingLevel();
    }
    PaintLayerClassification {
        is_paint_layer,
        is_stacking_context,
        is_stacked: is_paint_layer && (is_stacking_context || positioned_z_index),
        stacking_level,
    }
}

#[cfg(test)]
mod layer_ownership_tests {
    use super::*;

    #[test]
    fn known_absence_and_presence_do_not_use_standalone_style_fallback() {
        let mut fragment = FragmentPaintData::default();
        fragment.kind = FragmentKind::kBox;
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.style.transform = Some(Default::default());
        assert!(ClassifyFragmentPaintLayer(&fragment, false, false).is_paint_layer);

        fragment.paint.paint_layer_state_is_authoritative = true;
        assert_eq!(
            ClassifyFragmentPaintLayer(&fragment, false, false),
            PaintLayerClassification::default()
        );

        fragment.paint.style.mask_images.push(Default::default());
        assert_eq!(
            ClassifyFragmentPaintLayer(&fragment, false, false),
            PaintLayerClassification::default()
        );
        fragment.paint.style.mask_images.clear();

        fragment.paint.paint_layer_client_id = 91;
        fragment.paint.paint_layer_is_self_painting = true;
        fragment.paint.paint_layer_is_stacking_context = true;
        fragment.paint.paint_layer_is_stacked = true;
        fragment.paint.paint_layer_stacking_level = -2;
        assert_eq!(
            ClassifyFragmentPaintLayer(&fragment, false, false),
            PaintLayerClassification {
                is_paint_layer: true,
                is_stacking_context: true,
                is_stacked: true,
                stacking_level: -2,
            }
        );
        fragment.paint.paint_layer_is_self_painting = false;
        assert_eq!(
            ClassifyFragmentPaintLayer(&fragment, false, false),
            PaintLayerClassification::default()
        );
    }
}
