//! Adapt the full platform theme to the CSS viewport-unit calculation.
use layout_style::style::scrollbar_metrics::{self as css, ScrollbarWidths};
use paint_input_types::layout_input_types::ScrollbarThemeMetrics;
use style_values::EScrollbarWidth;

pub use css::{mojom, StyleBasedScrollbarData};

fn widths(theme: &ScrollbarThemeMetrics) -> ScrollbarWidths {
    ScrollbarWidths {
        auto_thickness: theme.auto_thickness,
        thin_thickness: theme.thin_thickness,
        uses_overlay_scrollbars: theme.uses_overlay_scrollbars,
    }
}

pub fn ScrollbarThemeThickness(metrics: &ScrollbarThemeMetrics, width: EScrollbarWidth) -> i32 {
    css::ScrollbarThemeThickness(&widths(metrics), width)
}

pub fn ComputeScrollbarWidthsForViewportUnitsFromInputs(
    scrollbar_properties: StyleBasedScrollbarData,
    visual_viewport_supplies_scrollbars: bool,
    hide_scrollbars: bool,
    theme: &ScrollbarThemeMetrics,
) -> gfx::Size {
    css::ComputeScrollbarWidthsForViewportUnitsFromInputs(
        scrollbar_properties,
        visual_viewport_supplies_scrollbars,
        hide_scrollbars,
        &widths(theme),
    )
}
