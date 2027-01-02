//! Shared style reads for painters. Borrow the fragment's live ComputedStyle.
use crate::paint_auto_dark_mode::{ElementRole, InvertColorIfNeededForStyle};
use layout::result::FragmentPaintData;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values::ColorValue;
use layout_style::style::visited_dependent_color::{ColorLonghand, VisitedDependentColorFast};
use paint_input_types::layout_input_types::Color;

/// `fragment.Style()` (physical_fragment.h:300): the painted fragment's live
/// ComputedStyle. A painted fragment always has one in Chromium.
#[inline]
pub fn FragmentStyle(fragment: &FragmentPaintData) -> &ComputedStyle {
    fragment
        .Style()
        .expect("painted fragment has a live ComputedStyle")
}

/// `style.Visibility() == EVisibility::kVisible`.
#[inline]
pub fn StyleIsVisible(style: &ComputedStyle) -> bool {
    style.Visibility() == style_values::EVisibility::kVisible
}

/// `style.VisitedDependentColor(GetCSSPropertyX())`
/// (computed_style.cc:2509-2563) as a paint color.
#[inline]
pub fn StyleVisitedColor(style: &ComputedStyle, property: ColorLonghand) -> Color {
    ColorValue(VisitedDependentColorFast(style, property))
}

/// `style.ResolvedColor(color)` (computed_style.cc:2634-2640) as a paint
/// color, for StyleColors that are not a VisitedDependentColor longhand.
#[inline]
pub fn StyleResolvedColor(
    style: &ComputedStyle,
    color: &layout_style::css::style_color::StyleColor,
) -> Color {
    ColorValue(style.ResolvedColor(color, None))
}

/// PaintAutoDarkMode(fragment.Style(), role) applied to `color`
/// (paint_auto_dark_mode.h:20-24). The pause is the GraphicsContext's
/// ScopedAutoDarkModeState, which PrePaint leaves on the fragment's paint
/// state; it is not a style value.
#[inline]
pub fn InvertColorIfNeededForFragment(
    fragment: &FragmentPaintData,
    color: Color,
    role: ElementRole,
) -> Color {
    InvertColorIfNeededForStyle(
        FragmentStyle(fragment),
        fragment.AutoDarkModePaused(),
        color,
        role,
    )
}

#[inline]
pub fn ShouldForceWhiteBackgroundForPrintEconomy(fragment: &FragmentPaintData) -> bool {
    fragment.paint.IsPrinting()
        && crate::box_painter_base::ShouldForceWhiteBackgroundForPrintEconomyForStyle(
            fragment,
            FragmentStyle(fragment),
        )
}
