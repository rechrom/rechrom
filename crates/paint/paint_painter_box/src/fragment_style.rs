//! Box-specific style reads.
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values::ShadowValue;
use layout_style::style::visited_dependent_color::ColorLonghand;
use paint_input_types::layout_input::{BorderLineStyle, PaintShadow};
use paint_input_types::layout_input_types::Color;
pub(crate) use paint_painter_base::fragment_style::{
    FragmentStyle, InvertColorIfNeededForFragment, ShouldForceWhiteBackgroundForPrintEconomy,
    StyleIsVisible, StyleVisitedColor,
};

/// `style.VisitedDependentColor(GetCSSPropertyBorder{Top,Right,Bottom,Left}Color())`
/// for the physical edge index (0 top, 1 right, 2 bottom, 3 left), as
/// `ComputedStyle::GetBorderEdgeInfo` reads it for BoxBorderPainter
/// (computed_style.cc).
pub(crate) fn StyleBorderColor(style: &ComputedStyle, edge: usize) -> Color {
    StyleVisitedColor(
        style,
        match edge {
            0 => ColorLonghand::kBorderTopColor,
            1 => ColorLonghand::kBorderRightColor,
            2 => ColorLonghand::kBorderBottomColor,
            _ => ColorLonghand::kBorderLeftColor,
        },
    )
}

/// The four border colors in physical edge order.
pub(crate) fn StyleBorderColors(style: &ComputedStyle) -> [Color; 4] {
    [
        StyleBorderColor(style, 0),
        StyleBorderColor(style, 1),
        StyleBorderColor(style, 2),
        StyleBorderColor(style, 3),
    ]
}

/// `style.OutlineStyle()` as the paint line style.
#[inline]
pub(crate) fn StyleOutlineStyle(style: &ComputedStyle) -> BorderLineStyle {
    layout_style_paint::style_paint_values::BorderStyle(style.OutlineStyle())
}

/// `ComputedStyle::OutlineWidth()` as painters use it: zero when
/// `outline-style: none` (ComputedStyle::OutlineWidth, computed_style.h).
#[inline]
pub(crate) fn StyleOutlineWidth(style: &ComputedStyle) -> f64 {
    if style.OutlineStyle() == style_values::EBorderStyle::kNone {
        0.0
    } else {
        *style.OutlineWidth() as f64
    }
}

/// `style.BoxShadow()` (computed_style.h), each ShadowData resolved against
/// the style's current color (ShadowData::GetColor().Resolve(...),
/// box_painter_base.cc:168-568). Empty when the style has no box shadow.
pub(crate) fn StyleBoxShadows(
    style: &ComputedStyle,
) -> impl DoubleEndedIterator<Item = PaintShadow> + '_ {
    let list = unsafe { style.BoxShadow().as_ref() };
    list.into_iter()
        .flat_map(|list| list.Shadows().iter())
        .map(move |shadow| ShadowValue(style, shadow))
}
