//! The platform's native system colors the renderer's ui::ColorProvider maps
//! onto the CSS system colors (ui/color/color_id.h kColorNative*).
//!
//! On Windows ui::GetCurrentSysColors (ui/color/win/native_color_mixers_win.cc:
//! 27-43) reads them with GetSysColor, and MapNativeColorsToCssSystemColors
//! (ui/color/win/css_system_color_mixer_win.cc:14-35) makes them the light
//! (or forced-system) provider's kColorCssSystem* colors, which
//! LayoutTheme::SystemColorFromColorProvider (layout_theme.cc) returns for the
//! CSS system color keywords. The embedding reads them; engines receive them
//! as this value.

/// The kColorNative* colors MapNativeColorsToCssSystemColors reads, as
/// SkColor (0xAARRGGBB, skia::COLORREFToSkColor).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeSystemColors {
    /// COLOR_BTNFACE: kColorCssSystemBtnFace.
    pub btn_face: u32,
    /// COLOR_BTNTEXT: kColorCssSystemBtnText.
    pub btn_text: u32,
    /// COLOR_GRAYTEXT: kColorCssSystemGrayText.
    pub gray_text: u32,
    /// COLOR_HIGHLIGHT: kColorCssSystemHighlight.
    pub highlight: u32,
    /// COLOR_HIGHLIGHTTEXT: kColorCssSystemHighlightText.
    pub highlight_text: u32,
    /// COLOR_HOTLIGHT: kColorCssSystemHotlight, which ActiveText, LinkText
    /// and VisitedText take.
    pub hotlight: u32,
    /// COLOR_MENUHILIGHT: kColorCssSystemMenuHilight.
    pub menu_hilight: u32,
    /// COLOR_SCROLLBAR: kColorCssSystemScrollbar.
    pub scrollbar: u32,
    /// COLOR_WINDOW: kColorCssSystemWindow, which Field takes.
    pub window: u32,
    /// COLOR_WINDOWTEXT: kColorCssSystemWindowText, which FieldText takes.
    pub window_text: u32,
}
