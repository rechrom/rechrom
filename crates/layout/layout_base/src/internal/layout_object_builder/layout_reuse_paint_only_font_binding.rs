//! Reuse-owned preservation of source fonts across paint-only style updates.

use layout_style::style::computed_style::{
    ComputedStyle as StyleComputedStyle, ComputedStyleBuilder,
};

// Chromium's ComputedStyle already owns the Font selected for its document
// environment. Preserve that platform binding when a paint-only replacement
// installs StyleEngine's unresolved canonical style.
#[inline(never)]
pub(super) fn PreservePaintOnlyFontBinding(
    style: *const StyleComputedStyle,
    previous: &StyleComputedStyle,
) -> *const StyleComputedStyle {
    let font = previous.FontBinding();
    let container = previous.ContainerFontBinding();
    let incoming = unsafe { &*style };
    let copy_font = font.GetNonNull().is_some() && incoming.FontBinding() != font;
    let copy_container = container.GetNonNull().is_some() && incoming.ContainerFontBinding() != container;
    if !copy_font && !copy_container {
        return style;
    }
    let mut builder = ComputedStyleBuilder::from_style(incoming);
    if copy_font {
        builder.SetFont(font);
    }
    if copy_container {
        builder.SetContainerFont(container);
    }
    builder.TakeStyle()
}

/// Whether the platform Font resolved for `previous` also serves `current`:
/// the boundary's FontRequest (layout_invalidation_prepare_tree::rebind_font)
/// reads only the FontDescription, writing mode, text orientation and zoom.
/// The description includes math sizing. Chromium's FontBuilder likewise
/// keeps the existing Font when no font property changed
/// (core/css/resolver/font_builder.cc FontBuilder::CreateFont).
#[inline(never)]
pub(super) fn FontRequestInputsEqual(
    previous: &StyleComputedStyle,
    current: &StyleComputedStyle,
) -> bool {
    previous.GetWritingMode() == current.GetWritingMode()
        && previous.GetTextOrientation() == current.GetTextOrientation()
        && previous.EffectiveZoom() == current.EffectiveZoom()
        && previous.GetFontDescription() == current.GetFontDescription()
}
