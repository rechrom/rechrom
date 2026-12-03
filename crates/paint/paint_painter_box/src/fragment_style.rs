#![allow(non_snake_case)]

//! The box painters' reads of the painted fragment's live `ComputedStyle`.
//!
//! Chromium's box painters read `box_fragment_.Style()` (or the
//! LayoutObject's `StyleRef()`) with the ComputedStyle getters
//! (core/paint/box_fragment_painter.cc, box_painter_base.cc,
//! box_border_painter.cc, outline_painter.cc, nine_piece_image_painter.cc).
//! These helpers borrow that same owner through `FragmentPaintData::Style()`
//! (physical_fragment.h:300) and convert the resolved `blink::Color` to the
//! paint `Color` value at the recording, as `Color::toSkColor4f` does in
//! GraphicsContext. Nothing is projected or stored.

use layout::result::FragmentPaintData;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::paint_style_export::{ColorValue, ShadowValue};
use layout_style_paint::visited_dependent_color::{VisitedDependentColorFast, ColorLonghand};
use paint_input_types::layout_input::{BorderLineStyle, PaintShadow};
use paint_input_types::layout_input_types::Color;

use crate::paint_auto_dark_mode::{ElementRole, InvertColorIfNeededForStyle};

/// `fragment.Style()` (physical_fragment.h:300): the painted fragment's live
/// ComputedStyle. A painted fragment always has one in Chromium.
#[inline]
pub(crate) fn FragmentStyle(fragment: &FragmentPaintData) -> &ComputedStyle {
    fragment
        .Style()
        .expect("painted fragment has a live ComputedStyle")
}

/// `style.Visibility() == EVisibility::kVisible`.
#[inline]
pub(crate) fn StyleIsVisible(style: &ComputedStyle) -> bool {
    style.Visibility() == foundation::EVisibility::kVisible
}

/// `style.VisitedDependentColor(GetCSSPropertyX())`
/// (computed_style.cc:2509-2563) as a paint color.
#[inline]
pub(crate) fn StyleVisitedColor(style: &ComputedStyle, property: ColorLonghand) -> Color {
    ColorValue(VisitedDependentColorFast(style, property))
}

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

/// `style.ResolvedColor(color)` (computed_style.cc:2634-2640) as a paint
/// color, for StyleColors that are not a VisitedDependentColor longhand.
#[inline]
pub(crate) fn StyleResolvedColor(
    style: &ComputedStyle,
    color: &layout_style::css::style_color::StyleColor,
) -> Color {
    ColorValue(style.ResolvedColor(color, None))
}

/// `style.OutlineStyle()` as the paint line style.
#[inline]
pub(crate) fn StyleOutlineStyle(style: &ComputedStyle) -> BorderLineStyle {
    layout_style_paint::paint_style_export::BorderStyle(style.OutlineStyle())
}

/// `ComputedStyle::OutlineWidth()` as painters use it: zero when
/// `outline-style: none` (ComputedStyle::OutlineWidth, computed_style.h).
#[inline]
pub(crate) fn StyleOutlineWidth(style: &ComputedStyle) -> f64 {
    if style.OutlineStyle() == foundation::EBorderStyle::kNone {
        0.0
    } else {
        *style.OutlineWidth() as f64
    }
}

/// `style.BoxShadow()` (computed_style.h), each ShadowData resolved against
/// the style's current color (ShadowData::GetColor().Resolve(...),
/// box_painter_base.cc:168-568). Empty when the style has no box shadow.
pub(crate) fn StyleBoxShadows(style: &ComputedStyle) -> impl DoubleEndedIterator<Item = PaintShadow> + '_ {
    let list = unsafe { style.BoxShadow().as_ref() };
    list.into_iter()
        .flat_map(|list| list.Shadows().iter())
        .map(move |shadow| ShadowValue(style, shadow))
}

/// `style.TextShadow()` (computed_style.h), resolved as StyleBoxShadows.
pub(crate) fn StyleTextShadows(style: &ComputedStyle) -> impl DoubleEndedIterator<Item = PaintShadow> + '_ {
    let list = unsafe { style.TextShadow().as_ref() };
    list.into_iter()
        .flat_map(|list| list.Shadows().iter())
        .map(move |shadow| ShadowValue(style, shadow))
}

/// PaintAutoDarkMode(fragment.Style(), role) applied to `color`
/// (paint_auto_dark_mode.h:20-24). The pause is the GraphicsContext's
/// ScopedAutoDarkModeState, which PrePaint leaves on the fragment's paint
/// state; it is not a style value.
#[inline]
pub(crate) fn InvertColorIfNeededForFragment(
    fragment: &FragmentPaintData,
    color: Color,
    role: ElementRole,
) -> Color {
    InvertColorIfNeededForStyle(
        FragmentStyle(fragment),
        fragment.paint.style.auto_dark_mode_paused(),
        color,
        role,
    )
}
