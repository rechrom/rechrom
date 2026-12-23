//! Shared scalar identity from Blink core/scroll/scroll_types.h:155-167.
#![allow(non_camel_case_types, non_snake_case)]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScrollbarPart {
    kNoPart = 0,
    kBackButtonStartPart = 1,
    kForwardButtonStartPart = 1 << 1,
    kBackTrackPart = 1 << 2,
    kThumbPart = 1 << 3,
    kForwardTrackPart = 1 << 4,
    kBackButtonEndPart = 1 << 5,
    kForwardButtonEndPart = 1 << 6,
    kScrollbarBGPart = 1 << 7,
    kTrackBGPart = 1 << 8,
    kAllParts = 0xffff_ffff,
}
impl crate::Traceable for ScrollbarPart {
    fn Trace(&self, _visitor: &mut crate::Visitor<'_>) {}
}
impl crate::heap_hash_containers::StrongHeapMapKey for ScrollbarPart {}

/// The live Scrollbar facts Blink's StyleRequest(pseudo_id, scrollbar,
/// part, originating_style) carries for a custom scrollbar part
/// (core/css/resolver/style_request.h; read by
/// SelectorChecker::CheckScrollbarPseudoClass, selector_checker.cc). Layout
/// reads them from its Scrollbar owner when CustomScrollbar::
/// UpdateScrollbarPart asks for a part style (custom_scrollbar.cc:137-165,
/// 240-288); Style resolves the part with them. FocusController::IsActive
/// (:window-inactive) is Style's own page-focus input, not part of this
/// value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollbarPartStyleState {
    /// Scrollbar::Enabled (:enabled / :disabled).
    pub enabled: bool,
    /// Scrollbar::Orientation() == kHorizontalScrollbar (:horizontal /
    /// :vertical).
    pub horizontal: bool,
    /// Scrollbar::HoveredPart (:hover).
    pub hovered_part: ScrollbarPart,
    /// Scrollbar::PressedPart (:active).
    pub pressed_part: ScrollbarPart,
    /// ScrollbarTheme::NativeThemeHasButtons (:single-button,
    /// :double-button, :no-button).
    pub native_theme_has_buttons: bool,
    /// Scrollbar::IsScrollCornerVisible (:corner-present).
    pub scroll_corner_visible: bool,
}
