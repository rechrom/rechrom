//! `ComputedStyle::VisitedDependentColor` for the color longhands painters
//! read, as free functions over the live `ComputedStyle`.
//!
//! Chromium painters resolve colors from `fragment.Style()` with
//! `style.VisitedDependentColor(GetCSSPropertyX())`
//! (core/style/computed_style.cc:2509-2563), which dispatches to the
//! property's `Longhand::ColorIncludingFallback`
//! (core/css/properties/longhands/longhands_custom.cc). The CSS property
//! classes live in Style, which Paint may not name, so this module carries the
//! same per-property bodies keyed by [`ColorLonghand`], the stand-in for the
//! `const Longhand&` argument. Nothing is projected or stored: each call reads
//! the borrowed `ComputedStyle`, as Chromium's painters do.
//!
//! Generic `StyleColor` values (shadow colors, gradient stops, outline auto
//! focus rings) resolve through `ComputedStyle::ResolvedColor`
//! (computed_style.cc:2634-2640), which `layout_style` already provides.

#![allow(non_snake_case)]

use foundation::{Color};
use style_values::{EBorderStyle, EInsideLink};
use layout_style::css::style_color::StyleColor;
use layout_style::style::computed_style::ComputedStyle;

/// The color longhands whose `ColorIncludingFallback` painters reach through
/// `ComputedStyle::VisitedDependentColor`. Each unvisited property names its
/// `GetVisitedProperty()` counterpart (css_properties.json5 `visited_property`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorLonghand {
    kBackgroundColor,
    kBorderTopColor,
    kBorderRightColor,
    kBorderBottomColor,
    kBorderLeftColor,
    kColor,
    kColumnRuleColor,
    kOutlineColor,
    kTextDecorationColor,
    kTextEmphasisColor,
    kWebkitTextFillColor,
    kWebkitTextStrokeColor,
}

/// ComputedStyle::VisitedDependentColor(const Longhand&, bool*)
/// (core/style/computed_style.cc:2509-2517).
pub fn VisitedDependentColor(
    style: &ComputedStyle,
    color_property: ColorLonghand,
    mut is_current_color: Option<&mut bool>,
) -> Color {
    let unvisited_color =
        ColorIncludingFallback(color_property, false, style, is_current_color.as_deref_mut());
    VisitedDependentColorFrom(style, unvisited_color, color_property, is_current_color)
}

/// ComputedStyle::VisitedDependentColorFast (computed_style.h:2452-2470):
/// the common not-inside-a-visited-link case resolves the unvisited color
/// only.
#[inline]
pub fn VisitedDependentColorFast(style: &ComputedStyle, color_property: ColorLonghand) -> Color {
    if style.InsideLink() != EInsideLink::kInsideVisitedLink {
        return ColorIncludingFallback(color_property, false, style, None);
    }
    VisitedDependentColor(style, color_property, None)
}

/// ComputedStyle::VisitedDependentColor(const Color&, const Longhand&, bool*)
/// (core/style/computed_style.cc:2519-2563).
pub fn VisitedDependentColorFrom(
    style: &ComputedStyle,
    unvisited_color: Color,
    color_property: ColorLonghand,
    is_current_color: Option<&mut bool>,
) -> Color {
    if style.InsideLink() != EInsideLink::kInsideVisitedLink {
        return unvisited_color;
    }
    // Overwrite is_current_color based on the visited color.
    let visited_color = ColorIncludingFallback(color_property, true, style, is_current_color);
    // Take the alpha from the unvisited color, but get the RGB values from the
    // visited color.
    Color::FromColorSpace(
        visited_color.GetColorSpace(),
        Some(visited_color.Param0()),
        Some(visited_color.Param1()),
        Some(visited_color.Param2()),
        Some(unvisited_color.Alpha()),
    )
}

/// `Longhand::ColorIncludingFallback` of `color_property` (visited_link
/// false) or of its `GetVisitedProperty()` (visited_link true).
pub fn ColorIncludingFallback(
    color_property: ColorLonghand,
    visited_link: bool,
    style: &ComputedStyle,
    is_current_color: Option<&mut bool>,
) -> Color {
    use ColorLonghand::*;
    match (color_property, visited_link) {
        // longhands_custom.cc:1074-1095 BackgroundColor.
        (kBackgroundColor, false) => {
            let background_color = style.BackgroundColor();
            if !style.InForcedColorsMode()
                && !background_color.HasColorKeyword()
                && !background_color.IsUnresolvedColorFunction()
            {
                // Fast path.
                if let Some(output) = is_current_color {
                    *output = false;
                }
                return background_color.GetColor();
            }
            if style.ShouldForceColor(background_color) {
                return InternalForcedBackgroundColor(false, style, is_current_color);
            }
            background_color.Resolve(
                style.GetCurrentColor(None),
                style.UsedColorScheme(),
                is_current_color,
            )
        }
        // longhands_custom.cc:5482-5512 InternalVisitedBackgroundColor.
        (kBackgroundColor, true) => {
            let visited_background_color = style.InternalVisitedBackgroundColor();
            if style.ShouldForceColor(visited_background_color) {
                return InternalForcedBackgroundColor(true, style, is_current_color);
            }
            let mut visited_is_current_color = false;
            let color = visited_background_color.Resolve(
                style.GetInternalVisitedCurrentColor(None),
                style.UsedColorScheme(),
                Some(&mut visited_is_current_color),
            );
            // A transparent visited background was not set: return the
            // unvisited background (the alpha has to match anyway).
            if color == Color::kTransparent {
                // Overwrite is_current_color based on the unvisited color.
                return style.BackgroundColor().Resolve(
                    style.GetCurrentColor(None),
                    style.UsedColorScheme(),
                    is_current_color,
                );
            }
            if let Some(output) = is_current_color {
                *output = visited_is_current_color;
            }
            color
        }
        // longhands_custom.cc:1336-1348, 1588-1600, 1675-1687, 1762-1774
        // Border{Bottom,Left,Right,Top}Color.
        (kBorderTopColor, false) => {
            BorderColor(style, style.BorderTopColor(), style.BorderTopStyle(), is_current_color)
        }
        (kBorderRightColor, false) => BorderColor(
            style,
            style.BorderRightColor(),
            style.BorderRightStyle(),
            is_current_color,
        ),
        (kBorderBottomColor, false) => BorderColor(
            style,
            style.BorderBottomColor(),
            style.BorderBottomStyle(),
            is_current_color,
        ),
        (kBorderLeftColor, false) => BorderColor(
            style,
            style.BorderLeftColor(),
            style.BorderLeftStyle(),
            is_current_color,
        ),
        // longhands_custom.cc:5514-5601 InternalVisitedBorder*Color.
        (kBorderTopColor, true) => {
            VisitedBorderColor(style, style.InternalVisitedBorderTopColor(), is_current_color)
        }
        (kBorderRightColor, true) => {
            VisitedBorderColor(style, style.InternalVisitedBorderRightColor(), is_current_color)
        }
        (kBorderBottomColor, true) => {
            VisitedBorderColor(style, style.InternalVisitedBorderBottomColor(), is_current_color)
        }
        (kBorderLeftColor, true) => {
            VisitedBorderColor(style, style.InternalVisitedBorderLeftColor(), is_current_color)
        }
        // longhands_custom.cc:2351-2359 Color, 6060-6065 InternalForcedColor.
        (kColor, false) => {
            if style.ShouldForceColor(style.Color()) {
                return style.GetInternalForcedCurrentColor(is_current_color);
            }
            style.GetCurrentColor(is_current_color)
        }
        // longhands_custom.cc:4913-4922 InternalVisitedColor,
        // 6132-6137 InternalForcedVisitedColor.
        (kColor, true) => {
            if style.ShouldForceColor(style.InternalVisitedColor()) {
                return style.GetInternalForcedVisitedCurrentColor(is_current_color);
            }
            style.GetInternalVisitedCurrentColor(is_current_color)
        }
        // longhands_custom.cc:2621-2632 ColumnRuleColor.
        (kColumnRuleColor, false) => {
            let column_rule_color = style.ColumnRuleColor().GetLegacyValue();
            UnvisitedCurrentColorForced(style, &column_rule_color, is_current_color)
        }
        // longhands_custom.cc:5840-5853 InternalVisitedColumnRuleColor.
        (kColumnRuleColor, true) => {
            let visited_column_rule_color = style.InternalVisitedColumnRuleColor().GetLegacyValue();
            VisitedCurrentColorForced(style, &visited_column_rule_color, is_current_color)
        }
        // longhands_custom.cc:7503-7514 OutlineColor.
        (kOutlineColor, false) => {
            let outline_color = style.OutlineColor();
            if style.ShouldForceColor(outline_color) {
                return InternalForcedOutlineColor(false, style, is_current_color);
            }
            outline_color.Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), is_current_color)
        }
        // longhands_custom.cc:5855-5868 InternalVisitedOutlineColor.
        (kOutlineColor, true) => {
            let visited_outline_color = style.InternalVisitedOutlineColor();
            if style.ShouldForceColor(visited_outline_color) {
                return InternalForcedOutlineColor(true, style, is_current_color);
            }
            visited_outline_color.Resolve(
                style.GetInternalVisitedCurrentColor(None),
                style.UsedColorScheme(),
                is_current_color,
            )
        }
        // longhands_custom.cc:9840-9852 TextDecorationColor.
        (kTextDecorationColor, false) => {
            let decoration_color = style.DecorationColorIncludingFallback(false);
            UnvisitedCurrentColorForced(style, &decoration_color, is_current_color)
        }
        // longhands_custom.cc:5900-5913 InternalVisitedTextDecorationColor.
        (kTextDecorationColor, true) => {
            let visited_decoration_color = style.DecorationColorIncludingFallback(true);
            VisitedCurrentColorForced(style, &visited_decoration_color, is_current_color)
        }
        // longhands_custom.cc:11871-11882 TextEmphasisColor.
        (kTextEmphasisColor, false) => {
            UnvisitedCurrentColorForced(style, style.TextEmphasisColor(), is_current_color)
        }
        // longhands_custom.cc:5915-5928 InternalVisitedTextEmphasisColor.
        (kTextEmphasisColor, true) => VisitedCurrentColorForced(
            style,
            style.InternalVisitedTextEmphasisColor(),
            is_current_color,
        ),
        // longhands_custom.cc:12125-12136 WebkitTextFillColor.
        (kWebkitTextFillColor, false) => {
            UnvisitedCurrentColorForced(style, style.TextFillColor(), is_current_color)
        }
        // longhands_custom.cc:5930-5943 InternalVisitedTextFillColor.
        (kWebkitTextFillColor, true) => VisitedCurrentColorForced(
            style,
            style.InternalVisitedTextFillColor(),
            is_current_color,
        ),
        // longhands_custom.cc:12166-12177 WebkitTextStrokeColor.
        (kWebkitTextStrokeColor, false) => {
            UnvisitedCurrentColorForced(style, style.TextStrokeColor(), is_current_color)
        }
        // longhands_custom.cc:5945-5958 InternalVisitedTextStrokeColor.
        (kWebkitTextStrokeColor, true) => VisitedCurrentColorForced(
            style,
            style.InternalVisitedTextStrokeColor(),
            is_current_color,
        ),
    }
}

/// The shared body of the unvisited longhands whose forced color is the
/// forced current color (ColumnRuleColor, TextDecorationColor,
/// TextEmphasisColor, WebkitText{Fill,Stroke}Color).
fn UnvisitedCurrentColorForced(
    style: &ComputedStyle,
    color: &StyleColor,
    is_current_color: Option<&mut bool>,
) -> Color {
    if style.ShouldForceColor(color) {
        return style.GetInternalForcedCurrentColor(is_current_color);
    }
    color.Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), is_current_color)
}

/// The shared body of their InternalVisited* counterparts.
fn VisitedCurrentColorForced(
    style: &ComputedStyle,
    color: &StyleColor,
    is_current_color: Option<&mut bool>,
) -> Color {
    if style.ShouldForceColor(color) {
        return style.GetInternalForcedVisitedCurrentColor(is_current_color);
    }
    color.Resolve(
        style.GetInternalVisitedCurrentColor(None),
        style.UsedColorScheme(),
        is_current_color,
    )
}

/// Border*Color::ColorIncludingFallback (unvisited).
fn BorderColor(
    style: &ComputedStyle,
    color: &StyleColor,
    border_style: EBorderStyle,
    is_current_color: Option<&mut bool>,
) -> Color {
    if style.ShouldForceColor(color) {
        return InternalForcedBorderColor(false, style, is_current_color);
    }
    BorderSideColor(style, color, border_style, false, is_current_color)
}

/// InternalVisitedBorder*Color::ColorIncludingFallback.
fn VisitedBorderColor(
    style: &ComputedStyle,
    color: &StyleColor,
    is_current_color: Option<&mut bool>,
) -> Color {
    if style.ShouldForceColor(color) {
        return InternalForcedBorderColor(true, style, is_current_color);
    }
    color.Resolve(
        style.GetInternalVisitedCurrentColor(None),
        style.UsedColorScheme(),
        is_current_color,
    )
}

/// ComputedStyleUtils::BorderSideColor
/// (core/css/properties/computed_style_utils.cc:214-240).
/// TableDefaultBorderColorCurrentColor is stable at this Chromium revision.
pub fn BorderSideColor(
    style: &ComputedStyle,
    color: &StyleColor,
    border_style: EBorderStyle,
    visited_link: bool,
    is_current_color: Option<&mut bool>,
) -> Color {
    let current_color = if visited_link {
        style.GetInternalVisitedCurrentColor(None)
    } else if matches!(
        border_style,
        EBorderStyle::kInset | EBorderStyle::kOutset | EBorderStyle::kRidge | EBorderStyle::kGroove
    ) {
        if style.IsDisplayTableType() {
            style.GetCurrentColor(None)
        } else {
            // FIXME: Treating styled borders with initial color differently
            // causes problems, see crbug.com/316559, crbug.com/276231
            Color::FromRGB(238, 238, 238)
        }
    } else {
        style.GetCurrentColor(None)
    };
    color.Resolve(current_color, style.UsedColorScheme(), is_current_color)
}

/// InternalForcedBackgroundColor::ColorIncludingFallback
/// (longhands_custom.cc:5960-5993).
fn InternalForcedBackgroundColor(
    visited_link: bool,
    style: &ComputedStyle,
    is_current_color: Option<&mut bool>,
) -> Color {
    let mut alpha_is_current_color = false;
    let (forced_current_color, alpha) = if visited_link {
        (
            style.GetInternalForcedVisitedCurrentColor(None),
            style
                .InternalVisitedBackgroundColor()
                .Resolve(
                    style.GetInternalVisitedCurrentColor(None),
                    style.UsedColorScheme(),
                    Some(&mut alpha_is_current_color),
                )
                .Alpha(),
        )
    } else {
        (
            style.GetInternalForcedCurrentColor(None),
            style
                .BackgroundColor()
                .Resolve(
                    style.GetCurrentColor(None),
                    style.UsedColorScheme(),
                    Some(&mut alpha_is_current_color),
                )
                .Alpha(),
        )
    };
    let mut result_is_current_color = false;
    let mut result = style.InternalForcedBackgroundColor().Resolve(
        forced_current_color,
        style.UsedColorScheme(),
        Some(&mut result_is_current_color),
    );
    result.SetAlpha(alpha);
    if let Some(output) = is_current_color {
        *output = alpha_is_current_color || result_is_current_color;
    }
    result
}

/// InternalForcedBorderColor::ColorIncludingFallback
/// (longhands_custom.cc:6006-6016).
fn InternalForcedBorderColor(
    visited_link: bool,
    style: &ComputedStyle,
    is_current_color: Option<&mut bool>,
) -> Color {
    let current_color = if visited_link {
        style.GetInternalForcedVisitedCurrentColor(None)
    } else {
        style.GetInternalForcedCurrentColor(None)
    };
    style
        .InternalForcedBorderColor()
        .Resolve(current_color, style.UsedColorScheme(), is_current_color)
}

/// InternalForcedOutlineColor::ColorIncludingFallback
/// (longhands_custom.cc:6078-6088).
fn InternalForcedOutlineColor(
    visited_link: bool,
    style: &ComputedStyle,
    is_current_color: Option<&mut bool>,
) -> Color {
    let current_color = if visited_link {
        style.GetInternalForcedVisitedCurrentColor(None)
    } else {
        style.GetInternalForcedCurrentColor(None)
    };
    style
        .InternalForcedOutlineColor()
        .Resolve(current_color, style.UsedColorScheme(), is_current_color)
}
