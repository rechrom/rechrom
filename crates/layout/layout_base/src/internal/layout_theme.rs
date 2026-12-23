//! Platform marker colors owned by Chromium's LayoutTheme boundary.

#![allow(non_snake_case)]

use foundation::Color;

// Source: third_party/blink/renderer/core/layout/layout_theme.h:117-118.
#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutTheme(pub style_values::TextTheme);

impl LayoutTheme {
    // Source: third_party/blink/public/common/renderer_preferences/
    // renderer_preferences.h:26-27 and core/layout/layout_theme.cc:361-371.
    // The opaque default #1967d2 is represented by Chromium's
    // Color::BlendWithWhite as rgba(0, 65, 198, .8).
    pub fn ActiveSelectionBackgroundColor(&self) -> Color {
        Color::FromRGBA(0, 65, 198, 204)
    }

    // Source: renderer_preferences.h:27 and layout_theme.cc:379-382.
    pub fn ActiveSelectionForegroundColor(&self) -> Option<Color> {
        self.0.selection_foreground.map(Color::FromRGBA32)
    }

    // layout_theme.cc:409-415, layout_theme_mac.mm:83-93, layout_theme_ios.mm:40-50.
    pub fn PlatformSpellingMarkerUnderlineColor(&self) -> Color {
        Color::FromRGBA32(self.0.spelling)
    }

    pub fn PlatformGrammarMarkerUnderlineColor(&self) -> Color {
        Color::FromRGBA32(self.0.grammar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_colors_follow_the_document_theme() {
        let theme = LayoutTheme(style_values::TextTheme {
            spelling: 0xbfff_3b30,
            grammar: 0xbf19_af32,
            ..Default::default()
        });
        assert_eq!(theme.PlatformSpellingMarkerUnderlineColor(), Color::FromRGBA(255, 59, 48, 191));
        assert_eq!(theme.PlatformGrammarMarkerUnderlineColor(), Color::FromRGBA(25, 175, 50, 191));
        let standard = LayoutTheme::default();
        assert_eq!(standard.PlatformSpellingMarkerUnderlineColor(), Color::FromRGB(255, 0, 0));
        assert_eq!(standard.PlatformGrammarMarkerUnderlineColor(), Color::FromRGB(192, 192, 192));
    }

    #[test]
    fn default_active_selection_background_matches_chromium_blend() {
        assert_eq!(
            LayoutTheme::default().ActiveSelectionBackgroundColor(),
            Color::FromRGBA(0, 65, 198, 204)
        );
    }
}
