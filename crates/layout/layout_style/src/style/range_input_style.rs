//! RangeInputType::AdjustStyle, range_input_type.cc:296-299. The inherited
//! InputTypeView::AdjustStyle is empty (input_type_view.h:116).
use super::computed_style::ComputedStyleBuilder;
pub fn AdjustRangeInputStyle(builder: &mut ComputedStyleBuilder) {
    builder.SetInlineBlockBaselineEdge(style_values::EInlineBlockBaselineEdge::kBorderBox);
}

// LayoutTheme::AdjustSliderThumbSize (layout_theme.cc:572-590). The web
// NativeTheme returns the same square size for both orientations
// (native_theme_base.cc:47-48,87-94).
pub fn AdjustSliderThumbSize(builder: &mut ComputedStyleBuilder) {
    use super::appearance::AppearanceValue::*;
    if matches!(
        builder.EffectiveAppearance(),
        kSliderThumbHorizontal | kSliderThumbVertical
    ) {
        const kSliderThumbThickness: f32 = 16.0;
        let size = foundation::Length::Fixed(kSliderThumbThickness * builder.EffectiveZoom());
        builder.SetWidth(&size);
        builder.SetHeight(&size);
    }
}

// SliderThumbElement::AdjustStyle (slider_thumb_element.cc:289-309).
// Use the host after theme adjustment. A CSS slider can still have a
// native thumb, and a native host supplies its own thumb appearance.
pub fn AdjustSliderThumbStyle(
    builder: &mut ComputedStyleBuilder,
    host: &super::computed_style::ComputedStyle,
) {
    use super::appearance::AppearanceValue::*;
    match host.EffectiveAppearance() {
        kSliderVertical
            if foundation::RuntimeEnabledFeatures::NonStandardAppearanceValueSliderVerticalEnabled() =>
        {
            builder.SetEffectiveAppearance(kSliderThumbVertical);
        }
        kSliderHorizontal => builder.SetEffectiveAppearance(kSliderThumbHorizontal),
        kMediaSlider => builder.SetEffectiveAppearance(kMediaSliderThumb),
        kMediaVolumeSlider => builder.SetEffectiveAppearance(kMediaVolumeSliderThumb),
        _ => {}
    }
    if builder.HasEffectiveAppearance() {
        AdjustSliderThumbSize(builder);
    }
}
