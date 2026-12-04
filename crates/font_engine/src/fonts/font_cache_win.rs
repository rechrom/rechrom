//! FontCache's Windows system-font settings, translated from
//! third_party/blink/renderer/platform/fonts/font_cache.h:173-211 and
//! win/font_cache_skia_win.cc:66-81,123-153 (Chromium 6c1d401f).
//!
//! Chromium keeps these as FontCache statics written by
//! WebViewImpl::UpdateFontRenderingFromRendererPrefs (web_view_impl.cc:
//! 3647-3668) from the renderer preferences the browser fills in
//! RenderViewHostImpl::GetPlatformSpecificPrefs (render_view_host_impl.cc:
//! 250-264, from gfx::win::SystemFonts and gfx::GetFontRenderParams). Here
//! they are one typed value: the embedding queries the platform and sends it
//! through `FontMutation::SystemSettingsChanged`; FontEngine keeps it and
//! Style reads it back through the engine (LayoutThemeFontProviderWin).
//!
//! Only Windows fills the system font metrics and the text rendering
//! preferences; on macOS and Linux Chromium has no such FontCache state
//! (layout_theme_font_provider_default.cc, FontPlatformData's own render
//! style), so those embeddings send the default value.

/// One NONCLIENTMETRICS font as the renderer preferences carry it: the mapped
/// face name and the font size (`*_font_height`, tmHeight -
/// tmInternalLeading; render_view_host_impl.cc:250-253).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemFontMetrics {
    pub family_name: String,
    pub height: i32,
}

/// The renderer-preference font settings FontCache stores on Windows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemFontSettings {
    /// `menu_font_family_name` / `menu_font_height`.
    pub menu_font: SystemFontMetrics,
    /// `small_caption_font_family_name` / `small_caption_font_height`.
    pub small_caption_font: SystemFontMetrics,
    /// `status_font_family_name` / `status_font_height`.
    pub status_font: SystemFontMetrics,
    /// The process ANSI code page (Win32 GetACP), which
    /// EnsureMinimumFontHeightIfNeeded consults. Supplied by the embedding:
    /// this package performs no platform query. Zero off Windows.
    pub ansi_code_page: u32,
    /// `should_antialias_text` (font_cache.h:176-180).
    pub antialiased_text_enabled: bool,
    /// `subpixel_rendering != SUBPIXEL_RENDERING_NONE` (font_cache.h:177-181).
    pub lcd_text_enabled: bool,
}

impl SystemFontSettings {
    // Source: win/font_cache_skia_win.cc:76-81
    fn EnsureMinimumFontHeightIfNeeded(&self, font_height: i32) -> i32 {
        // Adjustment for codepage 936 to make the fonts more legible in
        // Simplified Chinese.  Please refer to LayoutThemeFontProviderWin.cpp
        // for more information.
        if (font_height as f32) < 12.0 && self.ansi_code_page == 936 {
            12
        } else {
            font_height
        }
    }

    /// FontCache::SetMenuFontMetrics, SetSmallCaptionFontMetrics and
    /// SetStatusFontMetrics (font_cache_skia_win.cc:134-153): the stored
    /// heights pass through EnsureMinimumFontHeightIfNeeded. FontEngine calls
    /// this once when it applies the embedding's settings.
    pub(crate) fn SetFontMetrics(mut self) -> Self {
        self.menu_font.height = self.EnsureMinimumFontHeightIfNeeded(self.menu_font.height);
        self.small_caption_font.height =
            self.EnsureMinimumFontHeightIfNeeded(self.small_caption_font.height);
        self.status_font.height = self.EnsureMinimumFontHeightIfNeeded(self.status_font.height);
        self
    }

    // Source: font_cache.h:189-200
    pub fn MenuFontHeight(&self) -> i32 {
        self.menu_font.height
    }
    pub fn MenuFontFamily(&self) -> &str {
        &self.menu_font.family_name
    }
    pub fn SmallCaptionFontHeight(&self) -> i32 {
        self.small_caption_font.height
    }
    pub fn SmallCaptionFontFamily(&self) -> &str {
        &self.small_caption_font.family_name
    }
    pub fn StatusFontHeight(&self) -> i32 {
        self.status_font.height
    }
    pub fn StatusFontFamily(&self) -> &str {
        &self.status_font.family_name
    }

    // Source: win/font_cache_skia_win.cc:129-132
    pub fn SystemFontFamily(&self) -> &str {
        self.MenuFontFamily()
    }

    // Source: font_cache.h:176-177. Read by
    // FontPlatformData::QuerySystemForRenderStyle (font_platform_data_win.cc:
    // 80-102), which Raster receives as its font render settings.
    pub fn AntialiasedTextEnabled(&self) -> bool {
        self.antialiased_text_enabled
    }
    pub fn LcdTextEnabled(&self) -> bool {
        self.lcd_text_enabled
    }
}
